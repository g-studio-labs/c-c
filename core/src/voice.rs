//! La voz: la sala en la que estás, quién está contigo y quién anda por los
//! canales.
//!
//! Vino de `app/src/store/voice.store.ts` y `voice-occupancy.ts`. Aquí no hay
//! audio: el motor (LiveKit, el micrófono, los altavoces) lo pone cada
//! plataforma por el rasgo `VoiceEngine`, y lo que pasa dentro de la sala
//! vuelve por `Voice::engine_event`. Lo que se decide —a qué sala se entra,
//! qué hace ensordecer, cuándo se pregunta quién hay— vive aquí, para que el
//! escritorio y el móvil no lo decidan cada uno a su manera.
//!
//! - **Una sala a la vez.** Entrar en otra sale de la anterior: dos
//!   micrófonos abiertos es un fallo que sólo se nota cuando alguien te oye
//!   desde donde no estabas.
//! - **Cada entrada lleva su turno.** Si mientras conecta se sale, o se entra
//!   a otra, la conexión que llega tarde se cuelga en vez de dejar un
//!   micrófono abierto donde nadie lo ve.
//! - **Estar dentro y estar mirando son dos cosas**: minimizar no cuelga.
//! - **La ocupación se pregunta**, cada quince segundos y sólo mientras
//!   alguien la mira, en vez de llevar la cuenta con eventos: un recuento
//!   propio se desincroniza con el primer evento perdido y entonces miente sin
//!   que nada falle.
//!
//! - **El vídeo se cuenta, no se pinta.** Aquí sólo se sabe quién tiene la
//!   cámara encendida, quién comparte pantalla y qué va al escenario; los
//!   fotogramas van del motor a la vista sin pasar por el core (si pasaran,
//!   cada uno repintaría la app entera). Ver `voice_layout`.
//!
//! El timbre está en `voice_ring.rs`; los tonos, en `ring_tone.rs`.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::texts::{has_text, text, Locale};
use crate::Core;

/// Bajo qué clave se guarda si se quiere la supresión de ruido.
const NOISE_KEY: &str = "voice-noise-suppression";
/// Y el micrófono y el altavoz elegidos a mano.
const DEVICES_KEY: &str = "voice-devices";

/// El micrófono, el altavoz y la cámara elegidos a mano en esta máquina.
/// `None` es «el del sistema» (o, en la cámara, la primera que haya).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct DeviceChoices {
    /// El micrófono y el altavoz, por el id que les da el motor.
    pub input: Option<String>,
    pub output: Option<String>,
    /// La cámara, **por su nombre**: su índice se mueve al enchufar otra.
    pub camera: Option<String>,
}

/// Lo que devuelve el motor cuando tarda.
pub type VoiceFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// El motor de voz de cada plataforma. El core lo define y no lo implementa:
/// en el escritorio es `cac-voice` (LiveKit), en las pruebas uno de mentira.
///
/// Los fallos van como **etiquetas** (`voice-no-mic`), no como frases: la
/// frase la pone quien la lee, en su idioma (`voice_error_phrase`).
pub trait VoiceEngine: Send + Sync {
    /// Conecta con la sala, **con el micrófono cerrado y oyendo**: quien
    /// entra puede haberse silenciado mientras conectaba, y sólo el core lo
    /// sabe. Lo abre él, con `set_mic`, cuando esto termina. Lo que pase
    /// dentro llega por `Voice::engine_event`. Devuelve la identidad propia.
    fn join(&self, url: String, token: String, noise_suppression: bool) -> VoiceFuture<Result<String, String>>;
    /// Sale de la sala, si hay alguna. No falla: salir de nada es nada.
    fn leave(&self) -> VoiceFuture<()>;
    /// Abre o cierra el micrófono.
    fn set_mic(&self, on: bool);
    /// Ensordece: no se reproduce nada de lo que llega.
    fn set_deaf(&self, on: bool);
    fn set_noise_suppression(&self, on: bool);
    /// Si alguien mira la sala. Sin nadie mirando (minimizada) el motor deja
    /// de recibir y de convertir vídeo. Un motor sin vídeo no hace nada.
    fn watch_video(&self, _on: bool) {}

    // Publicar vídeo. Lo que pasa después **no se devuelve**: llega como
    // `VoiceEvent::Video` con tu identidad (empezó, paró, o paró sola) o como
    // `VoiceEvent::VideoFailed` (no pudo). Un motor sin vídeo (el móvil, de
    // momento) no hace nada, y nadie le enseña los botones.

    /// Enciende o apaga tu cámara, la elegida (`DeviceChoices::camera`).
    fn set_camera(&self, _on: bool) {}
    /// Las pantallas y ventanas que se pueden compartir ahora. Vacía cuando
    /// elige el sistema (el portal de Wayland).
    fn screen_sources(&self) -> ScreenSources {
        ScreenSources::default()
    }
    /// Comparte esa fuente, o la que elija el sistema con `None`.
    fn share_screen(&self, _source: Option<ScreenSource>) {}
    fn stop_share(&self) {}
    /// Lo que sabe el motor del audio ahora mismo, para «Reportar audio».
    /// Un motor sin diagnóstico no lo da y el reporte lo dice.
    fn audio_snapshot(&self) -> Option<crate::voice_report::AudioSnapshot> {
        None
    }
}

/// Una pantalla o una ventana que se puede compartir. `id` es del motor y
/// sólo vale mientras dura la llamada; `title` puede venir vacío.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct ScreenSource {
    pub id: String,
    pub title: String,
}

/// Lo que se puede compartir, en dos grupos: así se enseña en el selector.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct ScreenSources {
    pub screens: Vec<ScreenSource>,
    pub windows: Vec<ScreenSource>,
}

impl ScreenSources {
    /// Lo que se comparte sin preguntar: `Some(None)` si no hay lista (elige
    /// el sistema), `Some(Some(única))` si sólo hay una, y `None` si hay donde
    /// elegir y hay que abrir el selector.
    fn without_asking(&self) -> Option<Option<ScreenSource>> {
        let mut all = self.screens.iter().chain(&self.windows);
        match (all.next(), all.next()) {
            (None, _) => Some(None),
            (Some(only), None) => Some(Some(only.clone())),
            _ => None,
        }
    }
}

/// Cómo va algo que publicas tú (tu cámara, tu pantalla).
///
/// **Encender no es optimista** (como en Tauri): abrir una cámara o pedir una
/// pantalla tarda y falla de verdad (ocupada, sin permiso, el diálogo sin
/// contestar), y un botón encendido que no publica nada es mentir. Así que
/// pulsar pasa a `Starting`, y sólo el motor lo pasa a `On`. Apagar sí es
/// inmediato: el motor no puede fallar en soltar algo que ya tiene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum Publishing {
    #[default]
    Off,
    Starting,
    On,
}

impl Publishing {
    pub fn is_off(self) -> bool {
        self == Publishing::Off
    }
}

/// De qué es un vídeo: la cámara de alguien o la pantalla que comparte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum VideoSource {
    Camera,
    Screen,
}

/// Lo que alguien llevó al escenario pulsando su recuadro.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct VoiceFocus {
    pub identity: String,
    pub source: VideoSource,
}

/// Lo que cuenta el motor de lo que pasa en la sala. Los mismos que el motor
/// de Tauri (`VoiceEvent` en `app/src-tauri/src/voice.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum VoiceEvent {
    /// Ya dentro, con esta identidad.
    Connected { identity: String },
    /// Alguien está en la sala. Al conectar llega uno por cada uno que ya
    /// estaba.
    Joined { identity: String, name: String },
    Left { identity: String },
    /// Quién habla ahora, **de los demás**: la lista entera, no un cambio.
    Speaking { identities: Vec<String> },
    /// Si hablas tú, medido de tu micrófono y no por el servidor.
    SelfSpeaking { speaking: bool },
    Muted { identity: String, muted: bool },
    Latency { ms: u32 },
    /// Alguien graba la sala (lo dice el metadata de la sala), o dejó de
    /// hacerlo.
    Recording { active: bool, id: String, by: String, since: String },
    /// Se cortó, con el motivo de LiveKit (`ParticipantRemoved`…).
    Disconnected { reason: String },
    /// La cámara o la pantalla de alguien se encendió o se apagó. Una pista
    /// silenciada llega como apagada. Con tu identidad, es el motor
    /// confirmando lo que publicas (o que dejó de publicarlo solo).
    Video { identity: String, source: VideoSource, enabled: bool },
    /// No se pudo publicar tu cámara o tu pantalla. `code` es la etiqueta
    /// (`voice-camera-busy`, `voice-screen-denied`…).
    VideoFailed { source: VideoSource, code: String },
    /// Dentro, pero sin micrófono: no hay ninguno, el sistema lo niega o no
    /// abre. Se entra sólo a escuchar en vez de quedarse fuera; `code` es la
    /// etiqueta del motivo (`voice-no-mic`, `voice-mic-open`…).
    MicUnavailable { code: String },
}

