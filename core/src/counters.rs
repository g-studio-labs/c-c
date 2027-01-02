//! Los contadores de la campana y del riel: avisos sin leer, canales y
//! directos sin leer, servidores que no están en línea e invitaciones
//! pendientes.
//!
//! Vino de cuatro sitios de la app de Tauri (`inbox.store.ts`,
//! `use-comms-unread.ts` con `lib/unread.ts`, `use-servers.ts` e
//! `invitations.store.ts`), cada uno con su carga y su momento. Aquí es un
//! solo estado, porque los cuatro números contestan a lo mismo —«¿hay algo
//! que mirar?»— y los cuatro se equivocan igual: contando lo de otra
//! organización.
//!
//! De los cinco sitios a los que se pregunta, **sólo la campana se acota en
//! el servidor** (`?orgId=`), y sin ese parámetro contesta con lo de todas las
//! organizaciones de la persona: por eso no se pregunta nunca sin él. Canales,
//! directos y servidores llegan siempre de todas (de toda la plataforma para
//! un superadmin) y se acotan aquí, al contar. Las invitaciones son de la
//! persona, no de una organización.
//!
//! Un número que no se ha podido cargar es `None`, que no es cero: la
//! pantalla no pinta nada, ni un «0» ni un aviso de error.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::asked::{Asked, Stays};
use crate::comms::Conversation;
use crate::comms_wire::{ChatUnread, DmSummary};
use crate::error::ApiError;
use crate::stream::ServerEvent;
use crate::Core;

/// Hasta qué número se escribe entero en la campana; por encima, `9+`.
pub const BELL_CAP: i64 = 9;
/// Lo mismo en el riel, que tiene sitio para dos cifras: `99+`.
pub const RAIL_CAP: i64 = 99;

/// Un respiro antes de volver a contar: diez mensajes seguidos en un canal
/// son diez eventos, y la cuenta a la que se llega es la misma.
const COALESCE: Duration = Duration::from_millis(400);

/// Lo que se escribe en un contador: nada si no hay nada que contar o no se
/// sabe, el número, o el tope con un «+».
pub fn count_badge(count: Option<i64>, cap: i64) -> Option<String> {
    let count = count.filter(|count| *count > 0)?;
    Some(if count > cap { format!("{cap}+") } else { count.to_string() })
}

/// El nombre de un botón con lo que tiene pendiente: «Comunicación (3)». El
/// número va entero: el tope es del dibujo, que no tiene sitio.
pub fn counted_label(label: &str, count: Option<i64>) -> String {
    match count.filter(|count| *count > 0) {
        Some(count) => format!("{label} ({count})"),
        None => label.to_string(),
    }
}

/// Los eventos que dejan fila en la campana, siempre.
///
/// El servidor guarda el aviso en su tabla, pero la campana no se entera
/// sola: hay que volver a preguntar. Como `DEJAN_FILA` en
/// `app/src/hooks/use-report-events.ts`, que existe porque hubo un tiempo en
/// que sólo tres de estos la refrescaban.
const RING_THE_BELL: &[&str] = &[
    "report:new",
    "telemetry:alert",
    "report:comment",
    "task:comment",
    "task:assigned",
    "task:status",
    "chat:message",
    "chat:mention",
    "dm:message",
    "dm-group:message",
    "meeting:reminder",
    "agent:notice",
    "post:new",
    "post:comment",
];

#[derive(Deserialize)]
struct Progress {
    status: Option<String>,
}

/// Si un evento del servidor deja fila en la campana.
///
/// Tres lo hacen según lo que traen: un run del CI sólo al terminar, un
/// despliegue sólo al acabar, y un backup sólo si falla. Mientras corren no
/// hay nada nuevo que contar.
pub fn rings_bell(event: &str, data: &str) -> bool {
    if RING_THE_BELL.contains(&event) {
        return true;
    }
    let status = serde_json::from_str::<Progress>(data).ok().and_then(|progress| progress.status);
    match (event, status.as_deref()) {
        ("ci:run", Some("completed")) => true,
        ("deploy:status", Some("succeeded" | "failed")) => true,
        ("backup:status", Some("failed")) => true,
        _ => false,
    }
}

