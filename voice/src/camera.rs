//! Tu cámara: listarla, abrirla y capturarla en su propio hilo
//! (command-and-control-445). Portado de `usable_cameras` y `start_camera`
//! de `spikes/calls-native/src/call.rs`. Por nokhwa: V4L2 en Linux, Media
//! Foundation en Windows y AVFoundation en macOS (command-and-control-594).
//!
//! Se elige **por nombre**: el índice se mueve al enchufar otra.
//!
//! **COM en Windows.** nokhwa inicializa COM (STA) y Media Foundation una
//! sola vez por proceso, en el hilo que lo llame primero, y lo suelta cuando
//! se cierra la última cámara. Listar (en el hilo de `Engine::devices`) y
//! abrir (en el de la cámara) son hilos distintos, y no se añade
//! `CoInitializeEx` en el de la cámara: la fase 0 de la 594 midió que listar
//! da `Ok` desde un hilo nuevo sin COM, también siendo la primera llamada del
//! proceso. Si abrir una cámara de verdad lo necesitara (sin medir: los
//! runners no tienen webcam), el diario apunta el error entero de nokhwa.

use std::sync::atomic::{AtomicBool, Ordering};

use livekit::webrtc::native::yuv_helper;
use livekit::webrtc::prelude::I420Buffer;
use livekit::webrtc::video_source::native::NativeVideoSource;
use tokio::runtime::Handle;

use crate::devices::Device;
use crate::error::VoiceError;
use crate::permission::{self, MediaKind, MediaPermission, SystemPermission};
use crate::publish::{self, Capture, Outlet, Publishing, Started};

/// Fallos seguidos de la cámara antes de rendirse.
const STREAK_MAX: u32 = 30;

/// En qué orden probar las cámaras: las que se llaman como la elegida
/// primero; si no hay ninguna (se desenchufó), todas, que caer en otra es
/// mejor que no tener cámara. En Linux cada webcam sale dos veces con el
/// mismo nombre (el segundo nodo es de metadatos y no captura): se prueban
/// las dos.
pub(crate) fn candidates(names: &[String], chosen: Option<&str>) -> Vec<usize> {
    let matching: Vec<usize> = (0..names.len()).filter(|&i| Some(names[i].as_str()) == chosen).collect();
    if matching.is_empty() {
        (0..names.len()).collect()
    } else {
        matching
    }
}

/// Las cámaras como las enseña la pantalla: una por nombre, con la que se
/// usaría marcada. El `id` es el nombre, que es lo que se elige.
pub(crate) fn as_devices(names: &[String], chosen: Option<&str>) -> Vec<Device> {
    let current = candidates(names, chosen).first().map(|&i| names[i].clone());
    let mut seen = std::collections::HashSet::new();
    names.iter().filter(|name| seen.insert(name.as_str())).map(|name| Device { id: name.clone(), name: name.clone(), current: Some(name) == current.as_ref() }).collect()
}

/// La cámara puesta y de qué orden es. Cada encender o apagar es un turno
/// nuevo, y sólo el último puede dejar una cámara puesta: encender espera a
/// que se suelte la anterior, y en esa espera pueden llegar otras órdenes.
pub(crate) struct CameraSlot<H> {
    turn: u64,
    current: Option<H>,
}

impl<H> Default for CameraSlot<H> {
    fn default() -> Self {
        CameraSlot { turn: 0, current: None }
    }
}

impl<H> CameraSlot<H> {
    /// Una orden nueva: deja viejas las anteriores y devuelve la cámara que
    /// estaba puesta, para soltarla.
    pub(crate) fn begin(&mut self) -> (u64, Option<H>) {
        self.turn += 1;
        (self.turn, self.current.take())
    }

    pub(crate) fn is_current(&self, turn: u64) -> bool {
        self.turn == turn
    }

    /// Pone la cámara de ese turno. Si ya llegó otra orden, se la devuelve
    /// para que quien llama la suelte.
    pub(crate) fn attach(&mut self, turn: u64, handle: H) -> Result<(), H> {
        if !self.is_current(turn) {
            return Err(handle);
        }
        self.current = Some(handle);
        Ok(())
    }

    /// La de ese turno falló: se quita, si sigue siendo la puesta.
    pub(crate) fn fail(&mut self, turn: u64) -> Option<H> {
        if self.is_current(turn) { self.current.take() } else { None }
    }

    pub(crate) fn is_on(&self) -> bool {
        self.current.is_some()
    }

    pub(crate) fn stop(&mut self) -> Option<H> {
        self.begin().1
    }
}

/// Si el sistema tiene con qué capturar una cámara (un backend de nokhwa).
/// Que haya una webcam no es esto: es la lista.
pub(crate) fn supported() -> bool {
    native::SUPPORTED
}