/// En qué punto está la llamada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum VoicePhase {
    #[default]
    Out,
    /// Pidiendo el pase y conectando.
    Joining,
    In,
}

/// Alguien en una sala.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(default)]
pub struct VoicePeer {
    pub identity: String,
    pub name: String,
}

/// Quién graba la llamada, para el chip REC.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct VoiceRecording {
    pub id: String,
    pub by: String,
    pub since: String,
}

/// Algo salió mal. `code` es la etiqueta (`voice-no-mic`); `message`, lo que
/// llegó, para cuando la etiqueta no está en el catálogo.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct VoiceError {
    pub code: String,
    pub message: String,
    /// De qué canal es: el botón de entrar de cada canal enseña lo suyo y
    /// calla lo ajeno.
    pub space_id: Option<String>,
}

/// La reunión a la que se mudó una llamada.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct MovedCall {
    pub invite_id: String,
    pub title: String,
}

/// Empieza una reunión de la agenda (`meeting:reminder`, `domain.MeetingRing`):
/// la tarjeta de «Empieza ahora», que se va sola al caducar.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct MeetingStart {
    pub meeting_id: String,
    pub title: String,
    /// Puede sonar estando en otra organización.
    pub org_id: String,
    /// Sin sala no hay a dónde llevar a nadie: la tarjeta sólo se descarta.
    pub space_id: String,
    pub space_name: String,
    pub wall_time: String,
    pub timezone: String,
    pub fires_at: String,
    pub expires_at: String,
}

/// Una llamada tuya que todavía no ha contestado nadie.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct OutgoingRing {
    pub user_id: String,
    pub name: String,
    /// Cuándo empezó a sonar (RFC 3339), para el contador.
    pub started_at: String,
    /// Se rindió: veinte segundos sin respuesta, o el otro dijo que no.
    pub unanswered: bool,
}

/// Quién llama (`domain.VoiceCaller`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(default)]
pub struct VoiceCaller {
    pub id: String,
    pub name: String,
}

/// Te llaman (`domain.VoiceRing`, el evento `voice.ring`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct IncomingRing {
    pub ring_id: String,
    pub space_id: String,
    /// La organización del canal: te puede llamar alguien de otra.
    pub org_id: String,
    pub space_name: String,
    pub from: VoiceCaller,
    /// RFC 3339. Pasada esa hora la tarjeta se va sola.
    pub expires_at: String,
    /// Te llaman a una reunión, no a la sala del canal: aceptar lleva a ella.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invite_id: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
}

/// La voz, entera: la sala en la que estás, el timbre y quién anda por los
/// canales.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct VoiceState {
    pub phase: VoicePhase,
    /// El canal cuya sala está abierta. **En una reunión es `None`**, aunque
    /// la reunión cuelgue de un canal: el botón de entrar de ese canal tiene
    /// que ver que no estás en él.
    pub space_id: Option<String>,
    /// La reunión en la que estás.
    pub meet_id: Option<String>,
    /// El canal del que cuelga la reunión.
    pub meet_space_id: Option<String>,
    /// La llamada guardada de la sala, de la que cuelga su chat.
    pub session_id: Option<String>,
    /// El título de la reunión.
    pub title: Option<String>,
    /// In with a link and no account (`call_guest`). It outlives a cut, so
    /// that the screen of after knows there is a call to go back to.
    pub visitor: bool,
    /// A guest reads and writes the chat of the call with their own pass,
    /// without a `session_id`.
    pub guest_chat: bool,
    /// De qué organización y canal es la sala: la llamada sigue al cambiar
    /// de organización, y entonces el árbol ya no sabe cómo se llama.
    pub org_id: Option<String>,
    pub space_name: Option<String>,
    /// La sala ocupa la pantalla. Minimizar sólo quita esto.
    pub stage_open: bool,
    /// Quién está dentro, tú incluido.
    pub people: Vec<VoicePeer>,
    /// Quién habla, de los demás.
    pub speaking: Vec<String>,
    pub self_speaking: bool,
    /// Quién tiene el micrófono cerrado. Un mapa: «no sé» y «abierto» no son
    /// lo mismo.
    pub muted: HashMap<String, bool>,
    pub latency_ms: Option<u32>,
    /// Tu identidad en la sala.
    pub me: Option<String>,
    pub mic: bool,
    /// La persona cerró su micrófono (silenciándose o ensordeciéndose). Manda
    /// también antes de estar dentro y al pasar de una sala a otra: sólo lo
    /// borra abrirlo o colgar.
    pub self_muted: bool,
    /// Dentro sólo a escuchar, y por qué (la etiqueta del fallo del
    /// micrófono). Mientras dura, el micrófono no se abre.
    pub listen_only: Option<String>,
    pub deaf: bool,
    pub recording: Option<VoiceRecording>,
    /// El servidor tiene la grabación montada para esta sala: sin ello no hay
    /// botón (`call_recording`).
    pub recording_enabled: bool,
    /// Empezar o parar está en camino.
    pub recording_busy: bool,
    /// Por qué no se pudo empezar o parar (el código del servidor).
    pub recording_error: Option<String>,
    /// Pulsaste empezar y otra persona ya lo había hecho.
    pub recording_note: Option<crate::call_recording::RecordingNote>,
    /// La grabación cuya franja de aviso ya se leyó.
    pub recording_seen: Option<String>,
    /// Sube con cada `call:status`: quien lista grabaciones las vuelve a pedir.
    pub recordings_rev: u64,
    pub error: Option<VoiceError>,
    /// A quién estás llamando.
    pub outgoing: Option<OutgoingRing>,
    /// Quién te llama.
    pub incoming: Option<IncomingRing>,
    /// La llamada se mudó a una reunión y te fuiste con ella. Quien pinta lo
    /// dice una vez y lo limpia (`clear_moved`).
    pub moved: Option<MovedCall>,
    /// La reunión que empieza ahora, si suena alguna.
    pub meeting_start: Option<MeetingStart>,
    /// Quién está en la voz de cada canal de la organización que se mira,
    /// sin haber entrado.
    pub occupancy: HashMap<String, Vec<VoicePeer>>,
    /// Si se quiere la supresión de ruido. Se recuerda en esta máquina.
    pub noise_suppression: bool,
    /// Tu cámara y tu pantalla, como las ve tu botón. Que se vean en la sala
    /// lo dicen `cameras` y `screens`, igual que las de los demás.
    pub camera: Publishing,
    /// Tu cámara estaba encendida y se apagó al dejar de verse la app
    /// (`Voice::pause_camera`). No vuelve sola.
    pub camera_paused: bool,
    pub sharing: Publishing,
    /// Hay varias pantallas o ventanas y se está eligiendo cuál compartir.
    pub picking: Option<ScreenSources>,
    /// Quién tiene la cámara encendida, tú incluido cuando el motor lo
    /// confirma.
    pub cameras: Vec<String>,
    /// Quién comparte pantalla, por orden de llegada. La primera es la del
    /// escenario: una segunda no le quita el sitio, y si la primera para,
    /// pasa la siguiente.
    pub screens: Vec<String>,
    /// Lo que se llevó al escenario a mano. Manda sobre la pantalla
    /// compartida; si su dueño lo apaga o se va, se suelta solo.
    pub focus: Option<VoiceFocus>,
    /// Las caras del escenario como tira al lado, en vez de la píldora de
    /// iniciales. Se olvida al acabar el escenario.
    pub faces_out: bool,
    /// Quién espera para entrar a cada reunión de la organización
    /// (`call_lobby`). Sobrevive a colgar: a quien creó una reunión se le
    /// avisa aunque no esté dentro.
    pub lobbies: Vec<crate::call_lobby::MeetingLobby>,
    /// Las últimas llegadas a reuniones que te tocan, para el aviso del
    /// sistema: una por persona, con tope (`call_lobby`).
    pub knocks: Vec<crate::call_lobby::GuestKnock>,
    /// El chat de la llamada de la sala abierta (`call_chat`).
    pub chat: crate::call_chat::CallChat,
}