/// Lo que se pinta: los cuatro números de la organización que se mira.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct CountersState {
    /// De qué organización son.
    pub org_id: Option<String>,
    /// Avisos sin leer: la campana.
    pub notifications: Option<i64>,
    /// Canales y directos sin leer, juntos: el módulo de comunicación.
    pub comms: Option<i64>,
    /// Servidores que no están en línea: el módulo de plataforma.
    pub servers: Option<i64>,
    /// Invitaciones pendientes de quien está dentro: el botón de la
    /// organización. Son de la persona, no de la organización que mira.
    pub invitations: Option<i64>,
}

/// Lo que se lee de `domain.NotificationFeed`: sólo la cuenta. Las filas son
/// de la bandeja, que aquí no se pinta.
#[derive(Deserialize)]
struct Feed {
    unread: i64,
}

/// Lo que se cuenta de `domain.ServerResponse`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerStatus {
    org_id: String,
    status: String,
}

/// Lo que hay detrás de los números: las listas tal como llegaron, de todas
/// las organizaciones, para volver a contar cuando cambia algo sin volver a
/// preguntar.
///
/// Lo sin leer de los canales y las conversaciones privadas van enteras, no
/// sólo lo que se cuenta: son las mismas que pinta la lista de comunicación
/// (`comms`), que las lee de aquí en vez de pedirlas otra vez. Así el número
/// del riel y la suma de las filas salen de la misma respuesta.
#[derive(Default)]
pub(crate) struct CountersData {
    state: CountersState,
    chat: Option<Vec<ChatUnread>>,
    dms: Option<Vec<DmSummary>>,
    /// The private groups one is in, as last seen. Unlike `dms`, it outlives a
    /// change of organization: it is how one that is missing is noticed.
    groups: Vec<DmSummary>,
    stays: Stays,
    servers: Option<Vec<ServerStatus>>,
    /// Los espacios de cada organización cuyo árbol ha llegado: un canal es
    /// un espacio, y sólo cuentan los de la que se mira. Por organización, y
    /// no «los últimos que llegaron»: hasta el 18-nov-2026 era un solo
    /// hueco, y el árbol de la organización que se acababa de dejar, si
    /// llegaba tarde, pisaba los de la nueva y el riel se quedaba sin contar
    /// sus canales.
    spaces: HashMap<String, Vec<String>>,
}

impl CountersData {
    /// Both at once: in between, a late «not found» of the group would find it
    /// still there and not say that one is out.
    fn leave(&mut self, conversation_id: &str) {
        self.stays.left(conversation_id);
        self.groups.retain(|group| group.conversation_id != conversation_id);
    }

    /// Vuelve a contar lo que sale de las listas.
    fn recount(&mut self) {
        let org_id = self.state.org_id.as_deref();
        let spaces = org_id.and_then(|org_id| self.spaces.get(org_id));
        let channels = self.chat.as_ref().zip(spaces).map(|(rows, spaces)| {
            rows.iter().filter(|row| spaces.contains(&row.space_id)).map(|row| row.count).sum::<i64>()
        });
        let dms = self.dms.as_ref().zip(org_id).map(|(rows, org_id)| {
            rows.iter().filter(|row| row.org_id == org_id).map(|row| row.unread).sum::<i64>()
        });
        // Con una de las dos mitades basta para decir algo: es lo que se sabe.
        // Sin ninguna, nada.
        self.state.comms = match (channels, dms) {
            (None, None) => None,
            (channels, dms) => Some(channels.unwrap_or(0) + dms.unwrap_or(0)),
        };
        // En ámbar y contados, no listados: es un «míralo cuando puedas». Lo
        // que no es `online` —`offline`, `pending`— pide que alguien lo mire.
        self.state.servers = self.servers.as_ref().zip(org_id).map(|(rows, org_id)| {
            rows.iter().filter(|row| row.org_id == org_id && row.status != "online").count() as i64
        });
    }
}

