//! «Mi trabajo»: todo lo abierto en todos los espacios, una pregunta cada vez.
//!
//! Vino de `app/src/store/mywork.store.ts`, regla por regla. Cada una está ahí
//! porque algo falló antes, y su prueba en `tests/mywork.rs` lleva la rotura
//! que atrapa. La pantalla ya no decide nada de esto: manda intenciones
//! (`set_lens`, `set_watching`…) y pinta el estado que le llega por
//! `Listener::my_work_changed`.

pub mod board;
pub mod calendar;
pub mod filter;
pub mod list;
pub mod today;
mod types;

use std::sync::atomic::Ordering;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::dates::due_day;
use crate::error::ApiError;
use crate::tree::{folder_list_ids, node_name, SpaceTree};
use crate::Core;

pub use board::{
    can_drop, work_board, BoardAssignee, BoardCard, BoardColumn, BoardPr, BoardTag, BoardStatus, DropVerdict, BAD_TRANSITION, COLUMN_MISSING,
};
pub use calendar::{
    calendar_chips, calendar_tone, day_detail_opens_up, day_title, lane_open_by_default, month_start, month_title, month_view, tone_is_high, unscheduled,
    week_start, week_title, week_view, weekday_name, CalendarChip, CalendarCursor, CalendarDay, CalendarView, CalendarWeek, MonthView,
    ToneCount, WeekSummary, WeekView, CALENDAR_TONES,
};
pub use filter::{filter_options, AssigneeOption, matches_filter, FilterOptions, TaskFilter, NOBODY, PRIORITIES};
pub use list::{day_and_month, due_label, empty_reason, work_groups, DueLabel, WorkGroup, WorkRow};
pub use today::{
    today_refusal_phrase, today_sections, today_target, Brief, BriefCounts, BriefLine, BriefSections, TodayOpened, TodaySection, TodayTarget,
    TODAY_DOC_UNSAVED, TODAY_ORG_GONE,
};
pub use types::{MyWorkState, OpenTask, ScopeKind, WorkLens, WorkScope};

/// Un respiro antes de recargar.
///
/// Mover cinco tarjetas seguidas —lo normal cuando alguien ordena su tablero,
/// y exactamente lo que hace el MCP— son cinco eventos en un segundo. Sin esto
/// serían cinco peticiones para llegar al mismo sitio.
const COALESCE: Duration = Duration::from_millis(400);

const PREFERENCES_KEY: &str = "mywork";


/// Lo que se recuerda entre arranques: la lente y el interruptor.
///
/// El trabajo no: una lista vieja de pendientes es peor que un momento sin
/// ninguna. El ámbito tampoco: es donde hiciste clic hace un rato, y abrir la
/// app acotada a una lista que ya no recuerdas haber elegido es un filtro que
/// parece que faltan datos.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Preferences {
    lens: WorkLens,
    include_closed: bool,
}

#[derive(Deserialize)]
struct Envelope {
    #[serde(default)]
    data: Option<Vec<OpenTask>>,
    error: Option<String>,
    message: Option<String>,
}

/// Qué pregunta responde una carga.
fn scope_key(scope: Option<&WorkScope>) -> String {
    match scope {
        Some(scope) => format!("{:?}:{}", scope.kind, scope.id),
        None => String::new(),
    }
}

fn key_of(org_id: Option<&str>, lens: WorkLens, include_closed: bool, scope: Option<&WorkScope>) -> String {
    format!("{}|{:?}|{}|{}", org_id.unwrap_or(""), lens, include_closed, scope_key(scope))
}

/// Las tareas que caen dentro de un ámbito.
///
/// Una lista y un espacio se leen de la propia tarea. Una carpeta no: la
/// tarea no sabe de qué carpeta cuelga su lista, así que se le pregunta al
/// árbol qué listas hay bajo ella, subcarpetas incluidas. Una carpeta que no
/// está en el árbol no tiene ninguna.
pub fn in_scope(tasks: Vec<OpenTask>, scope: &WorkScope, spaces: &[SpaceTree]) -> Vec<OpenTask> {
    match scope.kind {
        ScopeKind::List => tasks.into_iter().filter(|task| task.list_id == scope.id).collect(),
        ScopeKind::Space => tasks.into_iter().filter(|task| task.space_id == scope.id).collect(),
        ScopeKind::Folder => {
            let lists = folder_list_ids(spaces, &scope.id).unwrap_or_default();
            tasks.into_iter().filter(|task| lists.contains(&task.list_id)).collect()
        }
    }
}