impl Default for VoiceState {
    fn default() -> Self {
        VoiceState {
            phase: VoicePhase::Out,
            space_id: None,
            meet_id: None,
            meet_space_id: None,
            session_id: None,
            title: None,
            visitor: false,
            guest_chat: false,
            org_id: None,
            space_name: None,
            stage_open: false,
            people: Vec::new(),
            speaking: Vec::new(),
            self_speaking: false,
            muted: HashMap::new(),
            latency_ms: None,
            me: None,
            mic: true,
            self_muted: false,
            listen_only: None,
            deaf: false,
            recording: None,
            recording_enabled: false,
            recording_busy: false,
            recording_error: None,
            recording_note: None,
            recording_seen: None,
            recordings_rev: 0,
            error: None,
            outgoing: None,
            incoming: None,
            moved: None,
            meeting_start: None,
            occupancy: HashMap::new(),
            noise_suppression: true,
            camera: Publishing::Off,
            camera_paused: false,
            sharing: Publishing::Off,
            picking: None,
            cameras: Vec::new(),
            screens: Vec::new(),
            focus: None,
            faces_out: false,
            lobbies: Vec::new(),
            knocks: Vec::new(),
            chat: crate::call_chat::CallChat::default(),
        }
    }
}

impl VoiceState {
    /// Sin sala: todo lo de la llamada vuelve a cero, y se queda lo que no es
    /// de ella (quién te llama, la mudanza, quién anda por los canales, la
    /// preferencia de ruido). La grabación también se va: el punto rojo de
    /// la última llamada encendido en la siguiente es la clase de mentira que
    /// nadie se para a comprobar. Quien se silenció sigue silenciado: si se
    /// cae o no conecta y vuelve a entrar, no entra hablando.
    pub(crate) fn outside(&self) -> VoiceState {
        VoiceState {
            incoming: self.incoming.clone(),
            moved: self.moved.clone(),
            meeting_start: self.meeting_start.clone(),
            occupancy: self.occupancy.clone(),
            noise_suppression: self.noise_suppression,
            lobbies: self.lobbies.clone(),
            knocks: self.knocks.clone(),
            recordings_rev: self.recordings_rev,
            mic: !self.self_muted,
            self_muted: self.self_muted,
            ..VoiceState::default()
        }
    }

    /// Entrando a una sala: como fuera, y sordo quien ya lo estuviera.
    pub(crate) fn entering(&self) -> VoiceState {
        VoiceState { phase: VoicePhase::Joining, stage_open: true, deaf: self.deaf, ..self.outside() }
    }

    /// Si estás en la sala de este canal (o entrando).
    pub fn in_channel(&self, space_id: &str) -> bool {
        self.phase != VoicePhase::Out && self.space_id.as_deref() == Some(space_id)
    }
}

/// El pase de un canal (`domain.VoiceTokenResponse`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VoiceToken {
    pub url: String,
    pub token: String,
    pub room: String,
    pub org_id: String,
    pub space_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moved_to: Option<MovedCall>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub session_id: String,
}

/// El pase de una reunión (`domain.MeetTokenResponse`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MeetToken {
    pub url: String,
    pub token: String,
    pub room: String,
    pub org_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space_id: Option<String>,
    pub invite_id: String,
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub session_id: String,
}

/// La frase de un fallo de la voz, en el idioma de quien lo lee. Una
/// etiqueta que esta versión no conozca se queda con lo que llegó.
pub fn voice_error_phrase(error: &VoiceError, locale: Locale) -> String {
    let key = format!("errors:{}", error.code);
    if !error.code.is_empty() && has_text(&key) {
        text(locale, &key)
    } else if !error.message.is_empty() {
        error.message.clone()
    } else {
        text(locale, "errors:voice-failed")
    }
}

/// Los motivos de corte que se le dicen a alguien. Los que no son un fallo
/// —salir tú, o no saber por qué— no se dicen (`None`); uno que no se conoce
/// se dice tal cual, porque callarlo escondería un fallo nuevo.
pub fn disconnect_reason(reason: &str) -> Option<String> {
    match reason {
        "Unknown" | "UnknownReason" | "ClientInitiated" | "" => None,
        "ParticipantRemoved" => Some("voice-removed".into()),
        "RoomDeleted" => Some("voice-room-closed".into()),
        "DuplicateIdentity" => Some("voice-joined-elsewhere".into()),
        other => Some(other.into()),
    }
}

/// Las iniciales de una persona, como `iniciales` de `app/src/lib/desde.ts`:
/// la primera letra de las dos primeras palabras, o las dos primeras letras
/// de un nombre de una sola palabra («Luis Mora» → «LM», «ana» → «AN»).
pub fn person_initials(name: &str) -> String {
    let clean = name.trim().trim_start_matches('@').trim();
    if clean.is_empty() {
        return "?".into();
    }
    let parts: Vec<&str> = clean.split(|c: char| c.is_whitespace() || matches!(c, '.' | '_' | '-')).filter(|part| !part.is_empty()).collect();
    let picked: String = if parts.len() >= 2 {
        parts[0].chars().take(1).chain(parts[1].chars().take(1)).collect()
    } else {
        clean.chars().take(2).collect()
    };
    picked.to_uppercase()
}

/// Unos nombres en una frase: «Ana», «Ana y Luis», «Ana, Luis y Eva» (en
/// inglés con la coma de serie). Son las personas que están, todas a la vez.
pub fn join_names(names: &[String], locale: Locale) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => {
            let and = match locale {
                Locale::Es => " y ",
                _ if rest.len() > 1 => ", and ",
                _ => " and ",
            };
            format!("{}{and}{last}", rest.join(", "))
        }
    }
}

/// Un recuadro de la sala.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct VoiceTile {
    pub identity: String,
    pub name: String,
    pub initials: String,
    /// El borde verde: el único indicador de que alguien habla.
    pub speaking: bool,
    pub muted: bool,
    pub me: bool,
    /// Con la cámara encendida: el vídeo tapa el avatar.
    pub camera: bool,
    /// Viene de fuera con un enlace: lleva su marca «Invitado».
    pub guest: bool,
}

/// Qué ocupa el escenario.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct StageItem {
    pub identity: String,
    pub name: String,
    pub source: VideoSource,
    pub me: bool,
}

/// Cómo se reparte la sala. La vista pinta lo que dice.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum VoiceLayout {
    /// Todos iguales, en rejilla.
    Grid { tiles: Vec<VoiceTile> },
    /// Uno en grande y los demás (todos, también el del escenario) como
    /// píldora de caras o, con `faces_out`, como tira al lado.
    Stage { on_stage: StageItem, strip: Vec<VoiceTile>, faces_out: bool },
}

/// Qué va al escenario: lo llevado a mano, si no la primera pantalla
/// compartida, si no nada.
fn on_stage(state: &VoiceState) -> Option<VoiceFocus> {
    state.focus.clone().or_else(|| state.screens.first().map(|identity| VoiceFocus { identity: identity.clone(), source: VideoSource::Screen }))
}

/// Si ese vídeo está encendido ahora.
fn video_on(state: &VoiceState, identity: &str, source: VideoSource) -> bool {
    let list = match source {
        VideoSource::Camera => &state.cameras,
        VideoSource::Screen => &state.screens,
    };
    list.iter().any(|id| id == identity)
}

/// Lo que se deduce del vídeo: el foco de algo que ya no está se suelta, y
/// sin escenario no hay tira.
fn settle_video(state: &mut VoiceState) {
    if let Some(focus) = &state.focus {
        if !video_on(state, &focus.identity, focus.source) {
            state.focus = None;
        }
    }
    if on_stage(state).is_none() {
        state.faces_out = false;
    }
}

