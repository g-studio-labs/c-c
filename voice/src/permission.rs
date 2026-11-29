//! El permiso del micrófono que da el sistema, antes de abrirlo.
//!
//! En macOS, con el permiso denegado, CoreAudio no da error: entrega
//! silencio, y se entraría «con micrófono» sin que nadie te oiga. Y sin
//! preguntar antes, el diálogo lo dispara cpal al abrir y se publica silencio
//! mientras sigue abierto. Por eso se pregunta aquí, en el hilo del
//! micrófono, y se espera la respuesta.
//!
//! En Windows el permiso no se consulta: WASAPI contesta `E_ACCESSDENIED` al
//! abrir, y `denied_by_the_system` reconoce ese texto.

use crate::error::VoiceError;

/// Lo que dice el sistema del permiso del micrófono, con los nombres de
/// `AVAuthorizationStatus`.
// Fuera de macOS el sistema sólo contesta `Authorized`: los demás estados
// los construyen las pruebas.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MicStatus {
    NotDetermined,
    Restricted,
    Denied,
    Authorized,
}

/// Qué hacer antes de abrir el micrófono.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MicAccess {
    Proceed,
    AskFirst,
    Denied,
}

/// Restringido (control parental, MDM) cuenta como denegado: tampoco lo
/// puede cambiar quien pide entrar, pero el aviso le dice dónde mirar.
pub(crate) fn decide(status: MicStatus) -> MicAccess {
    match status {
        MicStatus::Authorized => MicAccess::Proceed,
        MicStatus::NotDetermined => MicAccess::AskFirst,
        MicStatus::Denied | MicStatus::Restricted => MicAccess::Denied,
    }
}

/// Quien contesta por el sistema. Existe para las pruebas: el de verdad
/// (`SystemPermission`) sólo pregunta algo en macOS.
pub(crate) trait MicPermission: Send + 'static {
    fn status(&self) -> MicStatus;
    /// Saca el diálogo y **bloquea** hasta la respuesta: sí o no.
    fn request(&self) -> bool;
}

/// Se llama en el hilo del micrófono, antes de buscar el dispositivo. Lo
/// que tarde en contestar la persona lo acota el `OPEN_TIMEOUT` de quien
/// espera ese hilo.
pub(crate) fn ensure(permission: &dyn MicPermission) -> Result<(), VoiceError> {
    match decide(permission.status()) {
        MicAccess::Proceed => Ok(()),
        MicAccess::Denied => {
            log::warn!("micro: el sistema no da permiso para usarlo");
            Err(VoiceError::MicDenied)
        }
        MicAccess::AskFirst => {
            log::info!("micro: pidiendo permiso al sistema");
            if permission.request() {
                Ok(())
            } else {
                log::warn!("micro: el permiso no se concedió");
                Err(VoiceError::MicDenied)
            }
        }
    }
}

/// `E_ACCESSDENIED`, como lo escribe el `Display` de un error de Windows
/// («… (0x80070005)», con el texto en el idioma del sistema). cpal 0.18 lo
/// trae dentro de su `BackendSpecific` cuando «Privacidad → Micrófono» está
/// apagado para las apps de escritorio. Sin medir aún en una máquina: el
/// diario de la 585 apunta el texto entero.
const ACCESS_DENIED: [&str; 3] = ["0x80070005", "e_accessdenied", "-2147024891"];

/// Lo que devuelve cpal al no poder abrir el micrófono: si es el sistema
/// negando el permiso, `MicDenied` (el aviso lleva a sus ajustes); si no,
/// `MicOpen` con el texto para el diario.
pub(crate) fn open_failure(text: String) -> VoiceError {
    if denied_by_the_system(&text) {
        log::warn!("micro: el sistema niega el permiso: {text}");
        VoiceError::MicDenied
    } else {
        VoiceError::MicOpen(text)
    }
}

fn denied_by_the_system(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    ACCESS_DENIED.iter().any(|code| text.contains(code))
}

pub(crate) struct SystemPermission;