/// «Mi trabajo» de este core. Barato de pedir: es el mismo cada vez.
pub struct MyWork {
    pub(crate) core: Core,
}

impl Core {
    pub fn my_work(&self) -> MyWork {
        MyWork { core: self.clone() }
    }
}

impl MyWork {
    pub fn state(&self) -> MyWorkState {
        self.core.inner.my_work.lock().expect("my work lock").clone()
    }

    /// Cambia el estado y avisa, con el cerrojo ya suelto.
    fn update(&self, change: impl FnOnce(&mut MyWorkState)) {
        let state = {
            let mut state = self.core.inner.my_work.lock().expect("my work lock");
            change(&mut state);
            state.clone()
        };
        self.core.inner.listener.my_work_changed(state);
    }

    pub(crate) fn restore_preferences(&self) {
        let Some(raw) = self.core.inner.storage.get(PREFERENCES_KEY) else { return };
        let Ok(saved) = serde_json::from_str::<Preferences>(&raw) else { return };
        let mut state = self.core.inner.my_work.lock().expect("my work lock");
        state.lens = saved.lens;
        state.include_closed = saved.include_closed;
    }

    fn save_preferences(&self) {
        let state = self.state();
        let saved = Preferences { lens: state.lens, include_closed: state.include_closed };
        if let Ok(raw) = serde_json::to_string(&saved) {
            let _ = self.core.inner.storage.set(PREFERENCES_KEY, &raw);
        }
    }

    pub fn set_lens(&self, lens: WorkLens) {
        self.update(|state| state.lens = lens);
        self.save_preferences();
    }

    pub fn set_include_closed(&self, on: bool) {
        self.update(|state| state.include_closed = on);
        self.save_preferences();
    }

    /// Acota a una lista, a una carpeta o a un espacio, sellado con la
    /// organización desde la que se eligió. `None` quita el filtro.
    pub fn set_scope(&self, scope: Option<WorkScope>) {
        self.update(|state| state.scope = scope);
    }

    /// El árbol se volvió a cargar, y el ámbito es un nodo suyo.
    ///
    /// Si el nodo ya no está (lo borraron, o el árbol es de otra
    /// organización), el ámbito se tira, igual que se tira el de otra
    /// organización al cargar: quedarse filtrando por algo que no existe es
    /// una pantalla vacía, con su pastilla, que parece que no hay trabajo.
    /// Hasta el 17-nov-2026 sólo se tiraba el de una carpeta; una lista o un
    /// espacio borrados dejaban esa pantalla (command-and-control-382). Si
    /// sigue, se le pone el nombre que tenga ahora.
    ///
    /// Se avisa a quien pinta sólo si algo cambió: el árbol se recarga a
    /// menudo y cada aviso repinta la pantalla. Salvo con una carpeta, que
    /// avisa siempre: lo que hay dentro se le pregunta al árbol, y una lista
    /// creada o movida a ella trae sus tareas sin que el ámbito cambie.
    pub(crate) fn tree_reloaded(&self) -> bool {
        let Some(scope) = self.state().scope else { return false };
        let spaces = self.core.tree().state().spaces;
        let name = node_name(&spaces, scope.kind.node_kind(), &scope.id);
        if scope.kind != ScopeKind::Folder && name.as_deref() == Some(scope.name.as_str()) {
            return false;
        }
        let mut dropped = false;
        self.update(|state| {
            // El mismo de antes: si mientras tanto se acotó a otro nodo, lo
            // que se sabe de aquél no es de éste.
            if !state.scope.as_ref().is_some_and(|now| now.kind == scope.kind && now.id == scope.id) {
                return;
            }
            match name {
                Some(name) => {
                    if let Some(now) = state.scope.as_mut() {
                        now.name = name;
                    }
                }
                None => {
                    state.scope = None;
                    dropped = true;
                }
            }
        });
        dropped
    }

    /// Lo que hay que pintar: las tareas cargadas, dentro del ámbito puesto.
    pub fn visible(&self) -> Vec<OpenTask> {
        let state = self.state();
        match &state.scope {
            None => state.tasks,
            Some(scope) => in_scope(state.tasks, scope, &self.core.tree().state().spaces),
        }
    }

    /// Lo visible que además pasa el filtro de la barra.
    pub fn filtered(&self, filter: &TaskFilter) -> Vec<OpenTask> {
        let visible = self.visible();
        if !filter.is_filtering() {
            return visible;
        }
        visible.into_iter().filter(|task| matches_filter(task, filter)).collect()
    }

