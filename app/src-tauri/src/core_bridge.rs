//! El puente entre la pantalla y el core (`cac-core`).
//!
//! El core no sabe de Tauri: aquí se le da dónde guardar (un fichero en la
//! carpeta de datos de la app), se le traduce el aviso de «cambió la sesión»
//! a un evento que la pantalla escucha, y se exponen sus funciones como
//! comandos. No hay lógica: si algo de aquí decide algo, está en el sitio
//! equivocado y Android no lo va a tener.

use std::sync::{Arc, OnceLock};

use cac_core::comms_page::CommsEvent;
use cac_core::{ActivityState, ActivityView, Announcement, CallListsState, CommsState, Config, Core, FileStorage, InboxState, InvitationsState, Listener, MyWorkState, OpenListState, OrgSkillsState, OrgsState};
use cac_core::{RequestsState, Session, TaskState, ThreadState, TreeState, UsersState, VoiceState, WallState, WorkLens, WorkScope};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::calls_bridge;
use crate::comms_bridge::tell;
use crate::org_bridge;
use crate::tasks_bridge;

/// El evento con el que la pantalla se entera de un cambio de sesión.
pub const SESSION_EVENT: &str = "core://session";
/// Y el de «Mi trabajo»: lleva el estado entero, para pintarlo tal cual.
pub const MY_WORK_EVENT: &str = "core://mywork";

/// El core de este proceso. Vacío hasta `core_init`: la URL del servidor la
/// sabe la pantalla (`VITE_API_URL`), y hasta que no la dice no hay con quién
/// hablar.
#[derive(Default)]
pub struct CoreSlot(OnceLock<Core>);

impl CoreSlot {
    pub fn get(&self) -> Result<&Core, String> {
        self.0.get().ok_or_else(|| "core-not-ready".to_string())
    }
}

/// El token de acceso y el servidor, para lo que descarga por su cuenta
/// (adjuntos, exportar notas). `None` si no hay nadie dentro.
pub fn credentials(slot: &CoreSlot) -> Option<(String, String)> {
    let core = slot.get().ok()?;
    Some((core.access_token()?, core.base_url().to_string()))
}

/// Lo que la pantalla necesita saber de la sesión.
///
/// Lleva el token de acceso —dura minutos, y la pantalla lo usa para las
/// subidas y para el stream de eventos— y **nunca el de refresh**: ése no
/// sale de Rust. Guardián en la app: `auth.store.test.ts`.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    session: Option<Session>,
    access_token: Option<String>,
}

fn view(core: &Core) -> SessionView {
    SessionView { session: core.session(), access_token: core.access_token() }
}

#[derive(Serialize)]
pub struct ReplyView {
    status: u16,
    body: String,
}

/// Convierte el aviso del core en un evento de Tauri.
struct Forward {
    app: AppHandle,
}

impl Listener for Forward {
    fn session_changed(&self, _session: Option<Session>) {
        // Se vuelve a leer del core en vez de usar el argumento: el evento
        // lleva también el token, y así los dos salen de la misma foto.
        if let Ok(core) = self.app.state::<CoreSlot>().get() {
            // What may be done in each organization depends on who it is. Before
            // the session, which is told last.
            let _ = self.app.emit(org_bridge::ORGS_EVENT, core.orgs_view());
            let _ = self.app.emit(SESSION_EVENT, view(core));
        }
    }

    fn my_work_changed(&self, state: MyWorkState) {
        let _ = self.app.emit(MY_WORK_EVENT, state);
    }

    fn library_changed(&self, state: cac_core::LibraryChange) {
        let _ = self.app.emit(crate::library_bridge::LIBRARY_EVENT, state);
    }

    fn tree_changed(&self, state: TreeState) {
        let _ = self.app.emit(tasks_bridge::TREE_EVENT, state);
    }

    fn open_list_changed(&self, state: OpenListState) {
        let _ = self.app.emit(tasks_bridge::OPEN_LIST_EVENT, state);
    }

