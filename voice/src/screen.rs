//! Compartir una pantalla o una ventana (command-and-control-446).
//!
//! Con el capturador de escritorio de libwebrtc. En X11 y Windows se listan
//! pantallas y ventanas y se elige en la app; en Wayland la lista viene vacía
//! y elige el diálogo del sistema (el portal). En macOS 14 o superior elige el
//! selector de Apple (`SCContentSharingPicker`, sin pedir «Grabación de
//! pantalla»); en 12 y 13 se comparte la pantalla principal con ese permiso
//! (command-and-control-594, fase 3: con el selector apagado, macOS no lista
//! pantallas que elegir). Portado de `start_screen`, `GlibContext` y
//! `the_system_chooses` de `spikes/calls-native/src/call.rs`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use livekit::webrtc::desktop_capturer::{CaptureError, DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions, DesktopFrame};
use livekit::webrtc::native::yuv_helper;
use livekit::webrtc::prelude::I420Buffer;
use serde::Serialize;
use tokio::runtime::Handle;

use crate::error::VoiceError;
use crate::permission::{ScreenPermission, SystemPermission};
use crate::ScreenChooser;
use crate::publish::{self, Capture, Outlet, Publishing, Started};
use livekit::webrtc::video_source::native::NativeVideoSource;

/// Lo que se espera a que alguien conteste al diálogo del sistema: entre que
/// aparece, se busca la ventana y se acepta pasa más de lo que parece (Tauri
/// empezó con diez segundos).
pub(crate) const PORTAL_WAIT: Duration = Duration::from_secs(60);
/// A ritmo de vídeo y nunca en bucle cerrado: mientras el sistema pregunta,
/// el capturador contesta «todavía no» sin parar.
const FRAME_EVERY: Duration = Duration::from_millis(1000 / 30);

/// Una pantalla o una ventana que se puede compartir. `id` sólo vale para
/// `Call::share` en esta sesión.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScreenSource {
    pub id: String,
    pub title: String,
}

/// Lo que se puede compartir, en dos grupos. Vacío cuando elige el sistema.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ScreenSources {
    pub screens: Vec<ScreenSource>,
    pub windows: Vec<ScreenSource>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SourceKind {
    Screen,
    Window,
}

/// El id lleva el tipo delante: un capturador de pantallas no encuentra una
/// ventana, y el número solo no dice cuál abrir.
fn source_id(kind: SourceKind, id: u64) -> String {
    match kind {
        SourceKind::Screen => format!("screen:{id}"),
        SourceKind::Window => format!("window:{id}"),
    }
}

pub(crate) fn parse_source_id(id: &str) -> Option<(SourceKind, u64)> {
    let (kind, number) = id.split_once(':')?;
    let kind = match kind {
        "screen" => SourceKind::Screen,
        "window" => SourceKind::Window,
        _ => return None,
    };
    Some((kind, number.parse().ok()?))
}

/// Si elige el sistema (el portal de Wayland) y no la app. Ahí la lista trae
/// una entrada de relleno, y preguntar en la app sería preguntar dos veces.
fn the_system_chooses(session_type: Option<&str>, wayland_display: Option<&str>) -> bool {
    session_type == Some("wayland") || wayland_display.is_some_and(|d| !d.is_empty())
}

/// El sistema operativo, para decidir quién elige la pantalla. Un valor y no
/// un `cfg!` suelto, para probar las combinaciones desde Linux.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Os {
    Linux,
    Windows,
    MacOs,
    Other,
}

impl Os {
    pub(crate) fn current() -> Self {
        if cfg!(target_os = "linux") {
            Os::Linux
        } else if cfg!(target_os = "windows") {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::MacOs
        } else {
            Os::Other
        }
    }
}

/// Lo que deja crear el capturador de cada clase. Van como funciones: sólo
/// se pregunta por el que hace falta (crear uno habla con el sistema), y en
/// Linux por ninguno.
pub(crate) struct Probes<G, S> {
    /// El genérico con el selector de Apple: sólo existe en macOS 14 o
    /// superior (con el selector apagado da `None`, medido en la fase 0).
    pub generic: G,
    /// El de pantallas, con el selector apagado.
    pub screen: S,
}