/// Los nombres de las cámaras que hay, o por qué no se pudieron listar.
/// Barato: no abre ninguna, y en macOS no pregunta el permiso.
pub(crate) fn probe() -> Result<Vec<String>, String> {
    native::probe()
}

/// Las cámaras que hay. Un fallo al listar va al diario y cuenta como «no
/// hay ninguna»: la interfaz sólo distingue si hay o no.
pub(crate) fn list(chosen: Option<&str>) -> Vec<Device> {
    let names = probe().unwrap_or_else(|e| {
        log::warn!("cámara: no se pudieron listar: {e}");
        Vec::new()
    });
    as_devices(&names, chosen)
}

/// Abre la cámara elegida en su hilo y empieza a entregar.
pub(crate) fn start(handle: Handle, chosen: Option<String>, publishing: Publishing) -> Result<(Capture, Started), VoiceError> {
    publish::spawn_capture("cámara", handle, publishing, move |outlet, stop| capture(chosen, outlet, stop))
}

/// Antes de abrir, el permiso del sistema (en macOS; en los demás siempre
/// sí): sin él, AVFoundation no da ninguna cámara o da una en negro. Se
/// pregunta en el hilo de la cámara, que no es el de la interfaz, porque
/// preguntar bloquea hasta que la persona contesta.
pub(crate) fn open_with<T>(permission: &dyn MediaPermission, open: impl FnOnce() -> Result<T, VoiceError>) -> Result<T, VoiceError> {
    permission::ensure(permission, MediaKind::Video)?;
    open()
}

/// Por qué no abrió ninguna, con lo que dijo nokhwa de cada intento: lo
/// único que se distingue es lo que la persona puede arreglar. Ocupada
/// (EBUSY en Linux) y el permiso negado por el sistema (`E_ACCESSDENIED` en
/// Windows con «Privacidad → Cámara» apagado), que lleva a sus ajustes.
pub(crate) fn open_failure(mut reasons: Vec<String>) -> VoiceError {
    if reasons.iter().any(|r| r.to_lowercase().contains("busy")) {
        return VoiceError::CameraBusy;
    }
    if reasons.iter().any(|r| permission::is_access_denied(r)) {
        return VoiceError::CameraDenied;
    }
    VoiceError::CameraFailed(reasons.pop().unwrap_or_default())
}

fn capture(chosen: Option<String>, mut outlet: Outlet<NativeVideoSource>, stop: &AtomicBool) {
    let mut camera = match open_with(&SystemPermission, || native::open(chosen.as_deref())) {
        Ok(camera) => camera,
        Err(e) => return outlet.fail(e),
    };
    let mut streak = 0;
    while !stop.load(Ordering::SeqCst) {
        match camera.next_frame() {
            Ok((rgba, width, height)) => {
                streak = 0;
                if !outlet.deliver(&rgba_to_i420(&rgba, width, height)) {
                    return;
                }
            }
            Err(e) => {
                streak += 1;
                if streak >= STREAK_MAX {
                    log::warn!("cámara: {STREAK_MAX} fallos seguidos, se apaga: {e}");
                    return outlet.fail(VoiceError::CameraNoFrames);
                }
            }
        }
    }
}

/// RGBA → I420 con libyuv. La prueba de viabilidad lo hacía a mano, píxel a
/// píxel, y se comía casi un núcleo. En libyuv «ABGR» es R, G, B, A en
/// memoria.
fn rgba_to_i420(rgba: &[u8], width: u32, height: u32) -> I420Buffer {
    let mut buffer = I420Buffer::new(width, height);
    let (stride_y, stride_u, stride_v) = buffer.strides();
    let (y, u, v) = buffer.data_mut();
    yuv_helper::abgr_to_i420(rgba, width * 4, y, stride_y, u, stride_u, v, stride_v, width as i32, height as i32);
    buffer
}

/// Lo que habla con la cámara por `nokhwa`. Aparte, para que las reglas de
/// arriba se prueben sin cámara.
#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
mod native {
    use nokhwa::pixel_format::RgbAFormat;
    use nokhwa::utils::{ApiBackend, CameraInfo, RequestedFormat, RequestedFormatType, Resolution};
    use nokhwa::Camera;

    use super::{candidates, open_failure};
    use crate::error::VoiceError;

    pub(super) const SUPPORTED: bool = true;

    fn query() -> Result<Vec<CameraInfo>, String> {
        nokhwa::query(ApiBackend::Auto).map_err(|e| e.to_string())
    }

    pub(super) fn probe() -> Result<Vec<String>, String> {
        Ok(query()?.iter().map(CameraInfo::human_name).collect())
    }

    pub(super) struct OpenCamera(Camera);

