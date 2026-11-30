//! Los permisos del micrófono y de la cámara que da el sistema, antes de
//! abrirlos.
//!
//! En macOS, con el permiso denegado, CoreAudio no da error: entrega
//! silencio, y se entraría «con micrófono» sin que nadie te oiga. Y sin
//! preguntar antes, el diálogo lo dispara cpal al abrir y se publica silencio
//! mientras sigue abierto. Por eso se pregunta aquí, en el hilo de quien abre
//! (el del micrófono o el de la cámara), y se espera la respuesta. La cámara
//! pregunta lo mismo con `AVMediaTypeVideo`: es lo único que hace el
//! `nokhwa_initialize` que nokhwa pide llamar antes de usar AVFoundation, y
//! así no se pregunta dos veces.
//!
//! En Windows el permiso no se consulta: WASAPI y Media Foundation contestan
//! `E_ACCESSDENIED` al abrir, y `is_access_denied` reconoce ese texto.

use crate::error::VoiceError;

/// De qué es el permiso: `AVMediaTypeAudio` o `AVMediaTypeVideo`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaKind {
    Audio,
    Video,
}

impl MediaKind {
    fn name(self) -> &'static str {
        match self {
            MediaKind::Audio => "micro",
            MediaKind::Video => "cámara",
        }
    }

    fn denied(self) -> VoiceError {
        match self {
            MediaKind::Audio => VoiceError::MicDenied,
            MediaKind::Video => VoiceError::CameraDenied,
        }
    }
}

/// Lo que dice el sistema de un permiso, con los nombres de
/// `AVAuthorizationStatus`.
// Fuera de macOS el sistema sólo contesta `Authorized`: los demás estados
// los construyen las pruebas.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaStatus {
    NotDetermined,
    Restricted,
    Denied,
    Authorized,
}

/// Qué hacer antes de abrir el micrófono o la cámara.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaAccess {
    Proceed,
    AskFirst,
    Denied,
}

/// Restringido (control parental, MDM) cuenta como denegado: tampoco lo
/// puede cambiar quien pide entrar, pero el aviso le dice dónde mirar.
pub(crate) fn decide(status: MediaStatus) -> MediaAccess {
    match status {
        MediaStatus::Authorized => MediaAccess::Proceed,
        MediaStatus::NotDetermined => MediaAccess::AskFirst,
        MediaStatus::Denied | MediaStatus::Restricted => MediaAccess::Denied,
    }
}

/// Quien contesta por el sistema. Existe para las pruebas: el de verdad
/// (`SystemPermission`) sólo pregunta algo en macOS.
pub(crate) trait MediaPermission: Send + 'static {
    fn status(&self, kind: MediaKind) -> MediaStatus;
    /// Saca el diálogo y **bloquea** hasta la respuesta: sí o no.
    fn request(&self, kind: MediaKind) -> bool;
}

/// Se llama en el hilo de quien abre, antes de buscar el dispositivo. Lo
/// que tarde en contestar la persona lo acota el plazo de quien espera ese
/// hilo (`OPEN_TIMEOUT` el micrófono; la cámara, el de su arranque).
pub(crate) fn ensure(permission: &dyn MediaPermission, kind: MediaKind) -> Result<(), VoiceError> {
    let name = kind.name();
    match decide(permission.status(kind)) {
        MediaAccess::Proceed => Ok(()),
        MediaAccess::Denied => {
            log::warn!("{name}: el sistema no da permiso para usarlo");
            Err(kind.denied())
        }
        MediaAccess::AskFirst => {
            log::info!("{name}: pidiendo permiso al sistema");
            if permission.request(kind) {
                Ok(())
            } else {
                log::warn!("{name}: el permiso no se concedió");
                Err(kind.denied())
            }
        }
    }
}

/// `E_ACCESSDENIED`, como lo escribe el `Display` de un error de Windows
/// («… (0x80070005)», con el texto en el idioma del sistema). cpal 0.18 lo
/// trae dentro de su `BackendSpecific` cuando «Privacidad → Micrófono» está
/// apagado para las apps de escritorio, y nokhwa dentro del texto de su
/// error al activar la cámara con «Privacidad → Cámara» apagado. Sin medir
/// aún en una máquina: el diario apunta el texto entero.
const ACCESS_DENIED: [&str; 3] = ["0x80070005", "e_accessdenied", "-2147024891"];