/// Quién elige, según el sistema y lo que deja crear su capturador.
pub(crate) fn choose_screen(os: Os, wayland: bool, probes: Probes<impl FnOnce() -> bool, impl FnOnce() -> bool>) -> Option<ScreenChooser> {
    match os {
        Os::Linux if wayland => Some(ScreenChooser::System),
        Os::Linux => Some(ScreenChooser::App),
        Os::Windows => (probes.screen)().then_some(ScreenChooser::App),
        // El selector de Apple antes que nada: con él no se pide «Grabación
        // de pantalla», y en macOS 15 no vuelve el aviso de cada mes.
        Os::MacOs if (probes.generic)() => Some(ScreenChooser::System),
        Os::MacOs => (probes.screen)().then_some(ScreenChooser::Main),
        Os::Other => None,
    }
}

fn can_create(options: DesktopCapturerOptions) -> bool {
    DesktopCapturer::new(options).is_some()
}

/// Quién elige en esta máquina. Habla con el sistema (la primera vez en
/// macOS, unos 150 ms): fuera del hilo de la interfaz.
pub(crate) fn chooser() -> Option<ScreenChooser> {
    let wayland = the_system_chooses(std::env::var("XDG_SESSION_TYPE").ok().as_deref(), std::env::var("WAYLAND_DISPLAY").ok().as_deref());
    let probes = Probes { generic: || system_picker_options().is_some_and(can_create), screen: || can_create(options(SourceKind::Screen)) };
    choose_screen(Os::current(), wayland, probes)
}

/// Qué hacer antes de capturar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScreenAccess {
    Proceed,
    /// Lanzar el aviso del sistema y no capturar: lo concedido vale al
    /// volver a abrir la app.
    AskAndRefuse,
}

/// El permiso de «Grabación de pantalla» sólo cuenta en macOS y sin el
/// selector de Apple: con él elige la persona, y preguntar a TCC sería
/// preguntar dos veces. Fuera de macOS no se le pregunta a nadie.
pub(crate) fn decide_screen(os: Os, chooser: ScreenChooser, preflight: impl FnOnce() -> bool) -> ScreenAccess {
    let needs_permission = os == Os::MacOs && chooser != ScreenChooser::System;
    if needs_permission && !preflight() {
        ScreenAccess::AskAndRefuse
    } else {
        ScreenAccess::Proceed
    }
}

/// Un «no» del capturador antes del primer fotograma. Con el selector de
/// Apple es la persona cerrándolo sin elegir (lo que da libwebrtc al cancelar
/// está **sin medir**: si da otra cosa, se queda en «nadie contestó» al
/// minuto); en Wayland y sin selector, el sistema negándola.
fn refusal(os: Os, chooser: ScreenChooser) -> VoiceError {
    match (os, chooser) {
        (Os::MacOs, ScreenChooser::System) => VoiceError::ShareCancelled,
        _ => VoiceError::ScreenDenied,
    }
}

/// Las dos listas, como se enseñan. Una ventana sin título fuera: en X11 se
/// listan también las de ayuda de cada programa, y nadie sabría cuál es.
fn arrange(screens: Vec<(u64, String)>, windows: Vec<(u64, String)>) -> ScreenSources {
    let as_source = |kind| move |(id, title): (u64, String)| ScreenSource { id: source_id(kind, id), title };
    ScreenSources {
        screens: screens.into_iter().map(as_source(SourceKind::Screen)).collect(),
        windows: windows.into_iter().filter(|(_, title)| !title.trim().is_empty()).map(as_source(SourceKind::Window)).collect(),
    }
}

/// Las opciones de una pantalla o una ventana concreta. En macOS, con el
/// selector de Apple apagado: libwebrtc lo trae encendido, y con él saldría
/// el diálogo aunque se pidiera una fuente.
fn options(kind: SourceKind) -> DesktopCapturerOptions {
    let mut options = DesktopCapturerOptions::new(match kind {
        SourceKind::Screen => DesktopCaptureSourceType::Screen,
        SourceKind::Window => DesktopCaptureSourceType::Window,
    });
    options.set_include_cursor(true);
    #[cfg(target_os = "macos")]
    options.set_sck_system_picker(false);
    options
}

/// El capturador genérico con el selector de Apple (pantalla **o**
/// ventana, elige la persona). Sólo en macOS.
#[cfg(target_os = "macos")]
fn system_picker_options() -> Option<DesktopCapturerOptions> {
    let mut options = DesktopCapturerOptions::new(DesktopCaptureSourceType::Generic);
    options.set_include_cursor(true);
    options.set_sck_system_picker(true);
    Some(options)
}