/// Cada cosa que se pregunta por separado. La comunicación son dos.
#[derive(Clone, Copy)]
enum Source {
    Notifications,
    Channels,
    Dms,
    Servers,
    Invitations,
}

pub(crate) const SOURCES: usize = 5;

/// Los contadores de este core.
pub struct Counters {
    core: Core,
}

impl Core {
    pub fn counters(&self) -> Counters {
        Counters { core: self.clone() }
    }
}

impl Counters {
    pub fn state(&self) -> CountersState {
        self.core.inner.counters.lock().expect("counters lock").state.clone()
    }

    /// Cambia lo que hay detrás, vuelve a contar y avisa si algún número se
    /// movió. Con el cerrojo ya suelto.
    fn update(&self, change: impl FnOnce(&mut CountersData)) {
        let changed = {
            let mut data = self.core.inner.counters.lock().expect("counters lock");
            let before = data.state.clone();
            change(&mut data);
            data.recount();
            (data.state != before).then(|| data.state.clone())
        };
        if let Some(state) = changed {
            self.core.inner.listener.counters_changed(state);
        }
        // La lista de comunicación pinta estas mismas listas: se mueve con
        // ellas aunque el número del riel no cambie (un mensaje más de la
        // misma persona, el otro que lee).
        self.core.comms().publish();
    }

    /// [`Self::update`] with an answer: nothing if it is not for who is in now.
    fn update_for(&self, asked: Asked, change: impl FnOnce(&mut CountersData)) -> bool {
        let mut theirs = false;
        self.update(|data| {
            theirs = self.core.is_theirs(asked);
            if theirs {
                change(data);
            }
        });
        theirs
    }

    /// Lo sin leer de cada canal y las conversaciones privadas, tal como
    /// llegaron: de todas las organizaciones. Quien las pinta las acota.
    pub(crate) fn conversations(&self) -> (Option<Vec<ChatUnread>>, Option<Vec<DmSummary>>) {
        let data = self.core.inner.counters.lock().expect("counters lock");
        (data.chat.clone(), data.dms.clone())
    }

    /// El otro leyó esa conversación hasta `at` (`dm:read`): se apunta en su
    /// fila, sin volver a pedir la lista. Lo sin leer de uno no cambia.
    pub(crate) fn direct_read(&self, conversation_id: &str, at: &str) {
        self.update(|data| {
            if let Some(direct) = data.dms.iter_mut().flatten().find(|direct| direct.conversation_id == conversation_id) {
                direct.other_read_at = Some(at.to_string());
            }
        });
    }

    /// From here on, one is not in that group and what was asked for of it
    /// before is refused. Without telling the screen: [`Self::let_go_of_group`] does.
    pub(crate) fn note_left(&self, conversation_id: &str) {
        self.core.inner.counters.lock().expect("counters lock").leave(conversation_id);
    }

    /// A part of `Comms::let_go_of_group`, which is what has to be called. The
    /// server takes the rows of the group out of the bell, so it is counted again.
    pub(crate) fn let_go_of_group(&self, conversation_id: &str) {
        self.update(|data| {
            if let Some(rows) = data.dms.as_mut() {
                rows.retain(|direct| direct.conversation_id != conversation_id);
            }
        });
        self.reload_soon(Source::Notifications);
    }

    fn read<T>(&self, read: impl FnOnce(&CountersData) -> T) -> T {
        read(&self.core.inner.counters.lock().expect("counters lock"))
    }

    pub(crate) fn clock(&self) -> u64 {
        self.read(|data| data.stays.clock())
    }