    fn task_changed(&self, state: TaskState) {
        let _ = self.app.emit(tasks_bridge::TASK_EVENT, state);
    }

    fn activity_changed(&self, state: Option<ActivityState>) {
        let _ = self.app.emit(tasks_bridge::ACTIVITY_EVENT, state.map(ActivityView::from));
    }

    fn comms_changed(&self, _: CommsState) {
        if let Ok(core) = self.app.state::<CoreSlot>().get() {
            tell(&self.app, CommsEvent::Lists(core.comms().view()));
        }
    }
    fn thread_changed(&self, state: ThreadState) {
        tell(&self.app, CommsEvent::Thread(state));
    }
    fn inbox_changed(&self, state: InboxState) {
        tell(&self.app, CommsEvent::Inbox(state));
    }
    fn wall_changed(&self, state: WallState) {
        tell(&self.app, CommsEvent::Wall(state));
    }
    fn requests_changed(&self, state: RequestsState) {
        tell(&self.app, CommsEvent::Requests(state.into()));
    }
    fn announce(&self, announcement: Announcement) {
        tell(&self.app, CommsEvent::Announce(announcement.into()));
    }

    fn voice_changed(&self, state: VoiceState) {
        let _ = self.app.emit(calls_bridge::VOICE_EVENT, state);
    }

    fn call_lists_changed(&self, state: CallListsState) {
        let _ = self.app.emit(calls_bridge::LISTS_EVENT, state);
    }

    fn orgs_changed(&self, _: OrgsState) {
        if let Ok(core) = self.app.state::<CoreSlot>().get() {
            let _ = self.app.emit(org_bridge::ORGS_EVENT, core.orgs_view());
        }
    }

    fn users_changed(&self, state: UsersState) {
        let _ = self.app.emit(org_bridge::USERS_EVENT, state);
    }

    fn invitations_changed(&self, state: InvitationsState) {
        let _ = self.app.emit(org_bridge::INVITATIONS_EVENT, state);
    }

    fn org_skills_changed(&self, state: OrgSkillsState) {
        let _ = self.app.emit(org_bridge::ORG_SKILLS_EVENT, state);
    }
}

/// Arranca el core y devuelve la sesión que hubiera guardada.
///
/// La pantalla lo espera **antes de pintar**: sin eso, el primer render no
/// sabría si hay alguien dentro y enseñaría el login un instante.
#[tauri::command]
pub fn core_init(app: AppHandle, slot: State<'_, CoreSlot>, base_url: String) -> Result<SessionView, String> {
    if slot.0.get().is_none() {
        let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
        let mut config = Config::for_page(base_url);
        config.client = Some("desktop".to_string());
        config.device = Some(cac_core::Device {
            kind: "desktop".into(),
            name: String::new(),
            os: std::env::consts::OS.into(),
            version: app.package_info().version.to_string(),
        });
        let core = Core::new(
            config,
            Arc::new(FileStorage::new(dir)),
            Arc::new(Forward { app: app.clone() }),
        )
        .map_err(|e| e.to_string())?;
        // Si otro `core_init` llegó antes, gana el suyo: son la misma cosa.
        if slot.0.set(core).is_ok() {
            calls_bridge::attach(slot.get()?);
        }
    }
    Ok(view(slot.get()?))
}

#[tauri::command]
pub fn core_session(slot: State<'_, CoreSlot>) -> Result<SessionView, String> {
    Ok(view(slot.get()?))
}

/// Cualquier llamada al backend, con la sesión puesta y renovada si caducó.
#[tauri::command]
pub async fn core_request(
    slot: State<'_, CoreSlot>,
    method: String,
    path: String,
    body: Option<String>,
    auth: bool,
) -> Result<ReplyView, String> {
    let core = slot.get()?.clone();
    let reply = core.request(&method, &path, body, auth).await.map_err(|e| e.to_string())?;
    Ok(ReplyView { status: reply.status, body: reply.body })
}