#[cfg(not(target_os = "macos"))]
fn system_picker_options() -> Option<DesktopCapturerOptions> {
    None
}

/// Con qué capturador se comparte: el selector de Apple, o la clase pedida
/// (sin fuente, la pantalla: en Wayland elige el portal, y en macOS 12 y 13
/// libwebrtc da la principal).
fn capturer_options(os: Os, chooser: ScreenChooser, requested: Option<(SourceKind, u64)>) -> Result<DesktopCapturerOptions, VoiceError> {
    match (os, chooser, requested) {
        (Os::MacOs, ScreenChooser::System, None) => system_picker_options().ok_or(VoiceError::NoScreenCapture),
        (_, _, requested) => Ok(options(requested.map_or(SourceKind::Screen, |(kind, _)| kind))),
    }
}

fn list(kind: SourceKind) -> Vec<(u64, String)> {
    DesktopCapturer::new(options(kind)).map(|capturer| capturer.get_source_list().iter().map(|s| (s.id(), s.title())).collect()).unwrap_or_default()
}

/// Lo que se puede compartir ahora. Habla con el servidor gráfico: unos
/// milisegundos.
pub(crate) fn sources(chooser: Option<ScreenChooser>) -> ScreenSources {
    sources_with(chooser, list)
}

/// Sólo se lista donde elige la app. Donde elige el sistema la lista traería
/// una entrada de relleno; y en macOS enumerar con ScreenCaptureKit puede
/// lanzar el aviso de TCC por su cuenta.
fn sources_with(chooser: Option<ScreenChooser>, list: impl Fn(SourceKind) -> Vec<(u64, String)>) -> ScreenSources {
    match chooser {
        Some(ScreenChooser::App) => arrange(list(SourceKind::Screen), list(SourceKind::Window)),
        Some(ScreenChooser::System | ScreenChooser::Main) | None => ScreenSources::default(),
    }
}

/// Lo que dio una vuelta del capturador, ya sin libwebrtc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shot {
    Frame,
    /// Todavía no: el sistema pregunta, o la ventana está minimizada.
    NotYet,
    /// No va a dar más: denegada, o la ventana se cerró.
    Refused,
}

/// Lo que se decide en cada vuelta, separado del capturador para probarlo
/// sin pantalla.
struct Watch {
    seen: bool,
    deadline: Instant,
    /// Lo que quiere decir un «no» antes del primer fotograma (`refusal`).
    refused: VoiceError,
}

impl Watch {
    fn new(deadline: Instant, refused: VoiceError) -> Self {
        Watch { seen: false, deadline, refused }
    }

    /// `None` mientras haya que seguir. Un «no» antes del primer fotograma es
    /// el sistema denegándola (o, con el selector de Apple, la persona
    /// cancelándolo); después, que la captura murió (la ventana se cerró): se
    /// dice, y quien publica la retira. En Tauri la interfaz no se enteraba y
    /// seguía diciendo «compartiendo».
    fn judge(&mut self, shot: Option<Shot>, now: Instant) -> Option<VoiceError> {
        match shot {
            Some(Shot::Frame) => {
                self.seen = true;
                None
            }
            Some(Shot::Refused) if self.seen => Some(VoiceError::ScreenFailed("la captura se cortó".into())),
            Some(Shot::Refused) => Some(self.refused.clone()),
            Some(Shot::NotYet) | None if !self.seen && now > self.deadline => Some(VoiceError::ShareUnanswered),
            Some(Shot::NotYet) | None => None,
        }
    }
}

/// Quién comparte ahora, para que pedirlo dos veces seguidas no lance dos
/// diálogos del sistema. Genérico en lo que guarda para probarlo sin hilos.
pub(crate) struct ShareSlot<H> {
    next: u64,
    current: Option<ShareEntry<H>>,
}

struct ShareEntry<H> {
    ticket: u64,
    live: bool,
    handle: Option<H>,
}

impl<H> Default for ShareSlot<H> {
    fn default() -> Self {
        ShareSlot { next: 0, current: None }
    }
}