    pub async fn load(&self, org_id: Option<String>) {
        let turn = self.core.inner.my_work_turn.fetch_add(1, Ordering::SeqCst) + 1;
        // Un filtro de otra organización se tira.
        //
        // Una lista es de una organización concreta, así que al cambiar se
        // quedaba filtrando por algo que ahí no existe: la pantalla salía
        // vacía y parecía que no tenías trabajo. Se le pregunta **al ámbito**
        // de dónde es, no a la carga anterior de dónde era: la primera carga
        // de la sesión no tiene anterior, y con esa otra pregunta tiraba el
        // filtro que acababa de poner un clic.
        self.update(|state| {
            if state.scope.as_ref().is_some_and(|scope| scope.org_id != org_id) {
                state.scope = None;
            }
            state.org_id = org_id.clone();
            state.loading = true;
            state.error = None;
        });

        let asked = self.state();
        let asked_key = key_of(org_id.as_deref(), asked.lens, asked.include_closed, asked.scope.as_ref());
        *self.core.inner.my_work_loading_key.lock().expect("my work loading lock") = Some((turn, asked_key.clone()));

        let mut parts: Vec<String> = Vec::new();
        if let Some(org) = &org_id {
            parts.push(format!("orgId={org}"));
        }
        parts.push(asked.lens.query().to_string());
        if asked.include_closed {
            parts.push("status=all".to_string());
        }
        if let Some(scope) = &asked.scope {
            match scope.kind {
                ScopeKind::Space => parts.push(format!("spaceId={}", crate::chat::query_escaped(&scope.id))),
                ScopeKind::List => parts.push(format!("listId={}", crate::chat::query_escaped(&scope.id))),
                ScopeKind::Folder => {}
            }
        }
        parts.push("limit=200".to_string());
        let path = format!("/api/v1/tasks/?{}", parts.join("&"));

        let result = self.fetch(&path).await;
        {
            let mut loading_key = self.core.inner.my_work_loading_key.lock().expect("my work loading lock");
            if loading_key.as_ref().is_some_and(|(t, _)| *t == turn) {
                *loading_key = None;
            }
        }
        if self.core.inner.my_work_turn.load(Ordering::SeqCst) != turn {
            return;
        }

        match result {
            Ok(tasks) => self.update(|state| {
                state.tasks = tasks;
                state.loading = false;
                // Con lo que **se preguntó**, no con lo que haya puesto ahora:
                // si la lente cambió mientras llegaba la respuesta, lo cargado
                // no responde a la nueva y `ensure_loaded` tiene que verlo.
                state.loaded_key = Some(asked_key);
            }),
            Err(error) => self.update(|state| {
                state.error = Some(error.to_string());
                state.loading = false;
                state.tasks = Vec::new();
            }),
        }
    }

    async fn fetch(&self, path: &str) -> Result<Vec<OpenTask>, ApiError> {
        let reply = self.core.request("GET", path, None, true).await?;
        let envelope = serde_json::from_str::<Envelope>(&reply.body).ok();
        if reply.status >= 400 {
            let code = envelope.as_ref().and_then(|e| e.error.clone()).unwrap_or_default();
            let message = envelope.and_then(|e| e.message).unwrap_or_else(|| code.clone());
            return Err(ApiError::Server { status: reply.status, code, message });
        }
        let mut tasks = envelope.and_then(|e| e.data).unwrap_or_default();
        for task in &mut tasks {
            // El día, ya resuelto: que ninguna pantalla tenga que leer `dueAt`.
            task.due_day = due_day(task.due_at.as_deref()).map(|day| day.to_string());
        }
        Ok(tasks)
    }

    fn is_stale(&self, state: &MyWorkState, org_id: Option<&str>) -> bool {
        let foreign_scope = state.scope.as_ref().is_some_and(|scope| scope.org_id.as_deref() != org_id);
        let answered = state.loaded_key.as_deref()
            == Some(key_of(org_id, state.lens, state.include_closed, state.scope.as_ref()).as_str());
        foreign_scope || !answered
    }

    fn is_loading_key(&self, key: &str) -> bool {
        self.core
            .inner
            .my_work_loading_key
            .lock()
            .expect("my work loading lock")
            .as_ref()
            .is_some_and(|(_, loading)| loading == key)
    }

    pub(crate) fn has_loaded_or_loading(&self) -> bool {
        self.state().loaded_key.is_some()
            || self.core.inner.my_work_loading_key.lock().expect("my work loading lock").is_some()
    }