#[tauri::command]
pub fn core_sign_in(
    slot: State<'_, CoreSlot>,
    session: Session,
    access_token: String,
    refresh_token: String,
) -> Result<(), String> {
    slot.get()?.sign_in(session, access_token, refresh_token).map_err(|e| e.to_string())
}

/// La sesión que una versión anterior guardaba en `localStorage`. Sólo entra
/// si el core no tiene ninguna; devuelve si entró.
#[tauri::command]
pub fn core_adopt_session(
    slot: State<'_, CoreSlot>,
    session: Session,
    access_token: String,
    refresh_token: String,
) -> Result<bool, String> {
    slot.get()?
        .adopt_legacy_session(session, access_token, refresh_token)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn core_update_session(slot: State<'_, CoreSlot>, session: Session) -> Result<(), String> {
    slot.get()?.update_session(session).map_err(|e| e.to_string())
}

/// Fuerza un token de acceso nuevo; `None` si no se pudo.
#[tauri::command]
pub async fn core_refresh(slot: State<'_, CoreSlot>) -> Result<Option<String>, String> {
    let core = slot.get()?.clone();
    Ok(core.refresh_access_token().await)
}

#[tauri::command]
pub async fn core_logout(slot: State<'_, CoreSlot>) -> Result<(), String> {
    let core = slot.get()?.clone();
    core.logout().await;
    Ok(())
}

// The stream of this app is not the core's. Everything it hears goes in by the
// same place as in the browser: what each event changes is decided there.

#[tauri::command]
pub async fn core_heard(slot: State<'_, CoreSlot>, event: String, data: String) -> Result<(), String> {
    slot.get()?.stream().deliver(cac_core::ServerEvent { event, data });
    Ok(())
}

/// It is back after a cut: what was missed is asked for.
#[tauri::command]
pub async fn core_caught_up(slot: State<'_, CoreSlot>) -> Result<(), String> {
    slot.get()?.stream().catch_up();
    Ok(())
}

// ── «Mi trabajo» ────────────────────────────────────────────────────────────
//
// Uno por intención de la pantalla. El estado no se devuelve: llega por
// `core://mywork`, igual a quien lo pidió que a cualquier otra ventana.

#[tauri::command]
pub fn mywork_state(slot: State<'_, CoreSlot>) -> Result<MyWorkState, String> {
    Ok(slot.get()?.my_work().state())
}

#[tauri::command]
pub fn mywork_set_lens(slot: State<'_, CoreSlot>, lens: WorkLens) -> Result<(), String> {
    slot.get()?.my_work().set_lens(lens);
    Ok(())
}

#[tauri::command]
pub fn mywork_set_include_closed(slot: State<'_, CoreSlot>, on: bool) -> Result<(), String> {
    slot.get()?.my_work().set_include_closed(on);
    Ok(())
}

#[tauri::command]
pub fn mywork_set_scope(slot: State<'_, CoreSlot>, scope: Option<WorkScope>) -> Result<(), String> {
    slot.get()?.my_work().set_scope(scope);
    Ok(())
}

#[tauri::command]
pub async fn mywork_load(slot: State<'_, CoreSlot>, org_id: Option<String>) -> Result<(), String> {
    let core = slot.get()?.clone();
    core.my_work().load(org_id).await;
    Ok(())
}

#[tauri::command]
pub async fn mywork_ensure_loaded(slot: State<'_, CoreSlot>, org_id: Option<String>) -> Result<(), String> {
    let core = slot.get()?.clone();
    core.my_work().ensure_loaded(org_id).await;
    Ok(())
}

#[tauri::command]
pub async fn mywork_set_watching(slot: State<'_, CoreSlot>, task_id: String, on: bool) -> Result<(), String> {
    let core = slot.get()?.clone();
    core.my_work().set_watching(&task_id, on).await.map_err(|e| e.to_string())
}