    /// See `Stays::holds`.
    pub(crate) fn holds(&self, conversation_id: &str, asked: Asked) -> bool {
        self.core.is_theirs(asked) && self.read(|data| data.stays.holds(conversation_id, asked))
    }

    /// See `Stays::same_stay`.
    pub(crate) fn same_stay(&self, conversation_id: &str, asked: Asked) -> bool {
        self.core.is_theirs(asked) && self.read(|data| data.stays.same_stay(conversation_id, asked))
    }

    /// Whether what was asked for of a conversation can be given to who is in
    /// now.
    pub(crate) fn vouch(&self, conversation: &Conversation, asked: Asked) -> Result<(), ApiError> {
        if !self.core.is_theirs(asked) {
            return Err(ApiError::SessionExpired);
        }
        match conversation {
            Conversation::Direct { conversation_id } if !self.holds(conversation_id, asked) => Err(crate::dm_group::not_in_group()),
            _ => Ok(()),
        }
    }

    pub(crate) fn left_since(&self, asked: Asked) -> Vec<String> {
        self.read(|data| data.stays.left_since(asked))
    }

    /// One was in that group, and is not now.
    pub(crate) fn is_out(&self, conversation_id: &str) -> bool {
        self.read(|data| data.stays.is_out(conversation_id))
    }

    /// The groups one is in, of every organization.
    pub(crate) fn groups(&self) -> Vec<DmSummary> {
        self.read(|data| data.groups.clone())
    }

    /// Puts a list. Of a group one left since, or came into since, what there is
    /// stays: the list speaks of before. Returns what was put: nothing if it is
    /// not for whoever is in now.
    fn directs_arrived(&self, rows: Vec<DmSummary>, asked: Asked) -> Option<Vec<DmSummary>> {
        let mut put = Vec::new();
        let theirs = self.update_for(asked, |data| {
            let held = std::mem::take(&mut data.groups);
            let has = |rows: &[DmSummary], group: &DmSummary| rows.iter().any(|row| row.conversation_id == group.conversation_id);
            put = rows.into_iter().filter(|row| data.stays.holds(&row.conversation_id, asked)).collect();
            for group in held.iter().rev().filter(|group| !data.stays.same_stay(&group.conversation_id, asked)) {
                if !has(&put, group) {
                    put.insert(0, group.clone());
                }
            }
            crate::comms::keep_sightings(&mut put, data.dms.as_deref().unwrap_or_default());
            data.groups = put.iter().filter(|direct| direct.is_group()).cloned().collect();
            for group in data.groups.iter().filter(|group| !has(&held, group)) {
                data.stays.entered(&group.conversation_id);
            }
            data.dms = Some(put.clone());
        });
        theirs.then_some(put)
    }

    /// Somebody showed up (`presence:changed`): their direct row, if any,
    /// carries the new sighting without asking for the list again.
    pub(crate) fn apply_sighting(&self, user_id: &str, seen: &str) {
        self.update(|data| {
            crate::comms::note_sighting(data.dms.iter_mut().flatten(), user_id, seen);
        });
    }

    /// Esa conversación se acaba de marcar leída: su contador se quita ya,
    /// sin volver a contar todos los canales por un cambio que se sabe
    /// (`markRead` en `chat.store.ts` y `dm.store.ts`), y luego se le
    /// pregunta al servidor. Lo segundo no es de adorno: un mensaje que
    /// llega hace que se vuelva a contar, y esa cuenta puede haberse pedido
    /// antes de marcar y llegar después, con el número viejo.
    pub(crate) fn conversation_read(&self, conversation: &Conversation, asked: Asked) {
        if self.vouch(conversation, asked).is_err() {
            return;
        }
        match conversation {
            Conversation::Channel { space_id } => {
                self.update_for(asked, |data| {
                    if let Some(rows) = data.chat.as_mut() {
                        rows.retain(|row| &row.space_id != space_id);
                    }
                });
                self.reload_soon(Source::Channels);
            }
            Conversation::Direct { conversation_id } => {
                self.update_for(asked, |data| {
                    if let Some(direct) = data.dms.iter_mut().flatten().find(|direct| &direct.conversation_id == conversation_id) {
                        direct.unread = 0;
                    }
                });
                self.reload_soon(Source::Dms);
            }
        }
    }