#[cfg(target_os = "macos")]
impl MicPermission for SystemPermission {
    fn status(&self) -> MicStatus {
        use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};
        let Some(audio) = (unsafe { AVMediaTypeAudio }) else {
            return MicStatus::Authorized;
        };
        let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) };
        if status == AVAuthorizationStatus::Authorized {
            MicStatus::Authorized
        } else if status == AVAuthorizationStatus::Denied {
            MicStatus::Denied
        } else if status == AVAuthorizationStatus::Restricted {
            MicStatus::Restricted
        } else {
            MicStatus::NotDetermined
        }
    }

    fn request(&self) -> bool {
        use block2::RcBlock;
        use objc2::runtime::Bool;
        use objc2_av_foundation::{AVCaptureDevice, AVMediaTypeAudio};
        let Some(audio) = (unsafe { AVMediaTypeAudio }) else {
            return true;
        };
        let (tx, rx) = std::sync::mpsc::channel::<bool>();
        let answer = RcBlock::new(move |granted: Bool| {
            let _ = tx.send(granted.as_bool());
        });
        unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(audio, &answer) };
        // Sin cota, un diálogo que nadie contesta dejaría este hilo vivo
        // para siempre; quien espera ya se rindió a los quince segundos.
        rx.recv_timeout(std::time::Duration::from_secs(120)).unwrap_or(false)
    }
}

#[cfg(not(target_os = "macos"))]
impl MicPermission for SystemPermission {
    fn status(&self) -> MicStatus {
        MicStatus::Authorized
    }

    fn request(&self) -> bool {
        true
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Roturas que atrapa: abrir con el permiso denegado o restringido (se
    /// publicaría silencio «con micrófono»); abrir sin preguntar cuando aún
    /// no se ha decidido; preguntar cada vez a quien ya dijo que sí.
    #[test]
    fn what_to_do_with_each_answer_of_the_system() {
        assert_eq!(decide(MicStatus::Authorized), MicAccess::Proceed);
        assert_eq!(decide(MicStatus::NotDetermined), MicAccess::AskFirst);
        assert_eq!(decide(MicStatus::Denied), MicAccess::Denied);
        assert_eq!(decide(MicStatus::Restricted), MicAccess::Denied);
    }

    /// Roturas que atrapa: tomar el «no» del diálogo por un sí; no esperar
    /// la respuesta antes de abrir.
    #[test]
    fn asking_waits_for_the_answer_and_a_no_is_a_denial() {
        let asked = Fake::new(MicStatus::NotDetermined, true);
        assert_eq!(ensure(&asked), Ok(()));
        assert_eq!(asked.asked(), 1, "abrió sin preguntar");
        assert_eq!(ensure(&Fake::new(MicStatus::NotDetermined, false)), Err(VoiceError::MicDenied));
        let denied = Fake::new(MicStatus::Denied, true);
        assert_eq!(ensure(&denied), Err(VoiceError::MicDenied));
        assert_eq!(denied.asked(), 0, "volvió a preguntar a quien ya dijo que no");
        let granted = Fake::new(MicStatus::Authorized, false);
        assert_eq!(ensure(&granted), Ok(()));
        assert_eq!(granted.asked(), 0, "preguntó a quien ya dijo que sí");
    }

    /// Roturas que atrapa: tomar un `E_ACCESSDENIED` de Windows por «no se
    /// pudo abrir» (el aviso no llevaría a los ajustes de privacidad), o
    /// cualquier fallo por un permiso negado.
    #[test]
    fn windows_denying_the_microphone_is_a_denial_not_a_failure_to_open() {
        for text in [
            "no se pudo abrir «Micrófono (Realtek)»: A backend-specific error has occurred: Acceso denegado. (0x80070005)",
            "no se pudo arrancar «Mic»: Access is denied. (0X80070005)",
            "el micrófono no dice su formato: E_ACCESSDENIED",
            "HRESULT -2147024891",
        ] {
            assert_eq!(open_failure(text.into()), VoiceError::MicDenied, "{text}");
        }
        for text in ["no se pudo abrir «Mic»: The requested device is no longer available. (0x88890004)", "dispositivo ocupado", "0x8007000E"] {
            assert_eq!(open_failure(text.into()), VoiceError::MicOpen(text.into()), "{text}");
        }
    }

    pub(crate) struct Fake {
        status: MicStatus,
        grant: bool,
        asked: std::sync::Arc<std::sync::atomic::AtomicU32>,
    }

    impl Fake {
        pub(crate) fn new(status: MicStatus, grant: bool) -> Self {
            Fake { status, grant, asked: Default::default() }
        }

        pub(crate) fn asked(&self) -> u32 {
            self.asked.load(std::sync::atomic::Ordering::SeqCst)
        }

        /// La cuenta de preguntas, para leerla después de soltar el `Fake`
        /// en el hilo del micrófono.
        pub(crate) fn counter(&self) -> std::sync::Arc<std::sync::atomic::AtomicU32> {
            self.asked.clone()
        }
    }

    impl MicPermission for Fake {
        fn status(&self) -> MicStatus {
            self.status
        }

        fn request(&self) -> bool {
            self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.grant
        }
    }
}
