//! Cómo se entera la pantalla de que algo cambió.
//!
//! El core no sabe qué pinta: avisa por este trait, y cada plataforma lo
//! convierte en lo suyo (un evento de Tauri, un `StateFlow`, un `@Published`).

use crate::activity::ActivityState;
use crate::call_lists::CallListsState;
use crate::chat::ThreadState;
use crate::comms::CommsState;
use crate::counters::CountersState;
use crate::docs::DocsState;
use crate::inbox::InboxState;
use crate::mywork::MyWorkState;
use crate::notes::NotesState;
use crate::notice::Announcement;
use crate::open_list::OpenListState;
use crate::org_skills::OrgSkillsState;
use crate::overview::OverviewState;
use crate::orgs::OrgsState;
#[cfg(feature = "servers")]
use crate::platform::PlatformState;
use crate::requests::RequestsState;
use crate::tree::TreeState;
use crate::session::Session;
use crate::stream::{ConnectionState, ServerEvent};
use crate::task::TaskState;
use crate::voice::VoiceState;
use crate::users::UsersState;
use crate::org_admin::InvitationsState;
use crate::wall::WallState;

pub trait Listener: Send + Sync {
    /// La sesión cambió: alguien entró, salió, o el servidor la dio por
    /// terminada. `None` es «no hay nadie dentro».
    fn session_changed(&self, session: Option<Session>);

    /// «Mi trabajo» cambió: llegó la lista, se movió la lente, se quitó una
    /// fila. Va el estado entero, no la diferencia: la pantalla lo pinta tal
    /// cual y no tiene nada que reconstruir.
    fn my_work_changed(&self, _state: MyWorkState) {}

    /// Llegaron las organizaciones, o se cambió de una a otra.
    fn orgs_changed(&self, _state: OrgsState) {}

    /// Organization skills catalog or inspected skill detail changed.
    fn org_skills_changed(&self, _state: OrgSkillsState) {}

    /// The people of the platform changed: only for a superadmin.
    fn users_changed(&self, _state: UsersState) {}

    /// The invitations waiting for whoever is in changed.
    fn invitations_changed(&self, _state: InvitationsState) {}

    /// Llegó el árbol de espacios, o se vació al cambiar de organización.
    fn tree_changed(&self, _state: TreeState) {}

    /// The board of the open list changed: another one was picked, it arrived,
    /// or a card moved.
    fn open_list_changed(&self, _state: OpenListState) {}

    /// The activity changed: a page arrived, or a run or a deployment moved.
    /// `None` is that nobody has it open.
    fn activity_changed(&self, _state: Option<ActivityState>) {}

    /// La documentación abierta cambió: se abrió, llegó, se cambió de
    /// pestaña o se cerró.
    fn docs_changed(&self, _state: DocsState) {}

    /// Notas cambió: llegó el árbol o una nota, se escribe en una, se
    /// abrió o se cerró la pantalla.
    fn notes_changed(&self, _state: NotesState) {}

    /// One piece of the documents and notes that save by themselves changed.
    fn library_changed(&self, _state: crate::LibraryChange) {}

    /// La tarea abierta cambió: se abrió, llegó, se editó o se cerró.
    fn task_changed(&self, _state: TaskState) {}

    /// Un contador de la campana o del riel se movió, o se cambió de
    /// organización y hay que dejar de pintar los de la anterior.
    fn counters_changed(&self, _state: CountersState) {}

    /// La lista de comunicación cambió: llegó un canal o un directo, se
    /// movió una fila, se eligió una conversación, o se cambió de
    /// organización y hay que dejar de pintar la de la anterior.
    fn comms_changed(&self, _state: CommsState) {}

    /// La conversación que se tiene delante cambió: se eligió otra, llegó
    /// su página, llegó un mensaje, o el otro leyó.
    fn thread_changed(&self, _state: ThreadState) {}

    /// La bandeja de la campana cambió: llegó, se leyó algo, o se cambió de
    /// organización.
    fn inbox_changed(&self, _state: InboxState) {}

    /// «Por atender» cambió: llegaron los pedidos, se contestó uno, se movió
    /// el número o las marcas «espera a…», o se entró o se salió de ella.
    fn requests_changed(&self, _state: RequestsState) {}

    /// El muro de feedback cambió: llegó, se abrió una publicación, se
    /// reaccionó, se comentó o se publicó algo.
    fn wall_changed(&self, _state: WallState) {}

    /// El resumen cambió: se puso delante o se quitó, o llegó lo suyo.
    fn overview_changed(&self, _state: OverviewState) {}

    /// Un agente pidió que la persona mire ese pedido ya (`request:open`):
    /// «Por atender» ya está delante con él resaltado; la plataforma pone su
    /// ventana al frente.
    fn show_request(&self, _code: String) {}

    /// La voz cambió: la sala en la que estás, quién habla, el timbre, o
    /// quién anda por los canales.
    fn voice_changed(&self, _state: VoiceState) {}

    /// The lists around the calls changed: what was recorded in a channel, its
    /// calls with guests, or the meetings of the organization.
    fn call_lists_changed(&self, _state: CallListsState) {}

    /// Plataforma cambió: llegaron los servidores, se entró en uno, o se
    /// cambió de organización.
    #[cfg(feature = "servers")]
    fn platform_changed(&self, _state: PlatformState) {}

    /// La conexión con el servidor cambió: para el aviso de «sin conexión».
    fn connection_changed(&self, _state: ConnectionState) {}

    /// Llegó un evento del servidor. Los de tarea ya pusieron al día «Mi
    /// trabajo» y la tarea abierta; llegan aquí igualmente, con todos los
    /// demás, para lo que es de cada plataforma (un aviso, un sonido).
    fn server_event(&self, _event: ServerEvent) {}

    /// Hay que avisar de un mensaje: el aviso del sistema y su sonido, que
    /// son de cada plataforma. Ya se decidió todo (`notice.rs`): si es nuevo,
    /// si se sigue, si no se tiene delante; aquí sólo se enseña.
    fn announce(&self, _announcement: Announcement) {}

    /// Un aviso del sistema que no es de una conversación (un reporte, una
    /// reunión, un agente, la telemetría).
    fn alert(&self, _alert: crate::alerts::SystemAlert) {}

    /// Una línea que se dice dentro de la app: entraste o saliste de una
    /// organización, o te cambiaron el papel.
    fn toast(&self, _line: crate::alerts::AlertText) {}
}

/// Para quien no necesita enterarse (el MCP, una prueba).
pub struct NoListener;

impl Listener for NoListener {
    fn session_changed(&self, _session: Option<Session>) {}
}