impl<H> ShareSlot<H> {
    /// Empieza a pedir una fuente. Con otra todavía arrancando, no: el
    /// primer diálogo sigue abierto. Con otra ya compartiéndose, la suelta
    /// (cambiar de fuente).
    pub(crate) fn begin(&mut self) -> Result<u64, VoiceError> {
        if self.current.as_ref().is_some_and(|entry| !entry.live) {
            return Err(VoiceError::SharePending);
        }
        self.next += 1;
        self.current = Some(ShareEntry { ticket: self.next, live: false, handle: None });
        Ok(self.next)
    }

    /// Guarda la captura de ese turno. Si mientras tanto se paró, se la
    /// devuelve para que quien llama la suelte.
    pub(crate) fn attach(&mut self, ticket: u64, handle: H) -> Result<(), H> {
        match &mut self.current {
            Some(entry) if entry.ticket == ticket => {
                entry.handle = Some(handle);
                Ok(())
            }
            _ => Err(handle),
        }
    }

    /// Ese turno ya se ve, o falló (y se suelta).
    pub(crate) fn settle(&mut self, ticket: u64, live: bool) {
        if self.current.as_ref().is_some_and(|entry| entry.ticket == ticket) {
            if live {
                self.current.as_mut().unwrap().live = true;
            } else {
                self.current = None;
            }
        }
    }

    pub(crate) fn stop(&mut self) {
        self.current = None;
    }
}

/// Comparte la fuente pedida (`None`: la que elija el sistema, o la
/// principal) en su hilo.
pub(crate) fn start(handle: Handle, chooser: ScreenChooser, requested: Option<(SourceKind, u64)>, publishing: Publishing) -> Result<(Capture, Started), VoiceError> {
    publish::spawn_capture("pantalla", handle, publishing, move |outlet, stop| capture(chooser, requested, outlet, stop, &SystemPermission))
}

/// Antes de crear ningún capturador, el permiso: sin él, macOS entrega
/// fotogramas sólo del fondo de escritorio, o ninguno, y el aviso de TCC no
/// diría nada de reabrir cac. Lo que se le pidió al sistema queda en el
/// diario.
fn may_capture(os: Os, chooser: ScreenChooser, permission: &dyn ScreenPermission) -> Result<(), VoiceError> {
    match decide_screen(os, chooser, || permission.preflight()) {
        ScreenAccess::Proceed => Ok(()),
        ScreenAccess::AskAndRefuse => {
            log::warn!("pantalla: macOS no da permiso de grabación de pantalla; se pide y hay que volver a abrir cac");
            permission.request();
            Err(VoiceError::ScreenPermission)
        }
    }
}

fn capture(chooser: ScreenChooser, requested: Option<(SourceKind, u64)>, mut outlet: Outlet<NativeVideoSource>, stop: &AtomicBool, permission: &dyn ScreenPermission) {
    let os = Os::current();
    if let Err(error) = may_capture(os, chooser, permission) {
        return outlet.fail(error);
    }
    // Antes de crear el capturador: GIO se queda con el contexto que esté
    // puesto en el momento de la llamada.
    let glib = GlibContext::fresh_one();
    let options = match capturer_options(os, chooser, requested) {
        Ok(options) => options,
        Err(error) => return outlet.fail(error),
    };
    let Some(mut capturer) = DesktopCapturer::new(options) else { return outlet.fail(VoiceError::NoScreenCapture) };
    let source = match requested {
        None => None,
        // Nunca otra en su lugar: compartir una ventana que no elegiste es
        // justo lo que no puede pasar.
        Some((_, id)) => match capturer.get_source_list().into_iter().find(|s| s.id() == id) {
            Some(source) => Some(source),
            None => return outlet.fail(VoiceError::ScreenFailed("esa pantalla o ventana ya no está".into())),
        },
    };
    let (sent, received) = std::sync::mpsc::channel();
    capturer.start_capture(source, move |result| {
        let _ = sent.send(match result {
            Ok(frame) => to_i420(&frame).ok_or(Shot::NotYet),
            Err(CaptureError::Temporary) => Err(Shot::NotYet),
            Err(CaptureError::Permanent) => Err(Shot::Refused),
        });
    });
    let mut watch = Watch::new(Instant::now() + PORTAL_WAIT, refusal(os, chooser));
    let mut next = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        glib.pump();
        capturer.capture_frame();
        let shot = match received.try_iter().last() {
            Some(Ok(buffer)) => {
                if !outlet.deliver(&buffer) {
                    return;
                }
                Some(Shot::Frame)
            }
            Some(Err(shot)) => Some(shot),
            None => None,
        };
        if let Some(error) = watch.judge(shot, Instant::now()) {
            log::warn!("pantalla: {error}");
            return outlet.fail(error);
        }
        next += FRAME_EVERY;
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
}