    impl OpenCamera {
        /// El siguiente fotograma, en RGBA, con sus medidas.
        pub(super) fn next_frame(&mut self) -> Result<(Vec<u8>, u32, u32), String> {
            let raw = self.0.frame().map_err(|e| format!("dejó de dar imagen: {e}"))?;
            let image = raw.decode_image::<RgbAFormat>().map_err(|e| format!("no se pudo descodificar: {e}"))?;
            let (width, height) = image.dimensions();
            Ok((image.into_raw(), width, height))
        }
    }

    impl Drop for OpenCamera {
        fn drop(&mut self) {
            let _ = self.0.stop_stream();
        }
    }

    /// La primera candidata que abra, pidiendo en orden 720p, 480p, la de
    /// más fotogramas y la de más resolución: `HighestResolution` exige la
    /// medida exacta, y pedir sólo 720p dejaba sin cámara a quien no la
    /// ofrecía (voice.rs de Tauri).
    pub(super) fn open(chosen: Option<&str>) -> Result<OpenCamera, VoiceError> {
        let cameras = query().unwrap_or_else(|e| {
            log::warn!("cámara: no se pudieron listar: {e}");
            Vec::new()
        });
        let names: Vec<String> = cameras.iter().map(CameraInfo::human_name).collect();
        if cameras.is_empty() {
            return Err(VoiceError::NoCamera);
        }
        let formats = [
            RequestedFormatType::HighestResolution(Resolution::new(1280, 720)),
            RequestedFormatType::HighestResolution(Resolution::new(640, 480)),
            RequestedFormatType::AbsoluteHighestFrameRate,
            RequestedFormatType::AbsoluteHighestResolution,
        ];
        let mut reasons = Vec::new();
        for i in candidates(&names, chosen) {
            for format in formats {
                let opened = Camera::new(cameras[i].index().clone(), RequestedFormat::new::<RgbAFormat>(format)).and_then(|mut camera| camera.open_stream().map(|()| camera));
                match opened {
                    Ok(camera) => {
                        log::info!("cámara: «{}» abierta a {}", names[i], camera.camera_format());
                        return Ok(OpenCamera(camera));
                    }
                    Err(e) => reasons.push(e.to_string()),
                }
            }
        }
        // Entero: lo que diga Media Foundation o AVFoundation al fallar con
        // una cámara de verdad sólo se sabe por aquí.
        log::warn!("cámara: ninguna abrió: {}", reasons.join("; "));
        Err(open_failure(reasons))
    }
}

/// Donde nokhwa no tiene backend no hay cámara.
#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
mod native {
    use crate::error::VoiceError;

    pub(super) const SUPPORTED: bool = false;

