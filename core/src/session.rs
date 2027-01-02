//! La sesión: quién está dentro y con qué par de tokens.
//!
//! Vivía en la pantalla —`app/src/lib/api.ts` y `auth.store.ts`, con los
//! tokens en `localStorage`— y eso tenía dos problemas. Cada plataforma nueva
//! tendría que volver a escribir las mismas reglas; y un refresh recién rotado
//! que la pantalla no llegaba a guardar antes de un reinicio dejaba la app
//! arrancando con el anterior, que el servidor toma por robado (22898591).
//!
//! Las reglas son las de `api.ts`, una por una, y cada una tiene su prueba en
//! `tests/session.rs`:
//!
//! - se renueva sólo cuando el servidor dice `expired-token`, **una vez por
//!   proceso** aunque fallen diez llamadas a la vez, y la llamada se repite;
//! - sólo un 401 del refresh cierra la sesión: un 500 es el servidor que no
//!   pudo mirar, y echar a alguien por eso convierte un hipo de la base en un
//!   cierre masivo;
//! - el par nuevo se guarda **antes** de usarse.
//!
//! When several cores share one storage (two tabs), what is stored may be
//! newer than what is in hand. They renew one at a time and each reads the
//! storage again before asking (`Storage::shared`, `Core::follow_storage`).
//!
//! Who is in changes in one place, under `Inner::seat_change`: `Core::seat`
//! when someone comes in and `Core::leave` when they go. What that takes away
//! is in `person.rs`.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::person::Person;
use crate::storage::RefreshTurn;
use crate::transport::{self, RawReply, RawRequest, Reply, Request};
use crate::Core;

/// La clave bajo la que se guarda la sesión en el `Storage`.
pub const SESSION_KEY: &str = "session";

/// El plazo de un fichero. El de una llamada normal está pensado para JSON
/// pequeño y cortaría treinta megas a medio subir; éste es la ventana que el
/// servidor da a una subida (`attachmentReadWindow`).
const FILE_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Cuánto puede quedarse parada una descarga que va a disco antes de darla
/// por perdida. Es por espera, no por descarga: una grabación de cientos de
/// megas en una red lenta tarda más que cualquier plazo total razonable.
const DOWNLOAD_STALL: Duration = Duration::from_secs(60);

/// Quién está dentro. Espejo de `domain.Session` del backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub username: String,
    /// Cómo se le llama. Puede faltar: quien pinte cae al usuario.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default)]
    pub superadmin: bool,
    #[serde(default)]
    pub must_change_password: bool,
    /// Lo que puede hacer, cuando quien entra es un token personal. Una
    /// persona con su contraseña no los trae.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub scopes: Vec<String>,
    /// En qué idioma lee cac; vacío es «pregúntale a la máquina».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
}

/// Lo que el core tiene en la mano y lo que guarda: la sesión y su par.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Held {
    pub session: Session,
    pub access_token: String,
    pub refresh_token: String,
    /// Which time they came in: the same through every renewal, another one
    /// each time someone signs in. Whoever leaves takes away their own and
    /// not the one that came in meanwhile in another tab. Empty in what an
    /// older version stored.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub entry: String,
}

impl Held {
    fn same_entry(&self, other: &Held) -> bool {
        self.session.id == other.session.id && self.entry == other.entry
    }
}

/// What became of a new pair: see `Core::keep`.
enum Kept {
    Stored,
    /// There was no room to store it.
    OnlyHere(ApiError),
    /// It was not to be kept.
    No,
}