/// BGRA del capturador → I420 con libyuv («ARGB» en libyuv es B, G, R, A en
/// memoria), con el `stride` de verdad. `None` si no cabe en lo que dice
/// medir.
fn to_i420(frame: &DesktopFrame) -> Option<I420Buffer> {
    let (width, height, stride) = (frame.width(), frame.height(), frame.stride());
    let data = frame.data();
    if width <= 0 || height <= 0 || (stride as usize) < width as usize * 4 || data.len() < stride as usize * height as usize {
        return None;
    }
    let mut buffer = I420Buffer::new(width as u32, height as u32);
    let (stride_y, stride_u, stride_v) = buffer.strides();
    let (y, u, v) = buffer.data_mut();
    yuv_helper::argb_to_i420(data, stride, y, stride_y, u, stride_u, v, stride_v, width, height);
    Some(buffer)
}

/// Un contexto de GLib **propio** para el hilo que habla con el portal: GIO
/// entrega sus respuestas al contexto por defecto del hilo que llamó, y sólo
/// si alguien lo itera. Sin él, el diálogo salía y la captura contestaba
/// «todavía no» para siempre. Y no la característica `glib-main-loop` de
/// LiveKit, que itera el contexto global desde un hilo suelto (ver
/// `app/src-tauri/Cargo.toml`). En X11 no hace nada, pero no estorba.
#[cfg(target_os = "linux")]
struct GlibContext(*mut std::ffi::c_void);

#[cfg(target_os = "linux")]
extern "C" {
    fn g_main_context_new() -> *mut std::ffi::c_void;
    fn g_main_context_push_thread_default(context: *mut std::ffi::c_void);
    fn g_main_context_pop_thread_default(context: *mut std::ffi::c_void);
    fn g_main_context_iteration(context: *mut std::ffi::c_void, may_block: i32) -> i32;
    fn g_main_context_unref(context: *mut std::ffi::c_void);
}

#[cfg(target_os = "linux")]
impl GlibContext {
    fn fresh_one() -> Self {
        // SAFETY: un contexto recién creado, empujado en este hilo y soltado
        // en `drop` en el mismo hilo.
        unsafe {
            let context = g_main_context_new();
            g_main_context_push_thread_default(context);
            Self(context)
        }
    }