/// Un vídeo que se enciende o se apaga.
fn apply_video(state: &mut VoiceState, identity: String, source: VideoSource, enabled: bool) {
    let list = match source {
        VideoSource::Camera => &mut state.cameras,
        VideoSource::Screen => &mut state.screens,
    };
    let there = list.iter().any(|id| *id == identity);
    if enabled && !there {
        list.push(identity);
    } else if !enabled {
        list.retain(|id| *id != identity);
    }
    settle_video(state);
}

/// Dónde guarda tu botón cómo va esa fuente.
fn own_slot(state: &mut VoiceState, source: VideoSource) -> &mut Publishing {
    match source {
        VideoSource::Camera => &mut state.camera,
        VideoSource::Screen => &mut state.sharing,
    }
}

/// Lo que el motor confirma de lo que publicas tú. Un «apagado» que llega
/// mientras arranca es del intento anterior (apagar y encender seguidos): el
/// nuevo todavía no ha contestado, y el botón sigue esperándolo.
fn apply_own_video(state: &mut VoiceState, source: VideoSource, enabled: bool) {
    let slot = own_slot(state, source);
    *slot = match (enabled, *slot) {
        (true, _) => Publishing::On,
        (false, Publishing::Starting) => Publishing::Starting,
        (false, _) => Publishing::Off,
    };
}

/// Quien cerró el selector de pantallas del sistema (el de Apple) sin
/// elegir: el botón vuelve a apagado y no hay nada que decir.
pub const SHARE_CANCELLED: &str = "voice-share-cancelled";

/// No se pudo publicar: el botón vuelve a como estaba antes de pulsarlo, y
/// se dice por qué. Lo que ya se publicaba no se apaga por un fallo: si de
/// verdad paró, el motor lo cuenta con su propio `Video`.
fn apply_own_failure(state: &mut VoiceState, source: VideoSource, code: String) {
    let slot = own_slot(state, source);
    if *slot == Publishing::Starting {
        *slot = Publishing::Off;
    }
    if code != SHARE_CANCELLED {
        state.error = Some(VoiceError { message: code.clone(), code, space_id: state.space_id.clone() });
    }
}

/// Apagas tú: el botón y tu recuadro, ya, sin esperar al motor.
fn stop_own(state: &mut VoiceState, source: VideoSource) {
    *own_slot(state, source) = Publishing::Off;
    if let Some(me) = state.me.clone() {
        apply_video(state, me, source, false);
    }
}

/// La sala, repartida: rejilla, o escenario con su tira.
pub fn voice_layout(state: &VoiceState, locale: Locale) -> VoiceLayout {
    let tiles = voice_tiles(state, locale);
    let Some(focus) = on_stage(state) else { return VoiceLayout::Grid { tiles } };
    let me = state.me.as_deref() == Some(focus.identity.as_str());
    let name = tiles.iter().find(|tile| tile.identity == focus.identity).map(|tile| tile.name.clone()).unwrap_or_else(|| focus.identity.clone());
    VoiceLayout::Stage { on_stage: StageItem { identity: focus.identity, name, source: focus.source, me }, strip: tiles, faces_out: state.faces_out }
}

/// Los recuadros de la sala: tú primero aunque el motor sólo cuente a los
/// demás. Lo tuyo sale de ti —si hablas, de tu micrófono; si estás mudo, de
/// tu botón, que es optimista—; lo de los demás, del servidor.
pub fn voice_tiles(state: &VoiceState, locale: Locale) -> Vec<VoiceTile> {
    let mut tiles = Vec::new();
    if let Some(me) = &state.me {
        let name = text(locale, "calls:you");
        // Tu cámara, como la de cualquiera: cuando el motor dice que se ve.
        let camera = state.cameras.contains(me);
        tiles.push(VoiceTile { identity: me.clone(), initials: person_initials(&name), name, speaking: state.self_speaking, muted: !state.mic, me: true, camera, guest: false });
    }
    for peer in state.people.iter().filter(|peer| Some(&peer.identity) != state.me.as_ref()) {
        let name = if peer.name.is_empty() { peer.identity.clone() } else { peer.name.clone() };
        tiles.push(VoiceTile {
            identity: peer.identity.clone(),
            initials: person_initials(&name),
            name,
            speaking: state.speaking.contains(&peer.identity),
            // Sin pista de micrófono no se le oye: el motor sólo avisa cuando
            // hay una, y quien entra silenciado puede no publicarla.
            muted: state.muted.get(&peer.identity).copied().unwrap_or(true),
            me: false,
            camera: state.cameras.contains(&peer.identity),
            guest: crate::call_meeting::is_guest_identity(&peer.identity),
        });
    }
    tiles
}

/// Cómo se llama la sala: el título de la reunión, o el canal.
pub fn voice_room_name(state: &VoiceState, locale: Locale) -> String {
    if state.meet_id.is_some() {
        return state.title.clone().filter(|title| !title.is_empty()).unwrap_or_else(|| text(locale, "calls:untitled"));
    }
    state.space_name.clone().filter(|name| !name.is_empty()).unwrap_or_else(|| text(locale, "common:servers.voice"))
}

/// La línea de al lado del nombre: «conectando…», «nadie más todavía» o
/// «3 en la llamada», y la latencia sólo cuando se sabe (un «0 ms» mientras
/// conecta se leería como una llamada perfecta justo cuando todavía no lo es).
pub fn voice_status(state: &VoiceState, locale: Locale) -> String {
    let inside = voice_tiles(state, locale).len() as i64;
    let mut line = if state.phase == VoicePhase::Joining {
        text(locale, "calls:connecting")
    } else if inside <= 1 {
        text(locale, "calls:nobodyYet")
    } else {
        crate::texts::text_count(locale, "calls:inVoice", inside)
    };
    if let (VoicePhase::In, Some(ms)) = (state.phase, state.latency_ms) {
        line.push_str(&format!(" · {ms} ms"));
    }
    line
}

fn api_failure(error: &ApiError, space_id: Option<String>) -> VoiceError {
    match error {
        ApiError::Server { code, message, .. } => VoiceError { code: code.clone(), message: message.clone(), space_id },
        ApiError::Network(_) => VoiceError { code: "voice-offline".into(), message: String::new(), space_id },
        other => VoiceError { code: String::new(), message: other.to_string(), space_id },
    }
}

/// La voz de este core.
pub struct Voice {
    pub(crate) core: Core,
}

impl Core {
    pub fn voice(&self) -> Voice {
        Voice { core: self.seated() }
    }

    /// Pone el motor de voz de la plataforma. Sin él, entrar dice que esta
    /// app todavía no tiene llamadas.
    pub fn set_voice_engine(&self, engine: Arc<dyn VoiceEngine>) {
        *self.inner.voice_engine.lock().expect("voice engine lock") = Some(engine);
    }

    /// Si un aviso puede sonar ahora: encendido en esta máquina y fuera de
    /// una llamada. En una llamada un tono de aviso se mete en lo que oyes
    /// (`app/src/lib/notify-sound.ts`).
    pub fn notice_sound_allowed(&self) -> bool {
        self.notify_sound() && self.voice().state().phase == VoicePhase::Out
    }
}

/// Lo que hay detrás de la voz.
#[derive(Default)]
pub(crate) struct VoiceData {
    pub(crate) state: VoiceState,
    /// De qué organización es la ocupación que se tiene.
    pub(crate) occupancy_org: Option<String>,
    /// The organization whoever watches said it was for, where the one of the
    /// screen is not kept here (`Voice::watch_org`).
    pub(crate) watched_org: Option<String>,
    /// How a guest proves who they are, for the chat of the call.
    pub(crate) guest: Option<crate::call_guest::GuestPass>,
    /// Which round of asking for a guest's chat is the current one.
    pub(crate) guest_round: u64,
    /// Cuántos miran la ocupación ahora.
    pub(crate) watchers: usize,
    /// Si se ha leído la preferencia de ruido.
    pub(crate) restored: bool,
}