    /// La cuenta de la campana, sabida por la bandeja al leer algo: baja ya,
    /// sin esperar a volver a preguntar. Sólo si es de la organización que se
    /// mira.
    pub(crate) fn set_notifications(&self, org_id: &str, unread: i64, asked: Asked) {
        self.update_for(asked, |data| {
            if data.state.org_id.as_deref() == Some(org_id) {
                data.state.notifications = Some(unread);
            }
        });
    }

    /// Vuelve a contar lo sin leer de los canales ya: tras seguir o
    /// silenciar uno, que el servidor cuenta distinto.
    pub(crate) async fn reload_channels(&self) {
        self.load_one(Source::Channels).await;
    }

    /// Lights up direct rows with a fresher `last_seen_at` from the people
    /// list, without waiting for `/dm/` to be asked again.
    pub(crate) fn merge_presence(&self, org_id: &str, people: &[crate::comms_wire::Person], asked: Asked) {
        self.update_for(asked, |data| {
            crate::comms::fresher_presence(data.dms.as_deref_mut().unwrap_or_default(), org_id, people);
        });
    }

    /// Vuelve a pedir las conversaciones privadas ya, sin respiro: tras
    /// abrir una, que tiene que estar en la lista para poder elegirla.
    pub(crate) async fn reload_directs(&self) {
        self.load_one(Source::Dms).await;
    }

    /// Cuenta para esa organización. Sin ninguna —alguien a quien acaban de
    /// invitar y todavía no es de nada— sólo se preguntan las invitaciones,
    /// que es justo lo que esa persona tiene que ver.
    ///
    /// Al cambiar de organización los números de la anterior se quitan antes
    /// de preguntar: si la carga nueva falla, lo que queda es nada, y no la
    /// cuenta de otra organización.
    pub async fn load(&self, org_id: Option<String>) {
        let org_id = org_id.filter(|id| !id.is_empty());
        self.update(|data| {
            if data.state.org_id != org_id {
                data.state.org_id = org_id;
                data.state.notifications = None;
                data.chat = None;
                data.dms = None;
                data.servers = None;
            }
        });
        self.refresh().await;
    }

    /// Vuelve a preguntarlo todo para la organización que se mira: al entrar,
    /// y cuando el stream vuelve de una caída, que es cuando pudo pasar algo
    /// sin que llegara su evento.
    pub async fn refresh(&self) {
        // A la vez, cada una en su tarea: ninguna espera a otra, y una que
        // tarda o falla no retrasa los demás números.
        let loads = [Source::Notifications, Source::Channels, Source::Dms, Source::Servers, Source::Invitations].map(|source| {
            let counters = self.core.counters();
            tokio::spawn(async move { counters.load_one(source).await })
        });
        for load in loads {
            let _ = load.await;
        }
    }