    /// Despacha lo pendiente sin bloquear, con tope.
    fn pump(&self) {
        // SAFETY: el contexto es de este hilo y sigue vivo.
        unsafe {
            for _ in 0..64 {
                if g_main_context_iteration(self.0, 0) == 0 {
                    break;
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for GlibContext {
    fn drop(&mut self) {
        // SAFETY: el mismo hilo que lo empujó en `fresh_one`.
        unsafe {
            g_main_context_pop_thread_default(self.0);
            g_main_context_unref(self.0);
        }
    }
}

/// Sin GLib (Windows, macOS) no hay portal que iterar: el mismo contexto, vacío,
/// para que `capture()` no cambie.
#[cfg(not(target_os = "linux"))]
struct GlibContext;

#[cfg(not(target_os = "linux"))]
impl GlibContext {
    fn fresh_one() -> Self {
        Self
    }

    fn pump(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(list: &[(u64, &str)]) -> Vec<(u64, String)> {
        list.iter().map(|(id, title)| (*id, title.to_string())).collect()
    }

    /// Pantallas y ventanas van cada una en su grupo, con un id que dice cuál
    /// es; las ventanas sin título no salen.
    ///
    /// Roturas que atrapa: mezclar los dos grupos; un id sin el tipo (una
    /// ventana se buscaría entre las pantallas); enseñar las ventanas de
    /// ayuda sin nombre.
    #[test]
    fn screens_and_windows_are_listed_apart() {
        let listed = arrange(entries(&[(0, "")]), entries(&[(41, "Firefox"), (42, " "), (43, "Terminal")]));
        assert_eq!(listed.screens, [ScreenSource { id: "screen:0".into(), title: String::new() }]);
        let windows: Vec<(&str, &str)> = listed.windows.iter().map(|w| (w.id.as_str(), w.title.as_str())).collect();
        assert_eq!(windows, [("window:41", "Firefox"), ("window:43", "Terminal")]);
        assert_eq!(parse_source_id("window:41"), Some((SourceKind::Window, 41)));
        assert_eq!(parse_source_id("screen:0"), Some((SourceKind::Screen, 0)));
        assert_eq!(parse_source_id("41"), None);
        assert_eq!(parse_source_id("tab:1"), None);
    }

    fn boom() -> bool {
        panic!("no debía preguntar a ese capturador")
    }

    fn probes(generic: bool, screen: bool) -> Probes<impl FnOnce() -> bool, impl FnOnce() -> bool> {
        Probes { generic: move || generic, screen: move || screen }
    }

    /// Quién elige, por sistema. Linux no pregunta a ningún capturador (los
    /// dos hacen `panic` si se les llama); Windows lo da según pueda crear el
    /// de pantalla, sin preguntar por el genérico (no existe allí); macOS
    /// prefiere el selector de Apple y, sin él (12 y 13), comparte la
    /// pantalla principal.
    ///
    /// Roturas que atrapa: Wayland con el selector de la app (preguntaría
    /// dos veces); X11 con el del sistema; Windows encendido sin que el
    /// capturador se cree, o apagado cuando sí; macOS 14 sin su selector
    /// (pediría «Grabación de pantalla» sin hacer falta), o 12–13 con el
    /// selector de la app (macOS no le lista pantallas) o apagado; un sistema
    /// sin capturadores que ofrezca el botón.
    #[test]
    fn who_chooses_the_screen_on_each_system() {
        assert_eq!(choose_screen(Os::Linux, false, Probes { generic: boom, screen: boom }), Some(ScreenChooser::App));
        assert_eq!(choose_screen(Os::Linux, true, Probes { generic: boom, screen: boom }), Some(ScreenChooser::System));
        assert_eq!(choose_screen(Os::Windows, false, Probes { generic: boom, screen: || true }), Some(ScreenChooser::App));
        assert_eq!(choose_screen(Os::Windows, false, Probes { generic: boom, screen: || false }), None);
        assert_eq!(choose_screen(Os::MacOs, false, Probes { generic: || true, screen: boom }), Some(ScreenChooser::System), "macOS 14+");
        assert_eq!(choose_screen(Os::MacOs, false, probes(false, true)), Some(ScreenChooser::Main), "macOS 12–13");
        assert_eq!(choose_screen(Os::MacOs, false, probes(false, false)), None);
        assert_eq!(choose_screen(Os::Other, false, probes(true, true)), None);
    }

    /// Sólo se lista donde elige la app; donde elige el sistema, o se
    /// comparte la principal, no se le pide al capturador ni la lista.
    ///
    /// Roturas que atrapa: enumerar en macOS (puede lanzar el aviso de TCC
    /// por su cuenta, antes de comprobar el permiso), o enseñar un selector
    /// de la app con la entrada de relleno del portal.
    #[test]
    fn only_the_app_chooser_lists() {
        let listed = sources_with(Some(ScreenChooser::App), |kind| match kind {
            SourceKind::Screen => entries(&[(1, "")]),
            SourceKind::Window => entries(&[(7, "Notas")]),
        });
        assert_eq!((listed.screens.len(), listed.windows.len()), (1, 1));
        let never = |_: SourceKind| -> Vec<(u64, String)> { panic!("listó donde no elige la app") };
        for chooser in [Some(ScreenChooser::System), Some(ScreenChooser::Main), None] {
            assert_eq!(sources_with(chooser, never), ScreenSources::default(), "{chooser:?}");
        }
    }

    /// El permiso de «Grabación de pantalla» se mira sólo en macOS sin el
    /// selector de Apple, y sin él no se captura.
    ///
    /// Roturas que atrapa: preguntar a TCC con el selector de Apple
    /// (preguntaría dos veces, y es lo que el selector evita); capturar sin
    /// el permiso en macOS 12–13; mirarlo en Linux o Windows, que no lo
    /// tienen.
    #[test]
    fn the_screen_recording_permission_counts_only_without_apples_picker() {
        assert_eq!(decide_screen(Os::MacOs, ScreenChooser::System, boom), ScreenAccess::Proceed);
        assert_eq!(decide_screen(Os::MacOs, ScreenChooser::Main, || true), ScreenAccess::Proceed);
        assert_eq!(decide_screen(Os::MacOs, ScreenChooser::Main, || false), ScreenAccess::AskAndRefuse);
        assert_eq!(decide_screen(Os::MacOs, ScreenChooser::App, || false), ScreenAccess::AskAndRefuse);
        for os in [Os::Linux, Os::Windows] {
            for chooser in [ScreenChooser::App, ScreenChooser::System, ScreenChooser::Main] {
                assert_eq!(decide_screen(os, chooser, boom), ScreenAccess::Proceed, "{os:?} {chooser:?}");
            }
        }
    }

    /// Sin el permiso se lanza el aviso del sistema **una** vez y se dice
    /// `ScreenPermission`; con él, ni se pregunta.
    ///
    /// Roturas que atrapa: negarse sin lanzar el aviso (la app no saldría
    /// en la lista de Ajustes para activarla); decirlo como `ScreenDenied`
    /// (el aviso no llevaría a los ajustes ni diría que hay que reabrir);
    /// pedirlo a quien ya lo tiene.
    #[test]
    fn without_the_permission_the_system_is_asked_once_and_sharing_refused() {
        let missing = FakeScreen::new(false);
        assert_eq!(may_capture(Os::MacOs, ScreenChooser::Main, &missing), Err(VoiceError::ScreenPermission));
        assert_eq!(missing.requested(), 1);
        let granted = FakeScreen::new(true);
        assert_eq!(may_capture(Os::MacOs, ScreenChooser::Main, &granted), Ok(()));
        assert_eq!(granted.requested(), 0);
        let picker = FakeScreen::new(false);
        assert_eq!(may_capture(Os::MacOs, ScreenChooser::System, &picker), Ok(()));
        assert_eq!(picker.requested(), 0, "con el selector de Apple no se pide");
    }

    /// Con el selector de Apple se comparte con el capturador genérico y sin
    /// fuente; en macOS 12–13 con el de pantallas y sin fuente (la
    /// principal); lo elegido en la app, con su clase.
    ///
    /// Roturas que atrapa: abrir el selector de Apple donde no lo hay (o no
    /// abrirlo en 14+); compartir una pantalla cuando se pidió una ventana.
    #[test]
    fn which_capturer_shares() {
        let picker = capturer_options(Os::MacOs, ScreenChooser::System, None);
        assert_eq!(picker.is_ok(), cfg!(target_os = "macos"), "el genérico con selector sólo existe en macOS");
        assert!(capturer_options(Os::MacOs, ScreenChooser::Main, None).is_ok());
        assert!(capturer_options(Os::Linux, ScreenChooser::System, None).is_ok(), "Wayland: el de pantallas, y elige el portal");
        assert!(capturer_options(Os::Windows, ScreenChooser::App, Some((SourceKind::Window, 3))).is_ok());
    }

    /// En Wayland elige el sistema.
    /// Rotura que atrapa: preguntar en la app y luego otra vez en el portal.
    #[test]
    fn on_wayland_the_system_chooses() {
        assert!(the_system_chooses(Some("wayland"), None));
        assert!(the_system_chooses(Some("tty"), Some("wayland-0")));
        assert!(!the_system_chooses(Some("x11"), Some("")));
        assert!(!the_system_chooses(None, None));
    }

    /// Un «no» antes del primer fotograma es una denegación; después, que la
    /// captura murió, y se dice. Sin respuesta al minuto, nadie contestó;
    /// pero con algo ya compartido, un «todavía no» (ventana minimizada) no
    /// corta nada.
    ///
    /// Roturas que atrapa: seguir «compartiendo» una ventana cerrada;
    /// llamarlo denegación cuando ya se veía; esperar para siempre al
    /// diálogo; cortar una ventana minimizada al minuto.
    #[test]
    fn what_each_turn_of_the_capturer_means() {
        let start = Instant::now();
        let late = start + PORTAL_WAIT + Duration::from_secs(1);
        let mut watch = Watch::new(start + PORTAL_WAIT, VoiceError::ScreenDenied);
        assert_eq!(watch.judge(Some(Shot::NotYet), start), None);
        assert_eq!(watch.judge(None, late), Some(VoiceError::ShareUnanswered));
        assert_eq!(Watch::new(start + PORTAL_WAIT, VoiceError::ScreenDenied).judge(Some(Shot::Refused), start), Some(VoiceError::ScreenDenied));

        let mut sharing = Watch::new(start + PORTAL_WAIT, VoiceError::ShareCancelled);
        assert_eq!(sharing.judge(Some(Shot::Frame), start), None);
        assert_eq!(sharing.judge(Some(Shot::NotYet), late), None, "minimizada no es muerta");
        assert_eq!(sharing.judge(None, late), None);
        assert_eq!(sharing.judge(Some(Shot::Refused), late).map(|e| e.label()), Some("voice-screen-thread-died"));
    }

    /// Un «no» antes del primer fotograma: con el selector de Apple es
    /// cancelar (sin aviso); en Wayland, en macOS sin selector y en el resto,
    /// el sistema negándola. Y después del primero, en todos, que se cortó.
    ///
    /// Roturas que atrapa: enseñar «denegado» a quien cerró el selector de
    /// Apple; tomar por cancelar una denegación del portal de Wayland o de
    /// TCC (se apagaría sin decir por qué); llamar «cancelar» a una ventana
    /// que se cerró a media llamada.
    #[test]
    fn closing_apples_picker_is_cancelling_not_a_denial() {
        let start = Instant::now();
        assert_eq!(refusal(Os::MacOs, ScreenChooser::System), VoiceError::ShareCancelled);
        for (os, chooser) in [(Os::Linux, ScreenChooser::System), (Os::MacOs, ScreenChooser::Main), (Os::MacOs, ScreenChooser::App), (Os::Linux, ScreenChooser::App), (Os::Windows, ScreenChooser::App)] {
            assert_eq!(refusal(os, chooser), VoiceError::ScreenDenied, "{os:?} {chooser:?}");
        }
        let mut picker = Watch::new(start + PORTAL_WAIT, refusal(Os::MacOs, ScreenChooser::System));
        assert_eq!(picker.judge(Some(Shot::Refused), start), Some(VoiceError::ShareCancelled));
        let mut sharing = Watch::new(start + PORTAL_WAIT, refusal(Os::MacOs, ScreenChooser::System));
        sharing.judge(Some(Shot::Frame), start);
        assert_eq!(sharing.judge(Some(Shot::Refused), start).map(|e| e.label()), Some("voice-screen-thread-died"));
    }

    struct FakeScreen {
        granted: bool,
        requested: std::sync::atomic::AtomicU32,
    }

    impl FakeScreen {
        fn new(granted: bool) -> Self {
            FakeScreen { granted, requested: Default::default() }
        }

        fn requested(&self) -> u32 {
            self.requested.load(Ordering::SeqCst)
        }
    }

    impl ScreenPermission for FakeScreen {
        fn preflight(&self) -> bool {
            self.granted
        }

        fn request(&self) {
            self.requested.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Pedir dos veces seguidas no lanza dos diálogos; parar mientras se
    /// pide suelta lo que llegue tarde; un fallo deja pedir otra vez; y con
    /// una ya compartiéndose se puede cambiar de fuente.
    ///
    /// Roturas que atrapa: dos diálogos del sistema a la vez; quedarse con
    /// una captura que llegó después de parar (o colarla en el turno
    /// siguiente); un fallo que bloquea compartir
    /// para siempre; no poder cambiar de ventana.
    #[test]
    fn sharing_twice_in_a_row_is_pending() {
        let mut slot: ShareSlot<&str> = ShareSlot::default();
        let first = slot.begin().unwrap();
        assert_eq!(slot.begin(), Err(VoiceError::SharePending));

        slot.stop();
        assert_eq!(slot.attach(first, "tarde"), Err("tarde"), "se paró mientras se pedía");
        let second = slot.begin().unwrap();
        assert_eq!(slot.attach(first, "tarde"), Err("tarde"), "ni en el turno siguiente");
        slot.attach(second, "pantalla").unwrap();
        slot.settle(second, false);
        let third = slot.begin().expect("un fallo deja pedir otra vez");
        slot.attach(third, "ventana").unwrap();
        slot.settle(first, false);
        assert_eq!(slot.begin(), Err(VoiceError::SharePending), "un turno viejo no suelta el de ahora");
        slot.settle(third, true);
        assert!(slot.begin().is_ok(), "compartiendo, se puede cambiar de fuente");
    }
}