/// El sobre de toda respuesta del backend (`domain.APIResponse`).
#[derive(Deserialize)]
struct Envelope<T> {
    #[serde(default)]
    success: bool,
    data: Option<T>,
    /// La etiqueta para el código.
    error: Option<String>,
    /// La frase para leer.
    message: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AuthData {
    pub access_token: String,
    pub refresh_token: String,
    pub session: Session,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RefreshData {
    access_token: String,
    refresh_token: String,
}

/// Whether an access token says it is past its time. One that cannot be read
/// has not: the server decides, as always.
fn has_expired(access_token: &str) -> bool {
    #[derive(Deserialize)]
    struct Claims {
        exp: i64,
    }
    let claims = access_token.split('.').nth(1).and_then(crate::pkce::from_base64url);
    claims
        .and_then(|raw| serde_json::from_slice::<Claims>(&raw).ok())
        .is_some_and(|claims| claims.exp <= chrono::Utc::now().timestamp())
}

/// La etiqueta de error que trae un cuerpo, si la trae.
fn error_code(body: &str) -> String {
    serde_json::from_str::<Envelope<serde_json::Value>>(body)
        .ok()
        .and_then(|envelope| envelope.error)
        .unwrap_or_default()
}

/// Saca el `data` de una respuesta, o el error del servidor con sus dos campos.
pub(crate) fn unwrap_data<T: for<'de> Deserialize<'de>>(reply: &Reply) -> Result<T, ApiError> {
    let envelope = serde_json::from_str::<Envelope<T>>(&reply.body).ok();
    if reply.status < 400 {
        if let Some(Envelope { success: true, data, .. }) = envelope {
            if let Some(data) = data.or_else(crate::omitted::omitted) {
                return Ok(data);
            }
        }
    }
    Err(server_error(reply))
}

/// Saca una lista del `data` de una respuesta. Una lista vacía puede venir
/// sin `data`: el backend y el agente lo omiten (`omitempty`).
pub(crate) fn unwrap_list<T: for<'de> Deserialize<'de>>(reply: &Reply) -> Result<Vec<T>, ApiError> {
    if reply.status < 400 {
        if let Ok(Envelope { success: true, data, .. }) = serde_json::from_str::<Envelope<Vec<T>>>(&reply.body) {
            return Ok(data.unwrap_or_default());
        }
    }
    Err(server_error(reply))
}

/// Saca un `data` que puede no estar: `null` o ausente es «no hay», no un
/// fallo (el canal de un nodo sin cliente).
pub(crate) fn unwrap_optional<T: for<'de> Deserialize<'de>>(reply: &Reply) -> Result<Option<T>, ApiError> {
    if reply.status < 400 {
        if let Ok(Envelope { success: true, data, .. }) = serde_json::from_str::<Envelope<T>>(&reply.body) {
            return Ok(data);
        }
    }
    Err(server_error(reply))
}

/// El error que cuenta una respuesta, con su etiqueta y su frase.
pub(crate) fn server_error(reply: &Reply) -> ApiError {
    // Un cuerpo de error puede no encajar en ningún tipo: se lee sin él.
    let loose = serde_json::from_str::<Envelope<serde_json::Value>>(&reply.body).ok();
    let code = loose.as_ref().and_then(|e| e.error.clone()).unwrap_or_default();
    let message = loose
        .and_then(|e| e.message)
        .unwrap_or_else(|| if code.is_empty() { "Request failed".into() } else { code.clone() });
    ApiError::Server { status: reply.status, code, message }
}

/// El `data` de una respuesta buena que puede no traerlo.
pub(crate) fn data_or_default<T: for<'de> Deserialize<'de> + Default>(reply: &Reply) -> T {
    serde_json::from_str::<Envelope<T>>(&reply.body).ok().and_then(|envelope| envelope.data).unwrap_or_default()
}

/// Los POST que dejan lo mismo se manden una o dos veces: fijan un estado
/// (reacción, fijado), marcan leído, o piden un pase que caduca solo. Un POST
/// que no esté aquí crea, mueve o manda algo, y no se repite.
const REPEATABLE_POSTS: [&str; 7] = ["/reactions", "/read", "/seen", "/pin", "/url-ticket", "/agent-session", "/auth/login"];

///
/// Tampoco un texto: ni el que dice de qué versión salió (`baseHash`) ni el de
/// una nota o un documento sin ella todavía. Si la primera se guardó, la
/// segunda choca contra ella.
fn safe_to_repeat(method: &str, path: &str, body: Option<&str>) -> bool {
    let route = path.split('?').next().unwrap_or(path);
    let writing = route.starts_with("/api/v1/notes/") || route.starts_with("/api/v1/docs/");
    if body.is_some_and(|body| body.contains("\"baseHash\"") || (writing && body.contains("\"body\":"))) {
        return false;
    }
    method != "POST" || REPEATABLE_POSTS.iter().any(|end| route.ends_with(end))
}

impl Core {
    /// Lo guardado en el arranque, si lo hay y se deja leer.
    pub(crate) fn load_held(&self) -> Option<Held> {
        let raw = self.inner.storage.get(SESSION_KEY)?;
        serde_json::from_str(&raw).ok()
    }

    fn held(&self) -> Option<Held> {
        self.person().held()
    }

    fn store(&self, held: &Held) -> Result<(), ApiError> {
        let raw = serde_json::to_string(held).map_err(|e| ApiError::Storage(e.to_string()))?;
        self.inner.storage.set(SESSION_KEY, &raw).map_err(ApiError::Storage)
    }

    /// Guarda y luego pone en la mano, en ese orden.
    ///
    /// Al revés, otra llamada podría usar el token nuevo —y el servidor dar el
    /// viejo por gastado— antes de que esté a salvo: un corte ahí deja la app
    /// arrancando con un refresh que ya no vale.
    ///
    /// `change` says what follows from the pair in hand, or nothing: whoever
    /// asked may have left, or another pair may have come first. That is what
    /// keeps a renewal that lands after leaving from bringing anybody back in.
    fn keep(&self, change: impl FnOnce(&Held) -> Option<Held>) -> Kept {
        let _change = self.inner.seat_change.lock().expect("seat lock");
        let person = self.person();
        // Whoever left has nothing in hand.
        let Some(held) = person.held().as_ref().and_then(change) else { return Kept::No };
        let stored = self.store(&held);
        person.unsaved.store(stored.is_err(), Ordering::SeqCst);
        person.hold(held);
        stored.map_or_else(Kept::OnlyHere, |()| Kept::Stored)
    }

    /// Puts a session in hand. Someone else's brings a new [`Person`] with it;
    /// gives back the one who was in. Under `seat_change`.
    fn seat(&self, held: Held) -> Option<Arc<Person>> {
        let now = Core { inner: self.inner.clone(), tied: None }.seated();
        match now.held() {
            Some(before) if before.session.id != held.session.id => self.replace_person(Some(held)),
            Some(_) => {
                now.own().hold(held);
                None
            }
            None => {
                now.own().hold(held);
                now.restore();
                None
            }
        }
    }

    /// Nobody is in any more, here and in what is stored: only if who is in is
    /// still `leaving`, and only if what is stored is theirs.
    fn leave(&self, leaving: impl Fn(&Held) -> bool) {
        let shared = self.inner.storage.shared().is_some();
        let left = {
            let _change = self.inner.seat_change.lock().expect("seat lock");
            if self.is_gone() || self.held().is_some_and(|now| !leaving(&now)) {
                return;
            }
            // Someone came in in another tab and this one has not heard yet.
            // Not if what is stored is their own pair from before one that did
            // not fit: that one goes too.
            let person = self.person();
            let unsaved = person.unsaved.load(Ordering::SeqCst);
            let spent = |stored: &Held| unsaved && person.held().is_some_and(|now| now.same_entry(stored));
            let of_another = shared && self.load_held().is_some_and(|stored| !leaving(&stored) && !spent(&stored));
            if !of_another {
                self.inner.storage.remove(SESSION_KEY);
            }
            self.replace_person(None)
        };
        self.changed_seat(left);
        self.follow_storage();
    }

    /// Takes what another core left in the shared storage: a renewed pair,
    /// someone who came in, or that they left. Does nothing when this process
    /// is the only one writing.
    ///
    /// Also for whoever hears that the storage changed (the browser's
    /// `storage` event): that is how a tab learns of the others.
    pub fn follow_storage(&self) {
        if self.inner.storage.shared().is_none() {
            return;
        }
        let left = {
            let _change = self.inner.seat_change.lock().expect("seat lock");
            let now = Core { inner: self.inner.clone(), tied: None }.seated();
            let (before, stored) = (now.held(), self.load_held());
            if before == stored {
                return;
            }
            // A pair that could not be stored exists only here: what is stored
            // is the spent one before it, and taking it would be presenting a
            // rotated refresh.
            let unsaved = now.own().unsaved.load(Ordering::SeqCst);
            if unsaved && before.zip(stored.as_ref()).is_none_or(|(before, stored)| before.same_entry(stored)) {
                return;
            }
            match stored {
                Some(stored) => {
                    now.own().unsaved.store(false, Ordering::SeqCst);
                    self.seat(stored)
                }
                None => self.replace_person(None),
            }
        };
        self.changed_seat(left);
    }

    /// Con qué servidor habla, sin barra final.
    pub fn base_url(&self) -> &str {
        &self.inner.config.base_url
    }

    /// Configured polling interval for live provisioning requests.
    pub fn provision_poll_every(&self) -> std::time::Duration {
        self.inner.config.provision_poll_every
    }

    /// Quién está dentro, si hay alguien.
    pub fn session(&self) -> Option<Session> {
        self.held().map(|held| held.session)
    }

    /// El token de acceso de ahora, para lo que el core todavía no hace por sí
    /// mismo (una subida multipart desde la pantalla). Puede estar caducado:
    /// quien reciba `expired-token` pide `refresh_access_token`.
    pub fn access_token(&self) -> Option<String> {
        self.held().map(|held| held.access_token)
    }

    /// Alguien acaba de entrar por un camino que no es `login` (una
    /// invitación, un cambio de contraseña): ésta es su sesión desde ahora.
    pub fn sign_in(
        &self,
        session: Session,
        access_token: String,
        refresh_token: String,
    ) -> Result<(), ApiError> {
        let held = Held { session, access_token, refresh_token, entry: crate::pkce::random_state() };
        let (stored, left) = {
            let _change = self.inner.seat_change.lock().expect("seat lock");
            self.still_here()?;
            let stored = self.store(&held);
            // With no room for it, what stays stored is whoever was in before:
            // this one came in on top of them.
            if stored.is_err() && self.inner.storage.shared().is_some() && self.load_held().is_some_and(|before| !before.same_entry(&held)) {
                self.inner.storage.remove(SESSION_KEY);
            }
            let left = self.seat(held);
            Core { inner: self.inner.clone(), tied: None }.person().unsaved.store(stored.is_err(), Ordering::SeqCst);
            (stored, left)
        };
        self.changed_seat(left);
        stored
    }

    /// Recoge la sesión que una versión anterior guardaba en otro sitio
    /// (`localStorage`), **sólo si el core no tiene ya una**.
    ///
    /// La que tiene el core es más nueva por definición —es la que se ha ido
    /// renovando—, y pisarla con la copia vieja sería reintroducir a mano el
    /// refresh gastado que esto venía a quitar. Devuelve si la adoptó.
    pub fn adopt_legacy_session(
        &self,
        session: Session,
        access_token: String,
        refresh_token: String,
    ) -> Result<bool, ApiError> {
        if self.held().is_some() {
            return Ok(false);
        }
        self.sign_in(session, access_token, refresh_token)?;
        Ok(true)
    }

    /// Los datos de la persona cambiaron (vienen de `/auth/me`); el par sigue.
    pub fn update_session(&self, session: Session) -> Result<(), ApiError> {
        // Storing it writes the pair too: not over a newer one.
        self.follow_storage();
        let kept = self.keep(|now| (now.session.id == session.id).then(|| Held { session: session.clone(), ..now.clone() }));
        if matches!(kept, Kept::No) {
            return Ok(());
        }
        self.tell(|to| to.session_changed(Some(session)));
        match kept {
            Kept::OnlyHere(error) => Err(error),
            _ => Ok(()),
        }
    }

    pub async fn login(&self, username: &str, password: &str) -> Result<Session, ApiError> {
        let mut body = serde_json::json!({ "username": username, "password": password });
        if let Some(client) = &self.inner.config.client {
            body["client"] = serde_json::Value::String(client.clone());
        }
        let reply = self.request("POST", "/api/v1/auth/login", Some(body.to_string()), false).await?;
        let data: AuthData = unwrap_data(&reply)?;
        self.sign_in(data.session.clone(), data.access_token, data.refresh_token)?;
        Ok(data.session)
    }

    /// Sale, **también en el servidor**: revoca el refresh y los que salieron
    /// de él. Mejor esfuerzo: sin red se sale igual en local.
    ///
    /// Con documentación a medio escribir no se sale: se pregunta antes
    /// (`doc_edit`), y salir es lo que se hace si contestan que sí.
    pub async fn logout(&self) {
        if self.docs().held_back(crate::doc_edit::DocLeave::LogOut) || self.notes().held_back(crate::notes::NoteLeave::LogOut) {
            return;
        }
        // The refresh to revoke is the latest one.
        self.follow_storage();
        let me = self.seated();
        let Some(held) = me.held() else { return me.leave(|_| false) };
        let _ = me.send("POST", "/api/v1/auth/logout", None, Some(&held.refresh_token)).await;
        // While that travelled they may have renewed (still theirs to close),
        // or someone may have come in in another tab, which is not.
        me.leave(|now| now.same_entry(&held));
        // Salir a mano no deja nada escrito en el aparato. Sólo si de verdad
        // salió: en otra pestaña pudo entrar otra persona.
        if self.seated().session().is_none_or(|session| session.id != held.session.id) {
            me.forget_saved_drafts(&held.session.id);
            me.forget_library(&held.session.id);
        }
    }

    /// Vuelve a pedir quién es, para que lleguen los campos que se añadieron
    /// después de entrar.
    pub async fn me(&self) -> Result<Session, ApiError> {
        let me = self.seated();
        let reply = me.request("GET", "/api/v1/auth/me", None, true).await?;
        let session: Session = unwrap_data(&reply)?;
        me.update_session(session.clone())?;
        Ok(session)
    }

    /// Una llamada al backend, con la sesión puesta y renovada si hace falta.
    ///
    /// Un estado de error vuelve como respuesta, no como `Err`: quien llama
    /// lee el código y la frase. `Err` es que no hubo respuesta, o que la
    /// sesión caducó y no se pudo renovar.
    pub async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        auth: bool,
    ) -> Result<Reply, ApiError> {
        if !auth {
            return self.send(method, path, body, None).await;
        }
        // Someone else may come in meanwhile (in another tab, too): this was
        // never their request, nor is the answer for them.
        let me = self.seated();
        let reply = me.request_to_the_end(method, path, body).await?;
        me.still_here()?;
        Ok(reply)
    }

    /// Como [`Self::request`] con sesión, pero la respuesta llega aunque quien
    /// preguntó ya no esté. Sólo para un guardado, que así sabe si el servidor
    /// se quedó con lo escrito (`kept_writing`): nada más de ella se usa.
    pub(crate) async fn request_to_the_end(&self, method: &str, path: &str, body: Option<String>) -> Result<Reply, ApiError> {
        let me = self.seated();
        me.still_here()?;
        let token = me.access_token();
        let mut reply = me.send(method, path, body.clone(), token.as_deref()).await?;

        if reply.status >= 400 && error_code(&reply.body) == "expired-token" {
            if token.is_none() {
                return Err(ApiError::SessionExpired);
            }
            let Some(fresh) = me.refresh(token).await else {
                return Err(ApiError::SessionExpired);
            };
            reply = me.send(method, path, body, Some(&fresh)).await?;
        }
        Ok(reply)
    }

    /// Un GET con sesión que devuelve el `data` del sobre, ya con su tipo.
    pub(crate) async fn get<T: for<'de> Deserialize<'de>>(&self, path: &str) -> Result<T, ApiError> {
        let reply = self.request("GET", path, None, true).await?;
        unwrap_data(&reply)
    }

    /// Un GET con sesión cuyo `data` es una lista.
    ///
    /// Go no escribe una lista vacía (`data` lleva `omitempty`): en una
    /// respuesta buena, que falte es «ninguno». Una lista con otra forma sí
    /// es un fallo: leerla como vacía sería decir «cero» sin saberlo.
    pub(crate) async fn get_list<T: for<'de> Deserialize<'de>>(&self, path: &str) -> Result<Vec<T>, ApiError> {
        unwrap_list(&self.request("GET", path, None, true).await?)
    }

    /// Un GET con sesión cuyo `data` puede venir `null`.
    pub(crate) async fn get_optional<T: for<'de> Deserialize<'de>>(&self, path: &str) -> Result<Option<T>, ApiError> {
        unwrap_optional(&self.request("GET", path, None, true).await?)
    }

    /// Una petición con sesión y cuerpo JSON que devuelve el `data` del sobre.
    pub(crate) async fn call<T: for<'de> Deserialize<'de>>(
        &self,
        method: &str,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<T, ApiError> {
        let reply = self.request(method, path, body.map(|body| body.to_string()), true).await?;
        unwrap_data(&reply)
    }

    /// Lo mismo para las rutas que contestan sin `data` («Task moved»): sólo
    /// importa si salió bien.
    pub(crate) async fn call_ok(
        &self,
        method: &str,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<(), ApiError> {
        let reply = self.request(method, path, body.map(|body| body.to_string()), true).await?;
        if reply.status < 400 {
            return Ok(());
        }
        unwrap_data::<serde_json::Value>(&reply).map(|_| ())
    }

    /// Fuerza un token nuevo. Para quien recibió el rechazo por su cuenta: el
    /// stream de eventos, o una subida que hizo la pantalla.
    pub async fn refresh_access_token(&self) -> Option<String> {
        let me = self.seated();
        me.refresh(me.access_token()).await
    }

    /// The same, saying which token was refused. If it was never of whoever
    /// is in now there is nothing to give: repeating it with theirs would be
    /// doing it in their name.
    pub async fn refresh_refused_token(&self, refused: &str) -> Option<String> {
        let me = self.seated();
        if !me.own().has_had(refused) {
            return None;
        }
        me.refresh(Some(refused.to_string())).await
    }

    /// The turn among every core on this storage. `None` when there is only
    /// this one, or when it did not come in time.
    async fn refresh_turn(&self) -> Option<RefreshTurn> {
        let turn = self.inner.storage.shared().map(|shared| shared.refresh_turn())?;
        crate::rt::timeout(self.inner.config.refresh_turn_wait, turn).await.ok()
    }

    /// Renueva el par, una sola vez aunque lo pidan muchos a la vez.
    ///
    /// `stale` es el token con el que falló quien llama. Si al conseguir el
    /// turno el de la mano ya es otro, alguien renovó mientras esperábamos y
    /// ése es el que vale: pedir otro gastaría un refresh que ya está rotado.
    ///
    /// Between tabs the turn has a deadline. A browser can freeze a tab that
    /// is holding it, for hours, and the one being looked at cannot wait for
    /// that. When the turn does not come it goes ahead with what is stored:
    /// if the frozen one had not asked, this is the only renewal; if it had,
    /// the server accepts the same refresh again for a minute
    /// (`RefreshReuseGrace`). When that one wakes up it finds a newer pair
    /// stored, and takes it instead of its own.
    pub(crate) async fn refresh(&self, stale: Option<String>) -> Option<String> {
        let me = self.seated();
        let _turn = me.own().refreshing.lock().await;

        // Nobody in hand is also that whoever asked has left.
        let mut held = me.held()?;
        if stale.as_deref() != Some(held.access_token.as_str()) {
            return Some(held.access_token);
        }

        // Lo mismo entre pestañas: con el turno de todas, se mira lo guardado
        // antes de gastar un refresh que otra quizá ya rotó.
        let _tabs = me.refresh_turn().await;
        me.follow_storage();
        let now = me.held()?;
        // One that has expired meanwhile is no answer: a tab that slept for
        // hours next to another that slept too.
        if now.access_token != held.access_token && !has_expired(&now.access_token) {
            return Some(now.access_token);
        }
        held = now;

        let mut sent = me.send_once("POST", "/api/v1/auth/refresh", Some(&held.refresh_token)).await;
        if matches!(sent, Err(ApiError::Network(_))) {
            // Before insisting: what failed may have been this tab, asleep
            // since it asked, and by now the refresh be long spent.
            me.follow_storage();
            let now = me.held()?;
            if now.refresh_token != held.refresh_token {
                return Some(now.access_token);
            }
            sent = me.send_once("POST", "/api/v1/auth/refresh", Some(&held.refresh_token)).await;
        }
        me.note_request(sent.as_ref().err().map(|error| error.to_string()));
        let reply = sent.ok()?; // red o plazo: pasajero, la sesión se queda

        // Mientras viajaba, alguien pudo dejar un par nuevo en la mano (cambiar
        // la contraseña revoca el de antes y devuelve otro): la respuesta es
        // del par viejo, y ni un 401 ni un par rotado de él pisan el nuevo.
        me.follow_storage();
        let now = me.held()?;
        if now.refresh_token != held.refresh_token {
            return Some(now.access_token);
        }
        if reply.status == 401 {
            // Caducado, revocado, o reutilizado y dado por robado.
            me.leave(|now| now.refresh_token == held.refresh_token);
            return None;
        }
        let data: RefreshData = unwrap_data(&reply).ok()?;

        let access_token = data.access_token.clone();
        let renewed = |now: &Held| Held { access_token: data.access_token, refresh_token: data.refresh_token, ..now.clone() };
        // Si no se pudo guardar, la sesión sigue en la mano: este proceso
        // puede continuar, y la siguiente renovación lo vuelve a intentar.
        if matches!(me.keep(|now| (now.refresh_token == held.refresh_token).then(|| renewed(now))), Kept::No) {
            return me.access_token();
        }
        // La persona es la misma, pero quien tenga una copia del token de
        // acceso (el stream de eventos, una subida) tiene que enterarse de
        // que cambió: si no, sigue llamando con el caducado.
        me.tell(|to| to.session_changed(me.session()));
        Some(access_token)
    }

    /// El viaje. Lo que se puede repetir sin efecto se reintenta una vez si no
    /// hubo respuesta: un socket muerto se cura con una conexión nueva. Lo que
    /// crea o mueve algo no: «no hubo respuesta» no es «no llegó».
    async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        bearer: Option<&str>,
    ) -> Result<Reply, ApiError> {
        self.send_with(method, path, body, bearer, &[]).await
    }

    /// Lo mismo, con cabeceras de más (el idioma de un correo).
    pub(crate) async fn send_with(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        bearer: Option<&str>,
        extra: &[(&str, &str)],
    ) -> Result<Reply, ApiError> {
        let request = self.json_request(method, path, body, bearer, extra);
        let result = match transport::send(&self.inner.http, request.clone()).await {
            Err(ApiError::Network(_)) if safe_to_repeat(method, path, request.body.as_deref()) => transport::send(&self.inner.http, request).await,
            other => other,
        };
        self.note_request(result.as_ref().err().map(|error| error.to_string()));
        result
    }

    /// Without trying again: for a request that is not safe to repeat blindly.
    async fn send_once(&self, method: &str, path: &str, bearer: Option<&str>) -> Result<Reply, ApiError> {
        transport::send(&self.inner.http, self.json_request(method, path, None, bearer, &[])).await
    }

    fn json_request(&self, method: &str, path: &str, body: Option<String>, bearer: Option<&str>, extra: &[(&str, &str)]) -> Request {
        let body = self.with_device(path, body);
        let mut headers = vec![("Content-Type".to_string(), "application/json".to_string())];
        if let Some(token) = bearer {
            headers.push(("Authorization".to_string(), format!("Bearer {token}")));
        }
        headers.extend(extra.iter().map(|(name, value)| (name.to_string(), value.to_string())));
        Request {
            method: method.to_string(),
            url: format!("{}{}", self.inner.config.base_url, path),
            headers,
            body,
            timeout: self.inner.config.request_timeout,
        }
    }

    /// Un viaje de bytes con la sesión puesta. Sin reintento si no llegó: un
    /// fichero que sí llegó y cuya respuesta se perdió quedaría subido dos
    /// veces.
    async fn send_file(
        &self,
        method: &str,
        path: &str,
        content_type: Option<&str>,
        body: Option<Vec<u8>>,
        bearer: Option<&str>,
    ) -> Result<RawReply, ApiError> {
        let mut headers = Vec::new();
        if let Some(content_type) = content_type {
            headers.push(("Content-Type".to_string(), content_type.to_string()));
        }
        if let Some(token) = bearer {
            headers.push(("Authorization".to_string(), format!("Bearer {token}")));
        }
        let request = RawRequest {
            method: method.to_string(),
            url: format!("{}{}", self.inner.config.base_url, path),
            headers,
            body,
            timeout: FILE_TIMEOUT,
        };
        transport::send_raw(&self.inner.http, request).await
    }

    fn file_error(reply: &RawReply) -> ApiError {
        server_error(&Reply { status: reply.status, body: String::from_utf8_lossy(&reply.body).into_owned() })
    }

    /// Baja un fichero de este servidor, con la sesión en la cabecera.
    ///
    /// La ruta que sirve los bytes de un adjunto contesta **404** a un token
    /// caducado, no «caducó»: a quien no puede verlo no le dice ni que
    /// existe. Así que un 404 (o un 401) renueva la sesión una vez y vuelve a
    /// pedir; si sigue sin estar, es que no está.
    pub(crate) async fn download(&self, path: &str) -> Result<Vec<u8>, ApiError> {
        let me = self.seated();
        me.still_here()?;
        let token = me.access_token();
        let mut reply = me.send_file("GET", path, None, None, token.as_deref()).await?;
        if matches!(reply.status, 401 | 404) {
            // Si no se pudo renovar, se queda el «no está» que se recibió: la
            // red caída un momento no es una sesión caducada.
            if let Some(fresh) = me.refresh(token).await {
                reply = me.send_file("GET", path, None, None, Some(&fresh)).await?;
            }
        }
        me.still_here()?;
        if reply.status >= 400 {
            return Err(Self::file_error(&reply));
        }
        Ok(reply.body)
    }

    /// Streams a GET attachment response up to `max_bytes`, preserving 401/404
    /// token refresh retry without buffering multi-megabyte bodies in memory.
    pub(crate) async fn download_bounded(&self, path: &str, max_bytes: usize) -> Result<Vec<u8>, ApiError> {
        let fetch = |bearer: Option<String>| {
            let mut headers = Vec::new();
            if let Some(token) = bearer {
                headers.push(("Authorization".to_string(), format!("Bearer {token}")));
            }
            let request = RawRequest {
                method: "GET".into(),
                url: format!("{}{}", self.inner.config.base_url, path),
                headers,
                body: None,
                timeout: FILE_TIMEOUT,
            };
            transport::receive_bounded(&self.inner.http, request, max_bytes)
        };
        let me = self.seated();
        me.still_here()?;
        let token = me.access_token();
        let mut reply = fetch(token.clone()).await?;
        if matches!(reply.status, 401 | 404) {
            if let Some(fresh) = me.refresh(token).await {
                reply = fetch(Some(fresh)).await?;
            }
        }
        me.still_here()?;
        if reply.status >= 400 {
            return Err(Self::file_error(&reply));
        }
        Ok(reply.body)
    }

    /// Lo mismo que [`Self::download`], pero los bytes van llegando a
    /// `target` en vez de juntarse en memoria.
    ///
    /// Se escriben a un `.part` al lado y sólo al final se renombra: un corte
    /// a mitad no deja algo que parece el fichero y no lo es, ni se lleva por
    /// delante el que ya estaba con ese nombre.
    pub(crate) async fn download_to(&self, path: &str, target: &std::path::Path) -> Result<(), ApiError> {
        let mut partial = target.as_os_str().to_owned();
        partial.push(".part");
        let partial = std::path::PathBuf::from(partial);
        let saved = match self.download_into(path, &partial).await {
            Ok(()) => std::fs::rename(&partial, target).map_err(|e| ApiError::Storage(e.to_string())),
            Err(error) => Err(error),
        };
        if saved.is_err() {
            let _ = std::fs::remove_file(&partial);
        }
        saved
    }

    async fn download_into(&self, path: &str, file: &std::path::Path) -> Result<(), ApiError> {
        let fetch = |bearer: Option<String>| {
            let mut headers = Vec::new();
            if let Some(token) = bearer {
                headers.push(("Authorization".to_string(), format!("Bearer {token}")));
            }
            let request = RawRequest { method: "GET".into(), url: format!("{}{}", self.inner.config.base_url, path), headers, body: None, timeout: DOWNLOAD_STALL };
            transport::receive_to_file(&self.inner.http, request, file)
        };
        let me = self.seated();
        me.still_here()?;
        let token = me.access_token();
        let mut reply = fetch(token.clone()).await?;
        // El mismo 404 que no dice «caducó» que en `download`.
        if matches!(reply.status, 401 | 404) {
            if let Some(fresh) = me.refresh(token).await {
                reply = fetch(Some(fresh)).await?;
            }
        }
        me.still_here()?;
        if reply.status >= 400 {
            return Err(Self::file_error(&reply));
        }
        Ok(())
    }

    /// Sube un cuerpo ya montado (un `multipart`) con la sesión puesta.
    ///
    /// Devuelve lo que el servidor dice que guardó: quien sube un fichero
    /// para citarlo necesita saber con qué dirección quedó.
    pub(crate) async fn upload<T: for<'de> Deserialize<'de>>(&self, path: &str, content_type: &str, body: Vec<u8>) -> Result<T, ApiError> {
        let me = self.seated();
        me.still_here()?;
        let token = me.access_token();
        let mut reply = me.send_file("POST", path, Some(content_type), Some(body.clone()), token.as_deref()).await?;
        if reply.status >= 400 && error_code(&String::from_utf8_lossy(&reply.body)) == "expired-token" {
            // None as well if someone else came in: it is not theirs to send.
            let Some(fresh) = me.refresh(token).await else {
                return Err(ApiError::SessionExpired);
            };
            reply = me.send_file("POST", path, Some(content_type), Some(body), Some(&fresh)).await?;
        }
        me.still_here()?;
        if reply.status >= 400 {
            return Err(Self::file_error(&reply));
        }
        unwrap_data(&Reply { status: reply.status, body: String::from_utf8_lossy(&reply.body).into_owned() })
    }
}