/// Otro programa (o la llamada anterior, aún sin soltar) tiene el
/// micrófono: el `ErrorKind::DeviceBusy` de cpal, que `capture::cpal_text`
/// escribe delante, y por si llega sin él, `AUDCLNT_E_DEVICE_IN_USE` de
/// WASAPI o el `EBUSY` de ALSA.
const BUSY: [&str; 5] = ["devicebusy", "0x8889000a", "audclnt_e_device_in_use", "-2004287478", "device or resource busy"];

/// Lo que devuelve cpal al no poder abrir el micrófono: si es el sistema
/// negando el permiso, `MicDenied` (el aviso lleva a sus ajustes); si está
/// ocupado, `MicBusy` (se reintenta una vez); si no, `MicOpen`. Los dos
/// últimos llevan el texto entero para el diario.
pub(crate) fn open_failure(text: String) -> VoiceError {
    if is_access_denied(&text) {
        log::warn!("micro: el sistema niega el permiso: {text}");
        VoiceError::MicDenied
    } else if busy(&text) {
        VoiceError::MicBusy(text)
    } else {
        VoiceError::MicOpen(text)
    }
}

/// Si un fallo al abrir es el sistema negando el permiso. Lo comparten el
/// micrófono y la cámara.
pub(crate) fn is_access_denied(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    ACCESS_DENIED.iter().any(|code| text.contains(code))
}

fn busy(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    BUSY.iter().any(|code| text.contains(code))
}

pub(crate) struct SystemPermission;

/// El permiso de «Grabación de pantalla» de macOS (TCC), que no es de
/// AVFoundation sino de CoreGraphics. Sólo cuenta donde comparte la app sin el
/// selector de Apple (`ScreenChooser::Main`, macOS 12 y 13): con el selector
/// elige la persona en el diálogo del sistema y no se pide.
pub(crate) trait ScreenPermission: Send + 'static {
    /// Si ya está concedido, sin preguntar (`CGPreflightScreenCaptureAccess`).
    fn preflight(&self) -> bool;
    /// Lanza el aviso del sistema y vuelve enseguida, sin esperar respuesta
    /// (`CGRequestScreenCaptureAccess`): lo concedido sólo vale al volver a
    /// abrir la app.
    fn request(&self);
}

#[cfg(target_os = "macos")]
#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    // macOS 10.15: cabe en el mínimo (12.0) y CoreGraphics ya se enlaza, así
    // que no añade ningún framework en fuerte (`check-weak-frameworks.sh`).
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

#[cfg(target_os = "macos")]
impl ScreenPermission for SystemPermission {
    fn preflight(&self) -> bool {
        // SAFETY: sin argumentos; sólo lee el estado de TCC del proceso.
        unsafe { CGPreflightScreenCaptureAccess() }
    }

    fn request(&self) {
        // SAFETY: sin argumentos; el aviso lo pinta el sistema.
        let granted = unsafe { CGRequestScreenCaptureAccess() };
        log::info!("pantalla: pedido el permiso de grabación de pantalla (concedido ya: {granted})");
    }
}

/// Fuera de macOS nadie da permiso para capturar la pantalla: en Wayland
/// pregunta el portal al capturar, y en X11 y Windows no se pregunta.
#[cfg(not(target_os = "macos"))]
impl ScreenPermission for SystemPermission {
    fn preflight(&self) -> bool {
        true
    }

    fn request(&self) {}
}


#[cfg(target_os = "macos")]
impl SystemPermission {
    fn media_type(kind: MediaKind) -> Option<&'static objc2_av_foundation::AVMediaType> {
        use objc2_av_foundation::{AVMediaTypeAudio, AVMediaTypeVideo};
        match kind {
            MediaKind::Audio => unsafe { AVMediaTypeAudio },
            MediaKind::Video => unsafe { AVMediaTypeVideo },
        }
    }
}