    /// Pregunta una cosa. Si falla, se queda lo que hubiera: lo último que se
    /// supo, o nada si no se llegó a saber.
    async fn load_one(&self, source: Source) {
        let asked = self.core.asked();
        let org_id = self.state().org_id;
        if matches!(source, Source::Invitations) {
            let Ok(pending) = self.core.get_list::<serde::de::IgnoredAny>("/api/v1/invitations/").await else { return };
            self.update_for(asked, |data| data.state.invitations = Some(pending.len() as i64));
            return;
        }
        // Lo demás es de una organización: sin ella no hay nada que contar,
        // y a la campana no se le pregunta, que contestaría con lo de todas.
        let Some(org_id) = org_id else { return };
        match source {
            Source::Notifications => {
                // `limit=1`: sólo hace falta la cuenta, y con cero el servidor
                // manda una página entera de cincuenta filas.
                let path = format!("/api/v1/notifications/?orgId={org_id}&limit=1");
                let Ok(feed) = self.core.get::<Feed>(&path).await else { return };
                // La respuesta de una organización que ya no es la que se
                // mira no se pone. Nor one that counts a group left since:
                // leaving it already asks again.
                self.update_for(asked, |data| {
                    if data.state.org_id.as_deref() == Some(org_id.as_str()) && data.stays.left_since(asked).is_empty() {
                        data.state.notifications = Some(feed.unread);
                    }
                });
            }
            Source::Channels => {
                let Ok(rows) = self.core.get_list::<ChatUnread>("/api/v1/chat/unread").await else { return };
                self.update_for(asked, |data| data.chat = Some(rows));
            }
            Source::Dms => {
                let asked_at = Instant::now();
                // A server that does not know the groups ignores it.
                let Ok(rows) = self.core.get_list::<DmSummary>("/api/v1/dm/?groups=1").await else { return };
                let rows = self.core.comms().with_missing_groups(rows).await;
                let Some(rows) = self.directs_arrived(rows, asked) else { return };
                // Con ellas, los avisos saben qué mensaje privado era nuevo.
                self.core.notices().directs_loaded(&rows, asked_at, asked);
                self.core.comms().back_in_closed_group();
            }
            Source::Servers => {
                let Ok(rows) = self.core.get_list::<ServerStatus>("/api/v1/servers/").await else { return };
                self.update_for(asked, |data| data.servers = Some(rows));
            }
            Source::Invitations => {}
        }
    }

    /// Vuelve a preguntar una cosa tras un respiro, y sólo la última vez que
    /// se pidió. Como en «Mi trabajo»: no se corta a la anterior, se retira
    /// sola si ya no es la última.
    fn reload_soon(&self, source: Source) {
        let turns = &self.core.inner.counter_reloads[source as usize];
        let turn = turns.fetch_add(1, Ordering::SeqCst) + 1;
        let counters = self.core.counters();
        tokio::spawn(async move {
            tokio::time::sleep(COALESCE).await;
            if counters.core.inner.counter_reloads[source as usize].load(Ordering::SeqCst) != turn {
                return;
            }
            counters.load_one(source).await;
        });
    }

    /// Un evento del servidor: se vuelve a contar lo que ese evento mueve.
    ///
    /// Se pregunta otra vez en vez de sumar uno: quien sabe cuánto hay sin
    /// leer es el servidor (lo propio no cuenta, lo de un canal silenciado
    /// tampoco), y una suma local se va separando de la verdad sin que nada
    /// lo delate. Los servidores no tienen evento: su estado se decide al
    /// leerlo, y se vuelve a leer al entrar, al cambiar de organización y al
    /// recuperar el stream.
    pub(crate) fn server_event(&self, event: &ServerEvent) {
        if rings_bell(&event.event, &event.data) {
            self.reload_soon(Source::Notifications);
        }
        match event.event.as_str() {
            "chat:message" => self.reload_soon(Source::Channels),
            "dm:message" | "dm-group:message" | "dm-group:changed" => self.reload_soon(Source::Dms),
            // The server takes the rows of that group out of the bell.
            "dm-group:removed" => {
                self.reload_soon(Source::Notifications);
                self.reload_soon(Source::Dms);
            }
            // Entrar a una organización es haber aceptado su invitación,
            // quizá en otro dispositivo.
            "org:membership" => self.reload_soon(Source::Invitations),
            _ => {}
        }
    }

    /// Se leyeron las invitaciones de quien mira (al abrirlas, aceptar o
    /// rechazar una): el número del riel, sin esperar a la próxima carga.
    pub(crate) fn invitations_seen(&self, pending: i64) {
        self.update(|data| data.state.invitations = Some(pending));
    }