    pub(super) fn probe() -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }

    pub(super) struct OpenCamera;

    impl OpenCamera {
        pub(super) fn next_frame(&mut self) -> Result<(Vec<u8>, u32, u32), String> {
            Err("sin cámara".into())
        }
    }

    pub(super) fn open(_chosen: Option<&str>) -> Result<OpenCamera, VoiceError> {
        Err(VoiceError::NoCamera)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|n| n.to_string()).collect()
    }

    /// La elegida se encuentra por su nombre aunque cambie el orden de la
    /// lista; desenchufada, se prueban todas; y se marca una sola vez.
    ///
    /// Roturas que atrapa: elegir por posición (al enchufar otra se abre la
    /// que no es); quedarse sin cámara si la elegida no está; probar sólo el
    /// primer nodo con ese nombre (en Linux, el de metadatos, que no
    /// captura); enseñar la misma webcam dos veces.
    /// Apagar, encender y apagar en el rato en que se suelta la cámara
    /// anterior deja la cámara apagada: el encender que esperaba ya es viejo.
    ///
    /// Roturas que atrapa: un turno que no se mira (la cámara se queda
    /// encendida tras el último apagar); un encender viejo que pisa al
    /// nuevo; un fallo viejo que quita la cámara que está bien puesta.
    #[test]
    fn only_the_last_order_leaves_a_camera_on() {
        let mut slot: CameraSlot<&str> = CameraSlot::default();
        let (first, _) = slot.begin();
        slot.attach(first, "vieja").unwrap();

        let (_off, released) = slot.begin();
        assert_eq!(released, Some("vieja"));
        let (on, _) = slot.begin();
        let (_off_again, _) = slot.begin();
        assert!(!slot.is_current(on), "el encender que esperaba ya no es el último");
        assert_eq!(slot.attach(on, "tarde"), Err("tarde"));
        assert!(!slot.is_on());

        let (late, _) = slot.begin();
        let (latest, _) = slot.begin();
        slot.attach(latest, "nueva").unwrap();
        assert_eq!(slot.attach(late, "otra"), Err("otra"), "un encender viejo no pisa al nuevo");
        assert_eq!(slot.fail(late), None, "un fallo viejo no quita la buena");
        assert!(slot.is_on());
        assert_eq!(slot.fail(latest), Some("nueva"));
        assert!(!slot.is_on());

        let (again, _) = slot.begin();
        slot.attach(again, "otra vez").unwrap();
        assert_eq!(slot.stop(), Some("otra vez"));
        assert_eq!(slot.attach(again, "tarde"), Err("tarde"), "colgar también deja viejo el turno");
    }

    /// La cámara mira el permiso de vídeo antes de abrir, y con un «no»
    /// no llega a abrir: el aviso dice `voice-camera-denied`, que lleva a
    /// los ajustes de la cámara.
    ///
    /// Roturas que atrapa: abrir sin preguntar (AVFoundation daría una
    /// cámara en negro, o ninguna); preguntar por el micrófono; abrir con
    /// el permiso negado; decir `MicDenied`.
    #[test]
    fn the_camera_asks_for_its_permission_before_opening() {
        use crate::permission::{tests::Fake, MediaKind, MediaStatus};
        let opened = std::cell::Cell::new(0);
        let open = || {
            opened.set(opened.get() + 1);
            Ok("cámara")
        };

        let unasked = Fake::new(MediaStatus::NotDetermined, true);
        assert_eq!(open_with(&unasked, open), Ok("cámara"));
        assert_eq!((unasked.asked(), unasked.kinds(), opened.get()), (1, vec![MediaKind::Video], 1), "preguntó por el vídeo y luego abrió");

        for (status, grant) in [(MediaStatus::Denied, true), (MediaStatus::Restricted, true), (MediaStatus::NotDetermined, false)] {
            assert_eq!(open_with(&Fake::new(status, grant), open), Err(VoiceError::CameraDenied), "{status:?}");
        }
        assert_eq!(opened.get(), 1, "abrió sin permiso");
    }

    /// Roturas que atrapa: tomar el `E_ACCESSDENIED` de Windows por un
    /// fallo cualquiera (el aviso no llevaría a «Privacidad → Cámara»);
    /// perder la cámara ocupada; tomar cualquier fallo por un permiso.
    #[test]
    fn why_no_camera_opened() {
        let reasons = |list: &[&str]| list.iter().map(|r| r.to_string()).collect::<Vec<_>>();
        assert_eq!(open_failure(reasons(&["Could not open device: Device or resource busy"])), VoiceError::CameraBusy);
        assert_eq!(
            open_failure(reasons(&["Could not get format", "Failed to activate device: Acceso denegado. (0x80070005)"])),
            VoiceError::CameraDenied
        );
        assert_eq!(open_failure(reasons(&["primero", "Could not open device 0: 0x8007000E"])), VoiceError::CameraFailed("Could not open device 0: 0x8007000E".into()));
        assert_eq!(open_failure(Vec::new()), VoiceError::CameraFailed(String::new()));
    }

    /// Listar las cámaras funciona desde cualquier hilo, también uno nuevo
    /// después de que cpal listara los micrófonos (en Windows, nokhwa
    /// inicializa COM una sola vez por proceso, en el primer hilo que lo
    /// llama). En el CI no hay webcam: la lista viene vacía, pero sin error.
    ///
    /// Roturas que atrapa: un backend de nokhwa que no está en este sistema
    /// (o un `Err(InitializeError)` del COM perdido), que dejaría el botón
    /// «sin cámara» en una máquina que sí tiene; dejar la cámara apagada
    /// en Windows o macOS.
    #[test]
    fn cameras_are_listed_from_any_thread() {
        assert_eq!(supported(), cfg!(any(target_os = "linux", target_os = "windows", target_os = "macos")));
        let _ = crate::devices::list(None, None);
        let probed = std::thread::spawn(probe).join().unwrap();
        assert!(probed.is_ok(), "listar desde un hilo nuevo falló: {probed:?}");
        assert!(probe().is_ok(), "listar otra vez falló");
    }

    #[test]
    fn the_camera_is_found_by_name_whatever_the_order() {
        let before = names(&["Integrated", "Integrated", "Logitech C920", "Logitech C920"]);
        let after = names(&["Logitech C920", "Logitech C920", "Integrated", "Integrated"]);
        assert_eq!(candidates(&before, Some("Logitech C920")), [2, 3]);
        assert_eq!(candidates(&after, Some("Logitech C920")), [0, 1]);
        assert_eq!(candidates(&after, Some("Desenchufada")), [0, 1, 2, 3]);
        assert_eq!(candidates(&after, None), [0, 1, 2, 3]);

        let shown = as_devices(&after, Some("Integrated"));
        let summary: Vec<(&str, bool)> = shown.iter().map(|d| (d.name.as_str(), d.current)).collect();
        assert_eq!(summary, [("Logitech C920", false), ("Integrated", true)]);
        assert!(as_devices(&after, None)[0].current, "sin elegir, la primera");
    }
}