#[cfg(target_os = "macos")]
impl MediaPermission for SystemPermission {
    fn status(&self, kind: MediaKind) -> MediaStatus {
        use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice};
        let Some(media) = Self::media_type(kind) else {
            return MediaStatus::Authorized;
        };
        let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(media) };
        if status == AVAuthorizationStatus::Authorized {
            MediaStatus::Authorized
        } else if status == AVAuthorizationStatus::Denied {
            MediaStatus::Denied
        } else if status == AVAuthorizationStatus::Restricted {
            MediaStatus::Restricted
        } else {
            MediaStatus::NotDetermined
        }
    }

    fn request(&self, kind: MediaKind) -> bool {
        use block2::RcBlock;
        use objc2::runtime::Bool;
        use objc2_av_foundation::AVCaptureDevice;
        let Some(media) = Self::media_type(kind) else {
            return true;
        };
        let (tx, rx) = std::sync::mpsc::channel::<bool>();
        let answer = RcBlock::new(move |granted: Bool| {
            let _ = tx.send(granted.as_bool());
        });
        unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(media, &answer) };
        // Sin cota, un diálogo que nadie contesta dejaría este hilo vivo
        // para siempre; quien espera ya se rindió.
        rx.recv_timeout(std::time::Duration::from_secs(120)).unwrap_or(false)
    }
}

#[cfg(not(target_os = "macos"))]
impl MediaPermission for SystemPermission {
    fn status(&self, _kind: MediaKind) -> MediaStatus {
        MediaStatus::Authorized
    }