    /// Whether a settled, error-free task list has drifted from its current
    /// scope/lens and needs `ensure_loaded`. Never returns `true` before the
    /// initial load, while a load for the same key is running, or after an
    /// error (so reactive observers never spin in a retry loop).
    pub fn needs_scope_reload(&self, org_id: Option<&str>) -> bool {
        let state = self.state();
        let target_key = key_of(org_id, state.lens, state.include_closed, state.scope.as_ref());
        state.loaded_key.is_some()
            && !state.loading
            && state.error.is_none()
            && !self.is_loading_key(&target_key)
            && self.is_stale(&state, org_id)
    }

    /// Carga sólo si lo que hay no responde ya a lo que se pregunta.
    ///
    /// Volver a «Mi trabajo» pedía la lista entera cada vez aunque no hubiera
    /// cambiado nada: lo que cambia ya llega por eventos. Sólo se pide de
    /// nuevo si cambió la organización, la lente o el interruptor, o si la
    /// última carga falló.
    pub async fn ensure_loaded(&self, org_id: Option<String>) {
        let state = self.state();
        let target_key = key_of(org_id.as_deref(), state.lens, state.include_closed, state.scope.as_ref());
        if self.is_loading_key(&target_key) {
            return;
        }
        if self.is_stale(&state, org_id.as_deref()) || state.error.is_some() {
            self.load(org_id).await;
        }
    }

    /// Seguir o dejar de seguir, y quitar la fila cuando deja de responder a
    /// la pregunta de la pantalla.
    pub async fn set_watching(&self, task_id: &str, on: bool) -> Result<(), ApiError> {
        let path = format!("/api/v1/tasks/{task_id}/watch");
        let reply = if on {
            self.core.request("POST", &path, Some("{}".to_string()), true).await?
        } else {
            self.core.request("DELETE", &path, None, true).await?
        };
        if reply.status >= 400 {
            let envelope = serde_json::from_str::<Envelope>(&reply.body).ok();
            let code = envelope.as_ref().and_then(|e| e.error.clone()).unwrap_or_default();
            let message = envelope.and_then(|e| e.message).unwrap_or_else(|| code.clone());
            return Err(ApiError::Server { status: reply.status, code, message });
        }
        if !on && self.state().lens == WorkLens::Watching {
            self.forget(task_id);
        }
        Ok(())
    }

    /// Today's brief. A failure leaves what was there only when it is this
    /// same person's: after a change of account it would be someone else's.
    pub async fn load_brief(&self) {
        self.load_brief_on(chrono::Local::now().date_naive()).await;
    }

    async fn load_brief_on(&self, today: chrono::NaiveDate) {
        let user = self.core.session().map(|session| session.id);
        *self.core.inner.brief_asked_on.lock().expect("brief ask lock") = Some(today);
        let answer = self.core.get_optional::<Brief>("/api/v1/me/brief").await;
        if self.core.session().map(|session| session.id) != user {
            return;
        }
        let mut held = self.core.inner.brief_owner.lock().expect("brief owner lock");
        match answer {
            Ok(brief) => {
                *held = user;
                drop(held);
                self.update(|state| state.brief = brief);
            }
            Err(_) if *held != user => {
                *held = None;
                drop(held);
                self.update(|state| state.brief = None);
            }
            Err(_) => {}
        }
    }

    /// The local day turned since the brief was last asked for: yesterday's
    /// is no longer «Hoy», and today's may be there by now. Only a brief
    /// someone asked for is followed.
    pub async fn new_day(&self, today: chrono::NaiveDate) {
        if self.day_turned(today) {
            self.load_brief_on(today).await;
        }
    }

    pub(crate) fn day_turned(&self, today: chrono::NaiveDate) -> bool {
        self.core.inner.brief_asked_on.lock().expect("brief ask lock").is_some_and(|day| day != today)
    }

    /// The stream came back, or the server said a brief is ready: read it
    /// again, if it was ever asked for.
    pub(crate) async fn reload_brief(&self) {
        if self.core.inner.brief_asked_on.lock().expect("brief ask lock").is_some() {
            self.load_brief().await;
        }
    }

    /// Logging out: nothing of this person's work stays for the next one.
    /// Only the lens and the closed switch survive, which are this
    /// machine's preferences.
    pub(crate) fn clear(&self) {
        *self.core.inner.brief_asked_on.lock().expect("brief ask lock") = None;
        *self.core.inner.brief_owner.lock().expect("brief owner lock") = None;
        self.core.inner.my_work_reloads.fetch_add(1, Ordering::SeqCst);
        self.update(|state| {
            *state = MyWorkState { lens: state.lens, include_closed: state.include_closed, ..MyWorkState::default() };
        });
    }