    /// El árbol de una organización llegó: sus espacios son sus canales,
    /// también la sala general, que el árbol no pinta.
    pub(crate) fn spaces_loaded(&self, org_id: &str, space_ids: Vec<String>) {
        self.update(|data| {
            data.spaces.insert(org_id.to_string(), space_ids);
        });
    }

    /// Plataforma leyó los servidores (o sondeó a sus agentes): el número
    /// del riel sale de la misma lista que los puntos del panel, y no de otra
    /// pregunta que pudo contestar otra cosa.
    pub(crate) fn servers_seen(&self, servers: &[crate::platform::Server]) {
        let rows = servers
            .iter()
            .map(|server| ServerStatus {
                org_id: server.org_id.clone(),
                status: server.status.as_str().to_string(),
            })
            .collect();
        self.update(|data| data.servers = Some(rows));
    }

    /// Al salir: los números de una persona no son los de la siguiente.
    pub(crate) fn clear(&self) {
        self.update(|data| {
            let mut stays = std::mem::take(&mut data.stays);
            stays.forget();
            *data = CountersData { stays, ..CountersData::default() };
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Breakages it catches: a group one has left still counted as one of
    /// theirs, or its stay still open; another group going with it.
    #[test]
    fn leaving_a_group_takes_it_out_and_ends_the_stay_at_once() {
        let group = |id: &str| DmSummary { conversation_id: id.into(), kind: crate::dm_group::GROUP_KIND.into(), ..Default::default() };
        let mut data = CountersData { groups: vec![group("g1"), group("g2")], ..Default::default() };
        data.stays.entered("g1");
        data.stays.entered("g2");
        data.leave("g1");
        let left: Vec<&str> = data.groups.iter().map(|group| group.conversation_id.as_str()).collect();
        assert_eq!(left, ["g2"]);
        assert!(data.stays.is_out("g1") && !data.stays.is_out("g2"));
    }

    /// Rotura que atrapa: pintar un «0»; pintar algo cuando la cuenta no se
    /// pudo cargar; escribir «10» en la campana o «100» en el riel, que no
    /// caben; poner el «+» ya en el tope («9+» con nueve).
    #[test]
    fn a_counter_says_nothing_at_zero_and_stops_at_its_cap() {
        assert_eq!(count_badge(None, BELL_CAP), None);
        assert_eq!(count_badge(Some(0), BELL_CAP), None);
        assert_eq!(count_badge(Some(-1), BELL_CAP), None);
        assert_eq!(count_badge(Some(1), BELL_CAP).as_deref(), Some("1"));
        assert_eq!(count_badge(Some(9), BELL_CAP).as_deref(), Some("9"));
        assert_eq!(count_badge(Some(10), BELL_CAP).as_deref(), Some("9+"));
        assert_eq!(count_badge(Some(99), RAIL_CAP).as_deref(), Some("99"));
        assert_eq!(count_badge(Some(100), RAIL_CAP).as_deref(), Some("99+"));
    }

    /// Rotura que atrapa: «Comunicación (0)»; un nombre sin su cuenta; la
    /// cuenta recortada al tope del dibujo («(99+)» habiendo ciento veinte).
    #[test]
    fn a_label_carries_what_is_pending() {
        assert_eq!(counted_label("Comunicación", Some(3)), "Comunicación (3)");
        assert_eq!(counted_label("Comunicación", Some(120)), "Comunicación (120)");
        assert_eq!(counted_label("Comunicación", Some(0)), "Comunicación");
        assert_eq!(counted_label("Comunicación", None), "Comunicación");
    }

    /// Rotura que atrapa: un mensaje de canal o un directo que no refrescan
    /// la campana (se veían al reiniciar); releerla en cada paso de un run o
    /// de un despliegue; releerla por un backup que salió bien; darla por
    /// tocada con un evento que no deja fila.
    #[test]
    fn the_bell_rings_for_what_leaves_a_row() {
        for event in ["chat:message", "dm:message", "task:assigned", "report:new", "post:comment"] {
            assert!(rings_bell(event, "{}"), "{event} deja fila");
        }
        for event in ["task:move", "chat:reaction", "dm:read", "ping", "org:membership"] {
            assert!(!rings_bell(event, "{}"), "{event} no deja fila");
        }
        assert!(rings_bell("ci:run", r#"{"status":"completed"}"#));
        assert!(!rings_bell("ci:run", r#"{"status":"in_progress"}"#));
        assert!(rings_bell("deploy:status", r#"{"status":"succeeded"}"#));
        assert!(rings_bell("deploy:status", r#"{"status":"failed"}"#));
        assert!(!rings_bell("deploy:status", r#"{"status":"running"}"#));
        assert!(rings_bell("backup:status", r#"{"status":"failed"}"#));
        assert!(!rings_bell("backup:status", r#"{"status":"succeeded"}"#));
        assert!(!rings_bell("ci:run", "no es json"));
    }

    struct Nowhere;

    impl crate::Storage for Nowhere {
        fn get(&self, _key: &str) -> Option<String> {
            None
        }
        fn set(&self, _key: &str, _value: &str) -> Result<(), String> {
            Ok(())
        }
        fn remove(&self, _key: &str) {}
    }

    impl crate::Listener for Nowhere {
        fn session_changed(&self, _session: Option<crate::Session>) {}
    }

    /// Breakage it catches: a list asked for before one came into a group, and
    /// delivered after, taking it away.
    #[test]
    fn a_list_from_before_a_group_leaves_it_where_it_is() {
        let core = Core::new(crate::Config::new("http://127.0.0.1:9".to_string()), std::sync::Arc::new(Nowhere), std::sync::Arc::new(Nowhere)).unwrap();
        let counters = core.counters();
        let group = DmSummary { conversation_id: "g1".into(), kind: crate::dm_group::GROUP_KIND.into(), ..DmSummary::default() };
        let before = core.asked();
        counters.directs_arrived(vec![group.clone()], before);
        assert_eq!(counters.directs_arrived(vec![], before).unwrap(), [group]);
        assert_eq!(counters.groups().len(), 1);
        assert!(counters.directs_arrived(vec![], core.asked()).unwrap().is_empty(), "one asked for since is the one that says");
    }

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    /// El contrato con el servidor, para lo que estos contadores leen: los
    /// ficheros los escribe Go con sus structs de verdad
    /// (`core_contract_test.go`). Está aquí y no en `tests/contract.rs`
    /// porque estos tipos no salen del core: se lee lo que se cuenta, y lo
    /// demás de cada forma es de pantallas que todavía no existen.
    ///
    /// Rotura que atrapa: que en Go se renombre `unread`, `spaceId`, `count`,
    /// `orgId` o `status` y el contador se quede sin número sin que nada
    /// falle.
    #[test]
    fn what_is_counted_is_what_the_server_writes() {
        let feed: Feed = serde_json::from_str(&fixture("notification_feed.json")).unwrap();
        assert_eq!(feed.unread, 3);

        let channel: ChatUnread = serde_json::from_str(&fixture("chat_unread.json")).unwrap();
        assert_eq!((channel.space_id.as_str(), channel.count), ("e8bd6d46-a9ab-494e-ac29-de84d80a55f4", 4));

        let dm: DmSummary = serde_json::from_str(&fixture("dm_summary.json")).unwrap();
        assert_eq!((dm.org_id.as_str(), dm.unread), ("35d32154-922f-47dc-a6d9-051d4e78ae8a", 2));

        let server: ServerStatus = serde_json::from_str(&fixture("server_response.json")).unwrap();
        assert_eq!((server.org_id.as_str(), server.status.as_str()), ("35d32154-922f-47dc-a6d9-051d4e78ae8a", "offline"));
    }
}