    fn request(&self, _kind: MediaKind) -> bool {
        true
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Roturas que atrapa: abrir con el permiso denegado o restringido (se
    /// publicaría silencio «con micrófono», o una cámara en negro); abrir
    /// sin preguntar cuando aún no se ha decidido; preguntar cada vez a
    /// quien ya dijo que sí.
    #[test]
    fn what_to_do_with_each_answer_of_the_system() {
        assert_eq!(decide(MediaStatus::Authorized), MediaAccess::Proceed);
        assert_eq!(decide(MediaStatus::NotDetermined), MediaAccess::AskFirst);
        assert_eq!(decide(MediaStatus::Denied), MediaAccess::Denied);
        assert_eq!(decide(MediaStatus::Restricted), MediaAccess::Denied);
    }

    /// Roturas que atrapa: tomar el «no» del diálogo por un sí; no esperar
    /// la respuesta antes de abrir; que la cámara pregunte por el micrófono
    /// (o al revés), o diga `MicDenied` y el aviso lleve a los ajustes del
    /// micrófono.
    #[test]
    fn asking_waits_for_the_answer_and_a_no_is_a_denial() {
        for (kind, denied) in [(MediaKind::Audio, VoiceError::MicDenied), (MediaKind::Video, VoiceError::CameraDenied)] {
            let asked = Fake::new(MediaStatus::NotDetermined, true);
            assert_eq!(ensure(&asked, kind), Ok(()));
            assert_eq!(asked.asked(), 1, "abrió sin preguntar");
            assert_eq!(asked.kinds(), [kind], "preguntó por otra cosa");
            assert_eq!(ensure(&Fake::new(MediaStatus::NotDetermined, false), kind), Err(denied.clone()));
            let refused = Fake::new(MediaStatus::Denied, true);
            assert_eq!(ensure(&refused, kind), Err(denied.clone()));
            assert_eq!(refused.asked(), 0, "volvió a preguntar a quien ya dijo que no");
            assert_eq!(ensure(&Fake::new(MediaStatus::Restricted, true), kind), Err(denied));
            let granted = Fake::new(MediaStatus::Authorized, false);
            assert_eq!(ensure(&granted, kind), Ok(()));
            assert_eq!(granted.asked(), 0, "preguntó a quien ya dijo que sí");
            assert_eq!(granted.kinds(), [kind], "miró el permiso de otra cosa");
        }
    }

    /// Roturas que atrapa: tomar un `E_ACCESSDENIED` de Windows por «no se
    /// pudo abrir» (el aviso no llevaría a los ajustes de privacidad), o
    /// cualquier fallo por un permiso negado. La misma regla sirve al
    /// micrófono (`open_failure`) y a la cámara (`is_access_denied`).
    #[test]
    fn windows_denying_access_is_a_denial_not_a_failure_to_open() {
        let denied = [
            "no se pudo abrir «Micrófono (Realtek)»: A backend-specific error has occurred: Acceso denegado. (0x80070005)",
            "no se pudo arrancar «Mic»: Access is denied. (0X80070005)",
            "el micrófono no dice su formato: E_ACCESSDENIED",
            "HRESULT -2147024891",
            "Could not open device 0: Failed to activate device: Access is denied. (0x80070005)",
        ];
        for text in denied {
            assert_eq!(open_failure(text.into()), VoiceError::MicDenied, "{text}");
            assert!(is_access_denied(text), "{text}");
        }
        let failed = ["no se pudo abrir «Mic»: The requested device is no longer available. (0x88890004)", "dispositivo ocupado", "0x8007000E"];
        for text in failed {
            assert_eq!(open_failure(text.into()), VoiceError::MicOpen(text.into()), "{text}");
            assert!(!is_access_denied(text), "{text}");
        }
    }

    /// Un micrófono ocupado se reconoce venga como venga el texto, y nada
    /// más cuenta como ocupado: es el único fallo que se reintenta.
    ///
    /// Roturas que atrapa: no reconocer el `DeviceBusy` que escribe
    /// `cpal_text` (o el código de WASAPI, o el `EBUSY` de ALSA) y decir «no
    /// se pudo abrir» sin reintentar; tomar por ocupado un dispositivo que
    /// ya no está, o un permiso negado (que tiene su aviso con los ajustes).
    #[test]
    fn a_busy_microphone_is_told_apart_from_any_other_failure() {
        for text in [
            "no se pudo abrir «Micrófono (Realtek)»: DeviceBusy: El dispositivo lo está usando otra aplicación.",
            "no se pudo arrancar «Mic»: BackendError: Device in use (0x8889000A)",
            "AUDCLNT_E_DEVICE_IN_USE",
            "HRESULT -2004287478",
            "no se pudo abrir «default»: BackendError: ALSA function 'snd_pcm_open' failed: Device or resource busy",
        ] {
            assert_eq!(open_failure(text.into()), VoiceError::MicBusy(text.into()), "{text}");
        }
        assert_eq!(open_failure("DeviceBusy: Acceso denegado. (0x80070005)".into()), VoiceError::MicDenied, "un permiso negado no se reintenta");
        for text in ["no se pudo abrir «Mic»: DeviceNotAvailable: The requested device is no longer available. (0x88890004)", "BackendError: 0x8007000E"] {
            assert_eq!(open_failure(text.into()), VoiceError::MicOpen(text.into()), "{text}");
        }
    }

    pub(crate) struct Fake {
        status: MediaStatus,
        grant: bool,
        asked: std::sync::Arc<std::sync::atomic::AtomicU32>,
        kinds: std::sync::Arc<std::sync::Mutex<Vec<MediaKind>>>,
    }

    impl Fake {
        pub(crate) fn new(status: MediaStatus, grant: bool) -> Self {
            Fake { status, grant, asked: Default::default(), kinds: Default::default() }
        }

        pub(crate) fn asked(&self) -> u32 {
            self.asked.load(std::sync::atomic::Ordering::SeqCst)
        }

        /// De qué se miró el permiso, sin repetir.
        pub(crate) fn kinds(&self) -> Vec<MediaKind> {
            self.kinds.lock().unwrap().clone()
        }

        /// La cuenta de preguntas, para leerla después de soltar el `Fake`
        /// en el hilo del micrófono.
        pub(crate) fn counter(&self) -> std::sync::Arc<std::sync::atomic::AtomicU32> {
            self.asked.clone()
        }

        fn saw(&self, kind: MediaKind) {
            let mut kinds = self.kinds.lock().unwrap();
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
    }

    impl MediaPermission for Fake {
        fn status(&self, kind: MediaKind) -> MediaStatus {
            self.saw(kind);
            self.status
        }

        fn request(&self, kind: MediaKind) -> bool {
            self.saw(kind);
            self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.grant
        }
    }
}