    /// «Visto» on the brief of `day`, the one on screen. If another brief
    /// arrived in between, that one has not been seen, and stays unmarked.
    pub async fn mark_brief_seen(&self, day: &str) -> Result<(), ApiError> {
        let Some(brief) = self.state().brief else { return Ok(()) };
        if brief.day != day || brief.seen_at.is_some() {
            return Ok(());
        }
        self.update(|state| {
            if let Some(b) = state.brief.as_mut().filter(|b| b.day == day) {
                b.seen_at = Some(chrono::Utc::now().to_rfc3339());
            }
        });
        let path = format!("/api/v1/me/brief/seen?day={day}");
        let result = self.core.call_ok("POST", &path, Some(serde_json::json!({}))).await;
        if result.is_err() {
            self.load_brief().await;
        }
        result
    }

    /// Follows a line of «Hoy».
    pub async fn open_today(&self, target: TodayTarget) -> TodayOpened {
        match target {
            TodayTarget::Request { code } => {
                if self.core.requests().show(Some(code)) {
                    self.core.requests().load().await;
                }
                TodayOpened::Here
            }
            TodayTarget::Task { task_id, org_id } => {
                if self.core.orgs().state().current_org_id.as_deref() != Some(org_id.as_str()) {
                    let gone = !self.core.orgs().state().orgs.iter().any(|org| org.id == org_id);
                    if !self.core.switch_org(&org_id).await {
                        let code = if gone { TODAY_ORG_GONE } else { TODAY_DOC_UNSAVED };
                        return TodayOpened::Refused { code: code.to_string() };
                    }
                }
                self.core.overview().leave();
                self.core.requests().leave();
                self.core.tasks().open(&task_id).await;
                TodayOpened::Here
            }
            TodayTarget::External { url } => TodayOpened::Outside { url },
            TodayTarget::Nowhere => TodayOpened::Here,
        }
    }

    /// Esa tarea ya no existe: fuera de aquí.
    ///
    /// Local y no una recarga: la fila ya no puede estar, y pedir la lista
    /// entera para quitar una que sabemos que se fue es más lento y puede
    /// fallar. Sin esto, borrar desde «Mi trabajo» dejaba la tarjeta pulsable.
    pub fn forget(&self, task_id: &str) {
        self.update(|state| state.tasks.retain(|task| task.id != task_id));
    }

    /// Cambia el vencimiento aquí, antes de que conteste el servidor, y
    /// devuelve el que tenía para poder deshacerlo. Arrastrar a un día y
    /// esperar la vuelta para ver la tarjeta moverse se lee como que el
    /// arrastre no funcionó.
    pub fn set_due_local(&self, task_id: &str, due_at: Option<String>) -> Option<String> {
        let mut previous = None;
        self.update(|state| {
            if let Some(task) = state.tasks.iter_mut().find(|task| task.id == task_id) {
                previous = task.due_at.take();
                task.due_day = due_day(due_at.as_deref()).map(|day| day.to_string());
                task.due_at = due_at;
            }
        });
        previous
    }

    /// Algo pasó con una tarea. Si es una de las que hay, se recarga.
    ///
    /// Sólo si ya la tenemos: una organización con movimiento emite eventos de
    /// tarjetas que a ti no te tocan, y recargar por cada una convertiría esta
    /// pantalla en una encuesta continua. El precio: una tarea que **entra**
    /// en tu trabajo no se refresca sola; eso llega a la campana.
    ///
    /// Salvo una tarea **nueva**: no puede estar todavía, y como la pantalla
    /// ya no recarga al volver a ella, sin esto no aparecería nunca. Y sólo si
    /// ya se cargó algo: si no, no hay lista que poner al día.
    pub fn task_event(&self, task_id: &str, new: bool) {
        let state = self.state();
        let ours = if new {
            state.loaded_key.is_some()
        } else {
            state.tasks.iter().any(|task| task.id == task_id)
        };
        if !ours {
            return;
        }

        // Cada evento pide turno, y tras el respiro sólo carga el último. No
        // se aborta al anterior: si ya pasó su respiro está a media carga, y
        // cortarlo ahí dejaría la pantalla en «cargando» para siempre.
        let turn = self.core.inner.my_work_reloads.fetch_add(1, Ordering::SeqCst) + 1;
        let work = self.core.my_work();
        crate::rt::spawn(async move {
            crate::rt::sleep(COALESCE).await;
            if work.core.inner.my_work_reloads.load(Ordering::SeqCst) != turn {
                return;
            }
            let org_id = work.state().org_id;
            work.load(org_id).await;
        });
    }
}