/// Mientras vive, se pregunta quién anda por los canales. Al soltarlo deja de
/// preguntarse, si nadie más mira.
pub struct OccupancyWatch {
    voice: Voice,
}

impl Drop for OccupancyWatch {
    fn drop(&mut self) {
        self.voice.stop_watching();
    }
}

impl Voice {
    pub(crate) fn data(&self) -> std::sync::MutexGuard<'_, VoiceData> {
        self.core.own().voice.lock().expect("voice lock")
    }

    pub fn state(&self) -> VoiceState {
        let current = self.looked_org();
        let mut data = self.data();
        if !data.restored {
            data.restored = true;
            data.state.noise_suppression = self.core.inner.storage.get(NOISE_KEY).and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or(true);
        }
        let mut state = data.state.clone();
        // La ocupación de otra organización no se pinta.
        if data.occupancy_org != current {
            state.occupancy = HashMap::new();
        }
        state
    }

    fn looked_org(&self) -> Option<String> {
        let watched = self.data().watched_org.clone();
        watched.or_else(|| self.core.orgs().state().current_org_id)
    }

    pub(crate) fn change(&self, edit: impl FnOnce(&mut VoiceState)) {
        let _ = self.state();
        edit(&mut self.data().state);
        self.core.tell(|to| to.voice_changed(self.state()));
    }

    pub(crate) fn engine(&self) -> Option<Arc<dyn VoiceEngine>> {
        self.core.inner.voice_engine.lock().expect("voice engine lock").clone()
    }

    /// Un turno nuevo: la entrada que estuviera en camino deja de ser la
    /// vigente.
    pub(crate) fn next_turn(&self) -> u64 {
        self.core.own().voice_turn.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub(crate) fn is_turn(&self, turn: u64) -> bool {
        self.core.own().voice_turn.load(Ordering::SeqCst) == turn
    }

    /// Entra a la voz de un canal. `org_id` y `space_name` hacen falta cuando
    /// el canal no es de la organización que se mira (aceptar un timbre de
    /// otra); sin ellos se toman la de ahora y el nombre de su canal.
    pub async fn join_channel(&self, space_id: &str, org_id: Option<String>, space_name: Option<String>) {
        let state = self.state();
        // Ya dentro: volver a entrar cortaría la conversación para dejarla
        // igual.
        if state.in_channel(space_id) {
            return;
        }
        if state.phase != VoicePhase::Out {
            self.leave_room(|state| VoiceState { deaf: state.deaf, ..state.outside() }).await;
        }
        if self.engine().is_none() {
            self.say_no_engine(Some(space_id.into()));
            return;
        }
        let turn = self.next_turn();
        let org_id = org_id.or_else(|| self.core.orgs().state().current_org_id);
        let space_name = space_name.or_else(|| self.core.comms().state().channels.into_iter().find(|channel| channel.space_id == space_id).map(|channel| channel.name));
        // La sala se abre ya, mientras conecta: entrar lleva un segundo largo,
        // y sin nada que mirar parece que el botón no hizo nada.
        self.change(|state| {
            *state = VoiceState { space_id: Some(space_id.into()), org_id, space_name, ..state.entering() };
        });
        let entry = self.core.call::<VoiceToken>("POST", &format!("/api/v1/task-spaces/{space_id}/voice/token"), Some(serde_json::json!({}))).await;
        if !self.is_turn(turn) {
            return;
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                self.change(|state| *state = VoiceState { error: Some(api_failure(&error, Some(space_id.into()))), ..state.outside() });
                return;
            }
        };
        // Llegas tarde: la llamada se acaba de mudar a una reunión. Entrar
        // aquí sería quedarte solo en el canal.
        if let Some(moved) = entry.moved_to {
            let invite_id = moved.invite_id.clone();
            self.change(|state| state.moved = Some(moved));
            Box::pin(self.join_meeting(&invite_id)).await;
            return;
        }
        self.change(|state| {
            state.session_id = Some(entry.session_id.clone()).filter(|id| !id.is_empty());
            if state.space_name.is_none() && !entry.space_name.is_empty() {
                state.space_name = Some(entry.space_name.clone());
            }
            if state.org_id.is_none() && !entry.org_id.is_empty() {
                state.org_id = Some(entry.org_id.clone());
            }
        });
        self.connect(entry.url, entry.token, turn, Some(space_id.into())).await;
        self.load_chat().await;
    }

    /// Entra a una reunión con invitados, como miembro.
    pub async fn join_meeting(&self, invite_id: &str) {
        let state = self.state();
        if state.phase != VoicePhase::Out && state.meet_id.as_deref() == Some(invite_id) {
            return;
        }
        if state.phase != VoicePhase::Out {
            self.leave_room(|state| VoiceState { deaf: state.deaf, ..state.outside() }).await;
        }
        if self.engine().is_none() {
            self.say_no_engine(None);
            return;
        }
        let turn = self.next_turn();
        self.change(|state| *state = VoiceState { meet_id: Some(invite_id.into()), ..state.entering() });
        let entry = self.core.call::<MeetToken>("POST", &format!("/api/v1/call-invites/{invite_id}/voice/token"), Some(serde_json::json!({}))).await;
        if !self.is_turn(turn) {
            return;
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                self.change(|state| *state = VoiceState { error: Some(api_failure(&error, None)), ..state.outside() });
                return;
            }
        };
        self.change(|state| {
            state.org_id = Some(entry.org_id.clone()).filter(|id| !id.is_empty());
            state.title = Some(entry.title.clone());
            state.meet_space_id = entry.space_id.clone();
            state.session_id = Some(entry.session_id.clone()).filter(|id| !id.is_empty());
        });
        self.connect(entry.url, entry.token, turn, None).await;
        self.load_lobby().await;
        self.load_chat().await;
    }

    /// Sin motor (la app nativa en macOS y Windows, hoy) se dice en el acto:
    /// abrir la sala y pedir el pase para cerrarla al segundo era el
    /// parpadeo de «Entrar a voz» en Windows (command-and-control-585).
    pub(crate) fn say_no_engine(&self, space_id: Option<String>) {
        self.change(|state| {
            *state = VoiceState { error: Some(VoiceError { code: "voice-not-in-this-app".into(), message: String::new(), space_id }), ..state.outside() }
        });
    }

    /// Conecta con un pase ya pedido. Común a canal y reunión.
    pub(crate) async fn connect(&self, url: String, token: String, turn: u64, space_id: Option<String>) {
        let Some(engine) = self.engine() else {
            self.say_no_engine(space_id);
            return;
        };
        let noise = self.state().noise_suppression;
        let joined = engine.join(url, token, noise).await;
        if !self.is_turn(turn) {
            engine.leave().await;
            return;
        }
        match joined {
            Ok(identity) => {
                // Quien se silenció mientras conectaba entra silenciado. Y
                // sin micrófono (`MicUnavailable` llegó mientras entraba) se
                // queda cerrado: abrirlo aquí diría «se te oye» sin nada.
                self.change(|state| {
                    state.phase = VoicePhase::In;
                    state.mic = !state.self_muted && state.listen_only.is_none();
                    if !state.mic {
                        state.muted.insert(identity.clone(), true);
                    }
                    state.me = Some(identity);
                });
                self.tell_engine_audio();
                engine.watch_video(self.state().stage_open);
                self.occupancy_soon();
                // De esto depende que el botón de grabar exista.
                self.load_recording_policy().await;
            }
            Err(code) => {
                self.change(|state| *state = VoiceState { error: Some(VoiceError { code: code.clone(), message: code, space_id }), ..state.outside() });
                engine.leave().await;
            }
        }
    }

    /// Cuelga. Si estabas llamando a alguien, primero le calla el teléfono:
    /// si no, le seguiría sonando una invitación a una sala vacía.
    pub async fn leave(&self) {
        // Colgar a mano acaba la llamada, y con ella lo que se eligió en ella.
        self.leave_room(|state| VoiceState { mic: true, self_muted: false, ..state.outside() }).await;
    }

    pub(crate) async fn leave_room(&self, after: impl FnOnce(&VoiceState) -> VoiceState) {
        if self.state().outgoing.is_some() {
            self.cancel_ring().await;
        }
        self.next_turn();
        let was_in = self.state().phase != VoicePhase::Out;
        self.change(|state| *state = after(state));
        if let Some(engine) = self.engine() {
            engine.leave().await;
        }
        if was_in {
            self.occupancy_soon();
        }
    }

    /// Vuelve a la sala sin reconectar. Sin sala no hay nada que enseñar.
    pub fn open_stage(&self) {
        if self.state().phase == VoicePhase::Out {
            return;
        }
        self.change(|state| state.stage_open = true);
        if let Some(engine) = self.engine() {
            engine.watch_video(true);
        }
    }

    /// Minimiza. No cuelga: el audio sigue, pero el vídeo no se recibe (no
    /// se ve).
    pub fn close_stage(&self) {
        let inside = self.state().phase != VoicePhase::Out;
        self.change(|state| state.stage_open = false);
        if let (true, Some(engine)) = (inside, self.engine()) {
            engine.watch_video(false);
        }
    }

    /// Pulsar un recuadro: lo lleva al escenario, y pulsarlo otra vez lo
    /// devuelve. Un vídeo apagado no se queda: `settle_video` suelta el
    /// foco, porque el escenario enseñaría una cara en grande.
    pub fn toggle_focus(&self, identity: &str, source: VideoSource) {
        self.change(|state| {
            let same = state.focus.as_ref().is_some_and(|focus| focus.identity == identity && focus.source == source);
            state.focus = (!same).then(|| VoiceFocus { identity: identity.into(), source });
            settle_video(state);
        });
    }

    /// Las caras del escenario pasan de píldora a tira.
    pub fn show_faces(&self) {
        self.change(|state| {
            state.faces_out = true;
            settle_video(state);
        });
    }

    /// Abre o cierra el micrófono. Optimista: silenciarse tiene que sentirse
    /// instantáneo, y el motor no puede fallar en apagar algo que ya tiene
    /// abierto. Tu recuadro sale del mismo mapa que el de los demás.
    pub fn toggle_mic(&self) {
        // Sólo a escuchar no hay micrófono que abrir: el aviso ya dice por qué.
        if self.state().listen_only.is_some() {
            return;
        }
        let next = !self.state().mic;
        self.change(|state| {
            state.mic = next;
            state.self_muted = !next;
            if let Some(me) = state.me.clone() {
                state.muted.insert(me, !next);
            }
            state.error = None;
        });
        self.tell_engine_audio();
    }

    /// Le dice al motor cómo tienen que estar el micrófono y lo que se oye.
    /// Lee el estado **con el turno cogido**: si dos avisos se cruzan (entrar
    /// y silenciarse a la vez), el último que llega al motor lleva lo último
    /// que se eligió, nunca lo anterior. Hasta estar dentro no se le dice
    /// nada: entra cerrado, y al terminar de conectar se pasa por aquí.
    fn tell_engine_audio(&self) {
        let own = self.core.own();
        let _turn = own.voice_audio.lock().expect("voice audio lock");
        let state = self.state();
        let Some(engine) = self.engine().filter(|_| state.phase == VoicePhase::In) else { return };
        engine.set_deaf(state.deaf);
        engine.set_mic(state.mic);
    }

    /// Enciende o apaga tu cámara. Encender espera al motor (`Publishing`);
    /// pulsar mientras arranca lo cancela. Fuera de una sala no hay nada que
    /// publicar.
    pub fn toggle_camera(&self) {
        let state = self.state();
        let Some(engine) = self.engine().filter(|_| state.phase == VoicePhase::In) else { return };
        let on = state.camera.is_off();
        self.change(|state| {
            state.error = None;
            state.camera_paused = false;
            if on {
                state.camera = Publishing::Starting;
            } else {
                stop_own(state, VideoSource::Camera);
            }
        });
        engine.set_camera(on);
    }

    /// La app dejó de verse (teléfono bloqueado, otra app delante): tu cámara
    /// se apaga, también si estaba arrancando, y la sala lo dice
    /// (`camera_paused`). Volver no la enciende: eso lo hace la persona.
    pub fn pause_camera(&self) {
        if self.state().camera.is_off() {
            return;
        }
        self.change(|state| {
            state.camera_paused = true;
            stop_own(state, VideoSource::Camera);
        });
        if let Some(engine) = self.engine() {
            engine.set_camera(false);
        }
    }

    /// Compartir pantalla: si ya compartes (o lo estás pidiendo), para; si no
    /// hay dónde elegir, comparte lo único que hay (o deja elegir al
    /// sistema); si hay varias pantallas o ventanas, abre el selector.
    pub fn toggle_share(&self) {
        let state = self.state();
        let Some(engine) = self.engine().filter(|_| state.phase == VoicePhase::In) else { return };
        if !state.sharing.is_off() {
            self.change(|state| {
                state.error = None;
                state.picking = None;
                stop_own(state, VideoSource::Screen);
            });
            engine.stop_share();
            return;
        }
        let sources = engine.screen_sources();
        match sources.without_asking() {
            Some(source) => self.start_share(engine.as_ref(), source),
            None => self.change(|state| {
                state.error = None;
                state.picking = Some(sources);
            }),
        }
    }

    /// La fuente elegida en el selector. Sin selector abierto no hace nada:
    /// un clic que llega tarde no comparte lo que ya se canceló.
    pub fn pick_screen(&self, source: ScreenSource) {
        if self.state().picking.is_none() {
            return;
        }
        if let Some(engine) = self.engine() {
            self.start_share(engine.as_ref(), Some(source));
        }
    }

    pub fn cancel_pick(&self) {
        self.change(|state| state.picking = None);
    }

    fn start_share(&self, engine: &dyn VoiceEngine, source: Option<ScreenSource>) {
        self.change(|state| {
            state.error = None;
            state.picking = None;
            state.sharing = Publishing::Starting;
        });
        engine.share_screen(source);
    }

    /// Ensordece, o lo quita. Ensordecer silencia también el micrófono, y
    /// quitarlo **no** lo devuelve: quien se pone sordo casi siempre se está
    /// apartando, y volver hablando sin querer es el accidente que este botón
    /// existe para evitar. Reabrir el micrófono es un gesto aparte.
    pub fn toggle_deaf(&self) {
        let next = !self.state().deaf;
        self.change(|state| {
            state.deaf = next;
            if next {
                state.mic = false;
                state.self_muted = true;
                if let Some(me) = state.me.clone() {
                    state.muted.insert(me, true);
                }
            }
        });
        self.tell_engine_audio();
    }

    /// La supresión de ruido: se recuerda, y se aplica ya si hay llamada.
    pub fn set_noise_suppression(&self, on: bool) {
        if let Ok(raw) = serde_json::to_string(&on) {
            let _ = self.core.inner.storage.set(NOISE_KEY, &raw);
        }
        self.change(|state| state.noise_suppression = on);
        if self.state().phase != VoicePhase::Out {
            if let Some(engine) = self.engine() {
                engine.set_noise_suppression(on);
            }
        }
    }

    /// Lo elegido en esta máquina, para dárselo al motor al arrancar: quien
    /// corrigió el micrófono una vez no tiene que hacerlo cada día.
    pub fn device_choices(&self) -> DeviceChoices {
        self.core.inner.storage.get(DEVICES_KEY).and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default()
    }

    /// Apunta un micrófono (`output: false`) o un altavoz elegido a mano.
    pub fn choose_device(&self, output: bool, id: Option<String>) {
        self.edit_choices(|choices| if output { choices.output = id } else { choices.input = id });
    }

    /// Apunta la cámara elegida, por su nombre.
    pub fn choose_camera(&self, name: Option<String>) {
        self.edit_choices(|choices| choices.camera = name);
    }

    /// Cambia una elección sin pisar las otras.
    fn edit_choices(&self, edit: impl FnOnce(&mut DeviceChoices)) {
        let mut choices = self.device_choices();
        edit(&mut choices);
        if let Ok(raw) = serde_json::to_string(&choices) {
            let _ = self.core.inner.storage.set(DEVICES_KEY, &raw);
        }
    }

    pub fn clear_error(&self) {
        self.change(|state| state.error = None);
    }

    pub fn clear_moved(&self) {
        self.change(|state| state.moved = None);
    }

    /// Lo que cuenta el motor. Fuera de una sala no se escucha: lo que llegue
    /// es de una que ya se dejó.
    pub fn engine_event(&self, event: VoiceEvent) {
        if self.state().phase == VoicePhase::Out {
            return;
        }
        match event {
            VoiceEvent::Connected { identity } => self.change(|state| {
                state.me = Some(identity);
                state.phase = VoicePhase::In;
            }),
            VoiceEvent::Joined { identity, name } => {
                self.answered_by(&identity);
                self.change(|state| {
                    if !state.people.iter().any(|peer| peer.identity == identity) {
                        state.people.push(VoicePeer { identity, name });
                    }
                })
            }
            VoiceEvent::Left { identity } => self.change(|state| {
                state.people.retain(|peer| peer.identity != identity);
                // Fuera de los que hablan: quien se va hablando dejaría su
                // punto encendido para siempre. Y fuera de los silenciados:
                // quien se fue mudo y vuelve abierto saldría silenciado.
                state.speaking.retain(|id| *id != identity);
                state.muted.remove(&identity);
                // Y su vídeo: su cámara, su pantalla y el foco si era suyo.
                state.cameras.retain(|id| *id != identity);
                state.screens.retain(|id| *id != identity);
                settle_video(state);
            }),
            VoiceEvent::Video { identity, source, enabled } => self.change(|state| {
                if state.me.as_deref() == Some(identity.as_str()) {
                    apply_own_video(state, source, enabled);
                }
                apply_video(state, identity, source, enabled)
            }),
            VoiceEvent::VideoFailed { source, code } => self.change(|state| apply_own_failure(state, source, code)),
            VoiceEvent::MicUnavailable { code } => self.change(|state| {
                state.listen_only = Some(code);
                state.mic = false;
                if let Some(me) = state.me.clone() {
                    state.muted.insert(me, true);
                }
            }),
            VoiceEvent::Speaking { identities } => self.change(|state| state.speaking = identities),
            VoiceEvent::SelfSpeaking { speaking } => self.change(|state| state.self_speaking = speaking),
            VoiceEvent::Muted { identity, muted } => self.change(|state| {
                state.muted.insert(identity, muted);
            }),
            VoiceEvent::Latency { ms } => self.change(|state| state.latency_ms = Some(ms)),
            VoiceEvent::Recording { active, id, by, since } => self.change(|state| {
                state.recording = active.then_some(VoiceRecording { id, by, since });
            }),
            VoiceEvent::Disconnected { reason } => {
                self.next_turn();
                self.change(|state| {
                    let space_id = state.space_id.clone();
                    let error = disconnect_reason(&reason).map(|code| VoiceError { message: code.clone(), code, space_id });
                    let title = state.title.clone().filter(|_| state.visitor);
                    *state = VoiceState { error, visitor: state.visitor, title, ..state.outside() };
                });
                // La sala soltó, pero el micrófono del motor sigue abierto
                // hasta que se le diga: fuera de una sala no se publica nada.
                if let Some(engine) = self.engine().filter(|_| crate::rt::can_spawn()) {
                    crate::rt::spawn(async move { engine.leave().await });
                }
                self.occupancy_soon();
            }
        }
    }

    /// Empieza a mirar quién anda por los canales. Lo que devuelve deja de
    /// hacerlo al soltarse.
    pub fn watch_occupancy(&self) -> OccupancyWatch {
        self.start_watching();
        OccupancyWatch { voice: self.core.voice() }
    }

    /// Lo mismo, contado a mano, para quien no puede soltar un guardián (el
    /// móvil).
    pub fn start_watching(&self) {
        let first = {
            let mut data = self.data();
            data.watchers += 1;
            data.watchers == 1
        };
        if first {
            let turn = self.core.own().occupancy_turn.fetch_add(1, Ordering::SeqCst) + 1;
            let voice = self.core.voice();
            let every = self.core.inner.config.voice_presence_every;
            crate::rt::spawn(async move {
                while voice.core.own().occupancy_turn.load(Ordering::SeqCst) == turn {
                    voice.refresh_occupancy().await;
                    crate::rt::sleep(every).await;
                }
            });
        }
    }

    /// Starts watching, saying of which organization: for a screen that keeps
    /// on its own which one it looks at. Another one is asked for right away,
    /// and what there was of the one before is not painted.
    pub fn watch_org(&self, org_id: &str) {
        let (moved, first) = {
            let mut data = self.data();
            let moved = data.watched_org.as_deref() != Some(org_id);
            data.watched_org = Some(org_id.to_string());
            (moved, data.watchers == 0)
        };
        self.start_watching();
        if moved && !first {
            self.change(|_| {});
            self.occupancy_soon();
        }
    }

    /// A screen that just loaded over a core that was already running: nobody
    /// of the one before is watching any more, and the call it finds goes on
    /// small, because loading is not asking for it in full.
    pub fn screen_opened(&self) {
        self.core.own().occupancy_turn.fetch_add(1, Ordering::SeqCst);
        self.data().watchers = 0;
        if self.state().stage_open {
            self.close_stage();
        }
    }

    pub fn stop_watching(&self) {
        let last = {
            let mut data = self.data();
            data.watchers = data.watchers.saturating_sub(1);
            data.watchers == 0
        };
        if last {
            self.core.own().occupancy_turn.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Pregunta quién anda por los canales de la organización que se mira.
    /// Si falla, se queda lo que había: es informativo y se reintenta solo.
    pub async fn refresh_occupancy(&self) {
        let Some(org_id) = self.looked_org().filter(|id| !id.is_empty()) else { return };
        let path = format!("/api/v1/chat/voice-presence?orgId={org_id}");
        let Ok(found) = self.core.get::<HashMap<String, Vec<VoicePeer>>>(&path).await else { return };
        if self.looked_org().as_deref() != Some(org_id.as_str()) {
            return;
        }
        self.data().occupancy_org = Some(org_id);
        self.change(|state| state.occupancy = found);
    }

    /// Una pregunta suelta, si alguien mira: al entrar o salir uno mismo, o
    /// al cambiar de organización.
    pub(crate) fn occupancy_soon(&self) {
        if self.data().watchers == 0 {
            return;
        }
        let voice = self.core.voice();
        crate::rt::spawn(async move { voice.refresh_occupancy().await });
    }

    /// Whoever was in left: it hangs up, and nobody goes on asking for them.
    pub(crate) fn retire(&self) {
        self.next_turn();
        self.core.own().occupancy_turn.fetch_add(1, Ordering::SeqCst);
        if let Some(engine) = self.engine().filter(|_| crate::rt::can_spawn()) {
            crate::rt::spawn(async move { engine.leave().await });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Qué cortes se le dicen a alguien. Roturas que atrapa: decir «saliste»
    /// cuando colgaste tú; callar un motivo nuevo que no se conoce; enseñar
    /// el motivo crudo de LiveKit en vez de su etiqueta.
    #[test]
    fn which_disconnections_are_told() {
        assert_eq!(disconnect_reason("ClientInitiated"), None);
        assert_eq!(disconnect_reason("UnknownReason"), None);
        assert_eq!(disconnect_reason("DuplicateIdentity").as_deref(), Some("voice-joined-elsewhere"));
        assert_eq!(disconnect_reason("ParticipantRemoved").as_deref(), Some("voice-removed"));
        assert_eq!(disconnect_reason("SignalClose").as_deref(), Some("SignalClose"));
    }

    /// Rotura que atrapa: marcar «Invitado» a un compañero o dejar sin marca
    /// a quien entró con un enlace.
    #[test]
    fn only_people_from_outside_are_marked_as_guests() {
        let state = VoiceState {
            people: vec![VoicePeer { identity: "u2".into(), name: "Luis".into() }, VoicePeer { identity: "guest:g1".into(), name: "Marta".into() }],
            ..VoiceState::default()
        };
        let tiles = voice_tiles(&state, Locale::Es);
        assert_eq!(tiles.iter().map(|tile| tile.guest).collect::<Vec<_>>(), [false, true]);
    }

    /// Las iniciales, como Tauri. Roturas que atrapa: tomar las dos primeras
    /// letras de un nombre con apellido; romperse con un nombre vacío.
    #[test]
    fn initials_like_the_other_app() {
        assert_eq!(person_initials("Luis Mora"), "LM");
        assert_eq!(person_initials("ana"), "AN");
        assert_eq!(person_initials("@jose.guzman"), "JG");
        assert_eq!(person_initials("  "), "?");
    }

    /// Los nombres en una frase. Rotura que atrapa: «Ana, Luis, Eva» sin la
    /// conjunción, o la coma de serie en castellano.
    #[test]
    fn names_read_as_a_sentence() {
        let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        assert_eq!(join_names(&names(&["Ana"]), Locale::Es), "Ana");
        assert_eq!(join_names(&names(&["Ana", "Luis"]), Locale::Es), "Ana y Luis");
        assert_eq!(join_names(&names(&["Ana", "Luis", "Eva"]), Locale::Es), "Ana, Luis y Eva");
        assert_eq!(join_names(&names(&["Ana", "Luis", "Eva"]), Locale::En), "Ana, Luis, and Eva");
        assert_eq!(join_names(&names(&["Ana", "Luis"]), Locale::En), "Ana and Luis");
    }

    /// Quien entra silenciado puede no publicar pista, y entonces nadie avisa
    /// de su micrófono. Rotura que atrapa: enseñarlo abierto.
    #[test]
    fn whoever_has_no_microphone_track_shows_as_muted() {
        let mut state = VoiceState { phase: VoicePhase::In, people: vec![VoicePeer { identity: "u2".into(), name: "Luis".into() }], ..VoiceState::default() };
        assert!(voice_tiles(&state, Locale::Es)[0].muted);
        state.muted.insert("u2".into(), false);
        assert!(!voice_tiles(&state, Locale::Es)[0].muted, "al publicarla se quita");
    }

    /// Los recuadros y la línea de la cabecera. Roturas que atrapa: no
    /// contarte a ti (la sala diría «nadie» con alguien dentro); tu mudo
    /// sacado del mapa del servidor y no de tu botón; tu «hablando» sacado
    /// de la lista del servidor; la latencia mientras conecta; repetirte si
    /// el motor también te cuenta.
    #[test]
    fn the_room_counts_you_first() {
        let mut state = VoiceState { phase: VoicePhase::In, me: Some("u1".into()), mic: false, self_speaking: true, latency_ms: Some(40), ..VoiceState::default() };
        state.people = vec![VoicePeer { identity: "u1".into(), name: "Ana".into() }, VoicePeer { identity: "u2".into(), name: "Luis Mora".into() }];
        state.speaking = vec!["u1".into()];
        state.muted.insert("u1".into(), false);
        state.muted.insert("u2".into(), true);
        let tiles = voice_tiles(&state, Locale::Es);
        assert_eq!(tiles.len(), 2);
        assert_eq!((tiles[0].me, tiles[0].name.as_str(), tiles[0].muted, tiles[0].speaking), (true, "Tú", true, true));
        assert_eq!((tiles[1].initials.as_str(), tiles[1].muted, tiles[1].speaking), ("LM", true, false));
        assert_eq!(voice_status(&state, Locale::Es), "2 en la llamada · 40 ms");

        state.people.truncate(1);
        assert_eq!(voice_status(&state, Locale::Es), "nadie más todavía · 40 ms");
        state.phase = VoicePhase::Joining;
        assert_eq!(voice_status(&state, Locale::Es), "conectando…");
    }

    fn peers(state: &mut VoiceState) {
        state.phase = VoicePhase::In;
        state.me = Some("u1".into());
        state.people = vec![VoicePeer { identity: "u2".into(), name: "Luis".into() }, VoicePeer { identity: "u3".into(), name: "Eva".into() }];
    }

    /// Sin pantalla ni foco, rejilla; con una pantalla, al escenario con su
    /// nombre y todos en la tira; el foco a mano manda sobre la pantalla.
    /// Roturas que atrapa: escenario sin nada que enseñar; el foco que no
    /// gana a la pantalla; dejar fuera de la tira al que está en grande; la
    /// cámara de alguien sin marcar en su recuadro.
    #[test]
    fn the_stage_is_the_focus_or_else_the_first_screen() {
        let mut state = VoiceState::default();
        peers(&mut state);
        apply_video(&mut state, "u3".into(), VideoSource::Camera, true);
        let VoiceLayout::Grid { tiles } = voice_layout(&state, Locale::Es) else { panic!("sin pantalla ni foco es rejilla") };
        assert_eq!(tiles.iter().map(|tile| tile.camera).collect::<Vec<_>>(), [false, false, true]);

        apply_video(&mut state, "u2".into(), VideoSource::Screen, true);
        let VoiceLayout::Stage { on_stage, strip, faces_out } = voice_layout(&state, Locale::Es) else { panic!("una pantalla va al escenario") };
        assert_eq!((on_stage.identity.as_str(), on_stage.name.as_str(), on_stage.source, faces_out), ("u2", "Luis", VideoSource::Screen, false));
        assert_eq!(strip.len(), 3);

        state.focus = Some(VoiceFocus { identity: "u3".into(), source: VideoSource::Camera });
        let VoiceLayout::Stage { on_stage, .. } = voice_layout(&state, Locale::Es) else { panic!() };
        assert_eq!((on_stage.identity.as_str(), on_stage.source), ("u3", VideoSource::Camera));
    }

    /// La primera pantalla se queda el escenario; si para, pasa la siguiente.
    /// Roturas que atrapa: que la segunda se lo quite; perder la segunda
    /// cuando la primera para; repetir a alguien que avisa dos veces.
    #[test]
    fn a_second_screen_waits_its_turn() {
        let mut state = VoiceState::default();
        peers(&mut state);
        apply_video(&mut state, "u2".into(), VideoSource::Screen, true);
        apply_video(&mut state, "u3".into(), VideoSource::Screen, true);
        apply_video(&mut state, "u3".into(), VideoSource::Screen, true);
        assert_eq!(on_stage(&state).unwrap().identity, "u2");
        apply_video(&mut state, "u2".into(), VideoSource::Screen, false);
        assert_eq!(state.screens, ["u3"]);
        assert_eq!(on_stage(&state).unwrap().identity, "u3");
    }

    /// El foco se suelta cuando su vídeo se apaga, y la tira se olvida sin
    /// escenario. Roturas que atrapa: un escenario negro por un foco a una
    /// cámara apagada; la tira puesta en la siguiente pantalla.
    #[test]
    fn the_focus_lets_go_when_its_video_goes() {
        let mut state = VoiceState::default();
        peers(&mut state);
        apply_video(&mut state, "u3".into(), VideoSource::Camera, true);
        state.focus = Some(VoiceFocus { identity: "u3".into(), source: VideoSource::Camera });
        state.faces_out = true;
        apply_video(&mut state, "u3".into(), VideoSource::Camera, false);
        assert_eq!((state.focus.clone(), state.faces_out), (None, false));
    }

    /// El nombre de la sala. Rotura que atrapa: llamar a una reunión por el
    /// canal del que cuelga.
    #[test]
    fn a_meeting_is_called_by_its_title() {
        let channel = VoiceState { space_name: Some("producto".into()), ..VoiceState::default() };
        assert_eq!(voice_room_name(&channel, Locale::Es), "producto");
        let meeting = VoiceState { meet_id: Some("m1".into()), space_name: Some("producto".into()), title: Some("Con el cliente".into()), ..VoiceState::default() };
        assert_eq!(voice_room_name(&meeting, Locale::Es), "Con el cliente");
    }

    /// La frase de un fallo. Roturas que atrapa: enseñar la etiqueta cruda;
    /// perder lo que llegó cuando la etiqueta no está en el catálogo.
    #[test]
    fn a_failure_reads_in_your_language() {
        let known = VoiceError { code: "voice-no-mic".into(), message: "voice-no-mic".into(), space_id: None };
        assert_eq!(voice_error_phrase(&known, Locale::Es), "No se encontró ningún micrófono.");
        let unknown = VoiceError { code: "voice-something-new".into(), message: "algo nuevo".into(), space_id: None };
        assert_eq!(voice_error_phrase(&unknown, Locale::Es), "algo nuevo");
    }
}
