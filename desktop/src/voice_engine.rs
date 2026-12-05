//! El motor de voz de esta app: `cac-voice` (LiveKit) puesto detrás del rasgo
//! que el core define (`cac_core::VoiceEngine`).
//!
//! Aquí no se decide nada. El core dice cuándo entrar, salir, silenciar o
//! ensordecer; esto se lo pasa al motor y le devuelve lo que cuenta la sala.
//! Ensordecer: el core manda también «micrófono cerrado», y por eso al quitar
//! la sordera el micrófono sigue cerrado aunque el motor, solo, lo dejaría
//! como estaba (`Call::set_deaf`).
//!
//! Publicar cámara y pantalla: el core lo pide sin esperar (`set_camera`,
//! `share_screen`), y aquí se espera al motor; un fallo vuelve al core como
//! `VoiceEvent::VideoFailed`, y lo que sí sale lo cuenta el propio motor con
//! su `Video`.
//!
//! Los fotogramas de vídeo tampoco pasan por el core: `LiveVoice` es también
//! el `voice_video::Feeds` de la app, y la sala los toma de la llamada viva.
//!
//! Los tres sistemas lo ponen (command-and-control-586); la cámara y la
//! pantalla las publica donde `Engine::capabilities()` dice que se puede.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::Poll;

use cac_core::{Core, ScreenSource, ScreenSources, VideoSource, VoiceEngine, VoiceEvent, VoiceFuture};
use cac_voice::{Call, EngineEvent, EventSink, VoiceError};
use tokio::sync::mpsc;

use crate::voice_video::{Feeds, Frame, Wake};

fn to_core_source(source: cac_voice::VideoSource) -> VideoSource {
    match source {
        cac_voice::VideoSource::Camera => VideoSource::Camera,
        cac_voice::VideoSource::Screen => VideoSource::Screen,
    }
}

fn to_engine_source(source: VideoSource) -> cac_voice::VideoSource {
    match source {
        VideoSource::Camera => cac_voice::VideoSource::Camera,
        VideoSource::Screen => cac_voice::VideoSource::Screen,
    }
}

/// Lo que cuenta el motor, en el idioma del core.
fn to_core(event: EngineEvent) -> VoiceEvent {
    match event {
        EngineEvent::Connected { identity } => VoiceEvent::Connected { identity },
        EngineEvent::Joined { identity, name } => VoiceEvent::Joined { identity, name },
        EngineEvent::Left { identity } => VoiceEvent::Left { identity },
        EngineEvent::Speaking { identities } => VoiceEvent::Speaking { identities },
        EngineEvent::SelfSpeaking { speaking } => VoiceEvent::SelfSpeaking { speaking },
        EngineEvent::Muted { identity, muted } => VoiceEvent::Muted { identity, muted },
        EngineEvent::Latency { ms } => VoiceEvent::Latency { ms },
        EngineEvent::Recording { active, id, by, since } => VoiceEvent::Recording { active, id, by, since },
        EngineEvent::Disconnected { reason } => VoiceEvent::Disconnected { reason },
        EngineEvent::Video { identity, source, enabled } => VoiceEvent::Video { identity, source: to_core_source(source), enabled },
        EngineEvent::VideoFailed { source, error } => VoiceEvent::VideoFailed { source: to_core_source(source), code: error },
        EngineEvent::MicUnavailable { error } => VoiceEvent::MicUnavailable { code: error },
    }
}

fn to_core_sources(sources: cac_voice::ScreenSources) -> ScreenSources {
    let convert = |list: Vec<cac_voice::ScreenSource>| list.into_iter().map(|source| ScreenSource { id: source.id, title: source.title }).collect();
    ScreenSources { screens: convert(sources.screens), windows: convert(sources.windows) }
}

/// Lo que se espera a cada dispositivo (y a la sala) al colgar porque se
/// cierra la app: lo justo para soltarlos, sin que cerrar se note colgado.
pub const EXIT_HANG_UP: std::time::Duration = std::time::Duration::from_secs(1);

/// Cuelga al cerrar la última ventana y al salir de la app.
///
/// En Windows y Linux GPUI sale solo al cerrar la última ventana; en macOS
/// la app sigue sin ventana, y la llamada seguiría con el micrófono abierto
/// sin nada que la enseñe. Salir no colgaba: el micrófono quedaba a merced
/// de que el proceso terminara, y uno que se quedaba colgado al salir seguía
/// con él (command-and-control-591).
pub fn hang_up_on_exit(hang_up: std::rc::Rc<dyn Fn()>, cx: &mut gpui_kit::App) {
    let on_close = hang_up.clone();
    cx.on_window_closed(move |cx, _| {
        if cx.windows().is_empty() {
            on_close();
        }
    })
    .detach();
    cx.on_app_quit(move |_| {
        hang_up();
        async {}
    })
    .detach();
}

/// Una orden de publicar, ya con su llamada dentro.
type Order = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Empieza cada orden en el orden en que llegó, sin esperar a que acabe la
/// anterior. Las dos cosas hacen falta: apagar mientras la cámara arranca
/// tiene que cancelar ese arranque (`Call::set_camera`), no esperar los 15 s
/// a que termine; y si «enciende» y «apaga» se lanzaran sueltas podrían
/// empezar al revés y dejarla encendida. Por eso cada una da aquí su primera
/// vuelta —donde `Call` aparta lo que había— y sólo después se suelta.
async fn run_in_order(mut orders: mpsc::UnboundedReceiver<Order>) {
    while let Some(mut order) = orders.recv().await {
        let first = std::future::poll_fn(|cx| Poll::Ready(order.as_mut().poll(cx))).await;
        if first.is_pending() {
            tokio::spawn(order);
        }
    }
}

/// La llamada en curso y por dónde se le mandan las órdenes de publicar.
#[derive(Clone)]
struct Live {
    call: Call,
    orders: mpsc::UnboundedSender<Order>,
}

/// El motor, para lo que no pasa por el core: elegir micrófono y altavoz.
pub struct Devices(pub cac_voice::Engine);

impl gpui_kit::Global for Devices {}

/// Lo que el motor puede publicar, medido en su propio hilo mientras arranca
/// la app: en Windows medir es crear un capturador de pantalla, y eso no va
/// en el hilo de GPUI (que es el de OLE y el de pintar). Se espera al
/// instalar la voz, y para entonces casi siempre ya acabó.
pub struct Measuring(Option<std::thread::JoinHandle<cac_voice::Capabilities>>);

/// Sin medida (el hilo no arrancó o reventó), nada que publicar además del
/// micrófono: mejor sin botón que con uno que falla.
const NOTHING: cac_voice::Capabilities = cac_voice::Capabilities { camera: false, screen: None };

impl Measuring {
    pub fn start(measure: impl FnOnce() -> cac_voice::Capabilities + Send + 'static) -> Self {
        let thread = std::thread::Builder::new().name("voz: capacidades".into()).spawn(measure);
        Measuring(thread.map_err(|e| log::warn!("voz: no arrancó el hilo que mide lo que se publica: {e}")).ok())
    }

    /// Pone `Publishable` sin esperar en el hilo de GPUI. Si ya terminó de
    /// medir (lo normal: arranca antes que GPUI), ya; si no —en macOS crear
    /// el primer capturador tarda unos 150 ms—, sin cámara ni pantalla hasta
    /// que acabe, y entonces lo pone y repinta.
    pub fn install(self, cx: &mut gpui_kit::App) {
        if self.is_done() {
            cx.set_global(crate::voice::Publishable::from(self.capabilities()));
            return;
        }
        cx.set_global(crate::voice::Publishable::from(NOTHING));
        let measured = cx.background_executor().spawn(async move { self.capabilities() });
        cx.spawn(async move |cx| {
            let capabilities = measured.await;
            cx.update(|cx| {
                cx.set_global(crate::voice::Publishable::from(capabilities));
                cx.refresh_windows();
            });
        })
        .detach();
    }

    /// Si ya no queda nada que esperar: medido, reventado o sin hilo.
    fn is_done(&self) -> bool {
        self.0.as_ref().is_none_or(std::thread::JoinHandle::is_finished)
    }

    pub fn capabilities(self) -> cac_voice::Capabilities {
        match self.0.map(std::thread::JoinHandle::join) {
            Some(Ok(capabilities)) => capabilities,
            Some(Err(_)) => {
                log::warn!("voz: medir lo que se publica reventó; sin cámara ni pantalla");
                NOTHING
            }
            None => NOTHING,
        }
    }
}

/// El motor de verdad, con la llamada en curso.
pub struct LiveVoice {
    engine: cac_voice::Engine,
    live: Arc<Mutex<Option<Live>>>,
    core: Core,
    /// A quién despertar cuando llega un fotograma; se le da a cada llamada.
    wake: Arc<Mutex<Option<Wake>>>,
}

impl LiveVoice {
    /// Con el motor que ya midió lo que puede publicar (`Measuring`): uno
    /// solo para toda la app.
    pub fn new(core: Core, engine: cac_voice::Engine) -> Self {
        LiveVoice { engine, live: Arc::default(), core, wake: Arc::default() }
    }

    /// El motor, para lo que no pasa por el core: los dispositivos.
    pub fn engine(&self) -> cac_voice::Engine {
        self.engine.clone()
    }

    /// Cuelga ya, sin pasar por el core ni esperar a ningún runtime: al
    /// cerrar la última ventana o salir de la app. Suelta el micrófono y el
    /// altavoz esperando cada uno como mucho `limit`, y le da a la sala otro
    /// tanto. **Bloquea**: es lo que hace que el proceso no se vaya (o se
    /// quede) con el micrófono abierto (command-and-control-591).
    pub fn hang_up_now(&self, limit: std::time::Duration) {
        let live = self.live.lock().expect("voice call lock").take();
        if let Some(live) = live {
            live.call.hang_up_blocking(limit);
        }
    }

    fn live(&self) -> Option<Live> {
        self.live.lock().expect("voice call lock").clone()
    }

    fn with_call(&self, act: impl FnOnce(&Call)) {
        if let Some(live) = self.live() {
            act(&live.call);
        }
    }

    /// Manda una orden de publicar a la llamada; si no sale, se lo dice al
    /// core, que devuelve el botón a como estaba.
    fn publish(&self, source: VideoSource, act: impl FnOnce(Call) -> Pin<Box<dyn Future<Output = Result<(), VoiceError>> + Send>>) {
        let Some(live) = self.live() else { return };
        let (core, attempt) = (self.core.clone(), act(live.call));
        let _ = live.orders.send(Box::pin(async move {
            if let Err(error) = attempt.await {
                core.voice().engine_event(VoiceEvent::VideoFailed { source, code: error.label().to_string() });
            }
        }));
    }
}

impl VoiceEngine for LiveVoice {
    fn join(&self, url: String, token: String, noise_suppression: bool) -> VoiceFuture<Result<String, String>> {
        let (engine, slot, core, wake) = (self.engine.clone(), self.live.clone(), self.core.clone(), self.wake.clone());
        Box::pin(async move {
            engine.set_noise_suppression(noise_suppression);
            // Se llama desde las tareas del motor: el core sólo apunta y
            // avisa, no bloquea.
            let sink: EventSink = Arc::new(move |event| core.voice().engine_event(to_core(event)));
            // Al diario, con su detalle (el motor ya le quitó el pase): la
            // etiqueta sola no dice por qué no abrió el micrófono de alguien.
            let call = engine.join(&url, &token, sink).await.map_err(|error| {
                log::warn!("voz: no se pudo entrar: {error}");
                error.label().to_string()
            })?;
            let identity = call.identity().to_string();
            log::info!("voz: dentro");
            if let Some(wake) = wake.lock().expect("voice wake lock").clone() {
                call.video().on_frame(wake);
            }
            let (orders, received) = mpsc::unbounded_channel();
            tokio::spawn(run_in_order(received));
            *slot.lock().expect("voice call lock") = Some(Live { call, orders });
            Ok(identity)
        })
    }

    fn leave(&self) -> VoiceFuture<()> {
        // Soltar `Live` cierra su cola de órdenes, y con ella su trabajador.
        let live = self.live.lock().expect("voice call lock").take();
        Box::pin(async move {
            if let Some(live) = live {
                live.call.leave().await;
            }
        })
    }

    fn set_mic(&self, on: bool) {
        self.with_call(|call| call.set_mic(on));
    }

    fn set_deaf(&self, on: bool) {
        self.with_call(|call| call.set_deaf(on));
    }

    fn set_noise_suppression(&self, on: bool) {
        self.engine.set_noise_suppression(on);
    }

    fn watch_video(&self, on: bool) {
        self.with_call(|call| call.video().set_watching(on));
    }

    fn set_camera(&self, on: bool) {
        self.publish(VideoSource::Camera, move |call| Box::pin(async move { call.set_camera(on).await }));
    }

    fn screen_sources(&self) -> ScreenSources {
        self.live().map(|live| to_core_sources(live.call.screen_sources())).unwrap_or_default()
    }

    fn share_screen(&self, source: Option<ScreenSource>) {
        let source = source.map(|source| cac_voice::ScreenSource { id: source.id, title: source.title });
        self.publish(VideoSource::Screen, move |call| Box::pin(async move { call.share(source).await }));
    }

    /// Por la cola, como compartir: parar antes de que la petición haya
    /// empezado no la pararía.
    fn stop_share(&self) {
        self.publish(VideoSource::Screen, |call| {
            Box::pin(async move {
                call.stop_share();
                Ok(())
            })
        });
    }

    fn audio_snapshot(&self) -> Option<cac_core::AudioSnapshot> {
        let level = self.live()?.call.mic_level();
        Some(cac_core::AudioSnapshot {
            publishing: level.publishing,
            frames_published: level.frames_published,
            peak_permille: level.peak_permille,
            last_capture_error: level.error,
            input: level.input.map(|input| cac_core::InputFormatSnapshot {
                device: input.device,
                rate_hz: input.rate_hz,
                channels: input.channels,
                sample_format: input.sample_format,
                matches_rate: input.matches_rate,
            }),
        })
    }
}

impl Feeds for LiveVoice {
    fn take(&self, identity: &str, source: VideoSource) -> Option<Frame> {
        let live = self.live()?;
        let frame = live.call.video().take(identity, to_engine_source(source))?;
        Some(Frame { width: frame.width, height: frame.height, bgra: frame.bgra })
    }

    fn set_target(&self, identity: &str, source: VideoSource, width: u32, height: u32) {
        self.with_call(|call| call.video().set_target(identity, to_engine_source(source), width, height));
    }

    fn on_frame(&self, wake: Wake) {
        *self.wake.lock().expect("voice wake lock") = Some(wake.clone());
        self.with_call(|call| call.video().on_frame(wake));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La voz es de los tres sistemas: `cac-voice` va en `[dependencies]` y
    /// ni `main.rs` ni `voice_settings.rs` la atan a Linux. Hasta el
    /// 29-nov-2026 estaba detrás de `cfg(target_os = "linux")` y en Windows
    /// «Entrar a voz» parpadeaba y volvía (command-and-control-585/586).
    ///
    /// Roturas que atrapa: devolver `cac-voice` a la sección de Linux; cualquier `cfg(` (también `cfg(unix)`) en los atributos de `mod voice_engine`, aunque vaya con otro debajo, o en todo el tramo de la voz de `main.rs`, su bloque `{ … }` incluido; `Publishable` con valores fijos en vez de lo que midió `Engine::capabilities()`, o medido con otro motor que el de la llamada; volver
    /// a atar a Linux el motor de `main.rs` o los ajustes de `voice_settings.rs`.
    #[test]
    fn voice_is_not_tied_to_linux() {
        let manifest = include_str!("../Cargo.toml");
        let in_dependencies = manifest
            .split("\n[")
            .find(|section| section.starts_with("dependencies]"))
            .is_some_and(|section| section.lines().any(|line| line.starts_with("cac-voice")));
        assert!(in_dependencies, "cac-voice tiene que estar en [dependencies], no en una sección por sistema");
        let sources = [
            ("main.rs", include_str!("main.rs")),
            ("voice_settings.rs", include_str!("voice_settings.rs")),
            ("voice_engine.rs", include_str!("voice_engine.rs")),
            ("voice.rs", include_str!("voice.rs")),
            ("voice_video.rs", include_str!("voice_video.rs")),
        ];
        for (name, source) in sources {
            for (number, line) in source.lines().enumerate() {
                // Sin blancos: `target_os="linux"` es el mismo cfg.
                let code: String = line.split("//").next().unwrap_or("").split_whitespace().collect();
                assert!(!code.contains("target_os=\"linux\""), "{name}:{}: la voz no va tras cfg(target_os = \"linux\")", number + 1);
            }
        }
        // Ningún `cfg(` (tampoco `cfg(unix)`) sobre el módulo del motor —en
        // ninguno de los atributos que lleve encima, seguidos— ni en todo el
        // tramo que instala la voz en `main.rs`: un `cfg` sobre su bloque
        // `{ … }` ata igual que sobre una línea, y así estaba atada antes.
        let code_of = |line: &str| -> String { line.split("//").next().unwrap_or("").split_whitespace().collect() };
        let main_lines: Vec<String> = include_str!("main.rs").lines().map(code_of).collect();
        let module = main_lines.iter().position(|code| code == "modvoice_engine;").expect("main.rs declara mod voice_engine");
        // Una línea en blanco no corta un atributo de lo que tiene debajo.
        for (number, code) in main_lines[..module].iter().enumerate().rev().take_while(|(_, code)| code.is_empty() || code.starts_with("#[") || code.starts_with("#![")) {
            assert!(!code.contains("cfg("), "main.rs:{}: mod voice_engine va tras un cfg(", number + 1);
        }
        let raw: Vec<&str> = include_str!("main.rs").lines().collect();
        let start = raw.iter().position(|line| line.contains("La voz, en los tres sistemas")).expect("main.rs marca el tramo de la voz");
        let end = start + raw[start..].iter().position(|line| line.contains("core.set_voice_engine(live)")).expect("el tramo de la voz acaba en set_voice_engine");
        assert!(main_lines[start..=end].iter().any(|code| code.contains("LiveVoice")), "el tramo de la voz ya no crea LiveVoice: la prueba miraría otra cosa");
        // Para el compilador los comentarios no cuentan: un `#[cfg(...)]` sobre
        // el comentario que abre el tramo cae sobre su bloque igual, y las
        // líneas en blanco tampoco.
        for (number, line) in raw[..start].iter().enumerate().rev().take_while(|(_, line)| {
            let line = line.trim_start();
            line.is_empty() || line.starts_with("#[") || line.starts_with("#![") || line.starts_with("//")
        }) {
            let code: String = line.split_whitespace().collect();
            assert!(!(code.starts_with("#[") || code.starts_with("#![")) || !code.contains("cfg("), "main.rs:{}: la voz no va tras ningún cfg(", number + 1);
        }
        for (number, code) in main_lines.iter().enumerate().take(end + 1).skip(start) {
            assert!(!code.contains("cfg("), "main.rs:{}: la voz no va tras ningún cfg(", number + 1);
        }
        // Y nada fuera del tramo crea otra voz que sí vaya atada.
        for (number, code) in main_lines.iter().enumerate() {
            if code.contains("LiveVoice") {
                assert!((start..=end).contains(&number), "main.rs:{}: LiveVoice fuera del tramo de la voz", number + 1);
            }
        }
        // El cableado pregunta al sistema qué se puede publicar, no pone valores fijos.
        let voice = include_str!("voice.rs").split_whitespace().collect::<String>();
        assert!(voice.contains("devices.0.capabilities()"), "publishable(cx) no le pregunta al motor");
        assert!(voice.contains("resolve_publishable(cx.try_global::<Publishable>().copied(),||{"), "publishable(cx) no resuelve con lo que dice el motor");
        let main = include_str!("main.rs").split_whitespace().collect::<String>();
        assert!(main.contains("measuring.install(cx);"), "main.rs no pone Publishable desde lo que midió el motor");
        assert!(main.contains("Measuring::start(move||{letcan=engine.capabilities();"), "main.rs no mide con el motor");
        assert!(main.contains("LiveVoice::new(core.clone(),engine)"), "la llamada no usa el motor que midió");
        assert_eq!(main.matches("Engine::new()").count(), 1, "main.rs crea más de un motor: se mediría uno y llamaría otro");
    }

    /// Medir lo que se publica no pasa en el hilo que lo pide (en la app, el
    /// de GPUI), y si reventara no se ofrece nada.
    ///
    /// Roturas que atrapa: medir en el acto, en el hilo de quien llama (en
    /// Windows, crear un capturador en el de la interfaz); ofrecer cámara o
    /// pantalla tras un fallo al medir.
    #[test]
    fn capabilities_are_measured_off_the_callers_thread() {
        let caller = std::thread::current().id();
        let measured_on = Arc::new(Mutex::new(None));
        let seen = measured_on.clone();
        let all = cac_voice::Capabilities { camera: true, screen: Some(cac_voice::ScreenChooser::App) };
        let measuring = Measuring::start(move || {
            *seen.lock().unwrap() = Some(std::thread::current().id());
            all
        });
        assert_eq!(measuring.capabilities(), all);
        let on = measured_on.lock().unwrap().expect("se midió");
        assert_ne!(on, caller, "se midió en el hilo de quien lo pide");

        assert_eq!(Measuring::start(|| panic!("medir reventó")).capabilities(), cac_voice::Capabilities { camera: false, screen: None });
    }

    /// Poner lo que se publica no espera en el hilo de GPUI a que acabe de
    /// medir: mientras, nada; al acabar, lo medido. Y si ya acabó, en el acto.
    ///
    /// Roturas que atrapa: el `join` en el hilo de la interfaz (en macOS,
    /// crear el capturador con el selector de Apple); quedarse sin cámara ni
    /// pantalla para siempre si medir tardó; ofrecerlas antes de saberlo.
    #[gpui_kit::test]
    fn publishing_what_was_measured_does_not_wait_on_the_ui_thread(cx: &mut gpui_kit::TestAppContext) {
        let all = cac_voice::Capabilities { camera: true, screen: Some(cac_voice::ScreenChooser::System) };
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let measuring = Measuring::start(move || {
            // Con tope: si alguien vuelve a esperar en el hilo de la
            // interfaz, la prueba sale en rojo en vez de colgarse.
            let _ = gate.recv_timeout(std::time::Duration::from_secs(5));
            all
        });
        cx.update(|cx| measuring.install(cx));
        let now = cx.update(|cx| *cx.global::<crate::voice::Publishable>());
        assert_eq!(now, crate::voice::Publishable::from(NOTHING), "sin medir todavía, nada que ofrecer");
        release.send(()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while cx.update(|cx| *cx.global::<crate::voice::Publishable>()) != crate::voice::Publishable::from(all) {
            assert!(std::time::Instant::now() < deadline, "lo medido no llegó a Publishable");
            cx.run_until_parked();
            std::thread::yield_now();
        }

        let done = Measuring::start(move || all);
        while !done.is_done() {
            std::thread::yield_now();
        }
        cx.update(|cx| {
            cx.remove_global::<crate::voice::Publishable>();
            done.install(cx);
            assert_eq!(*cx.global::<crate::voice::Publishable>(), crate::voice::Publishable::from(all), "ya medido, en el acto");
        });
    }

    /// Cada evento del motor llega al core como el mismo evento.
    /// Rotura que atrapa: cruzar dos (un silencio que se lee como que se fue).
    #[test]
    fn every_event_keeps_its_meaning() {
        let cases = [
            (EngineEvent::Connected { identity: "u1".into() }, VoiceEvent::Connected { identity: "u1".into() }),
            (EngineEvent::Joined { identity: "u2".into(), name: "Luis".into() }, VoiceEvent::Joined { identity: "u2".into(), name: "Luis".into() }),
            (EngineEvent::Left { identity: "u2".into() }, VoiceEvent::Left { identity: "u2".into() }),
            (EngineEvent::Speaking { identities: vec!["u2".into()] }, VoiceEvent::Speaking { identities: vec!["u2".into()] }),
            (EngineEvent::SelfSpeaking { speaking: true }, VoiceEvent::SelfSpeaking { speaking: true }),
            (EngineEvent::Muted { identity: "u2".into(), muted: true }, VoiceEvent::Muted { identity: "u2".into(), muted: true }),
            (EngineEvent::Latency { ms: 40 }, VoiceEvent::Latency { ms: 40 }),
            (
                EngineEvent::Recording { active: true, id: "r".into(), by: "u2".into(), since: "t".into() },
                VoiceEvent::Recording { active: true, id: "r".into(), by: "u2".into(), since: "t".into() },
            ),
            (EngineEvent::Disconnected { reason: "RoomDeleted".into() }, VoiceEvent::Disconnected { reason: "RoomDeleted".into() }),
            (
                EngineEvent::Video { identity: "u2".into(), source: cac_voice::VideoSource::Screen, enabled: true },
                VoiceEvent::Video { identity: "u2".into(), source: VideoSource::Screen, enabled: true },
            ),
            (
                EngineEvent::Video { identity: "u2".into(), source: cac_voice::VideoSource::Camera, enabled: false },
                VoiceEvent::Video { identity: "u2".into(), source: VideoSource::Camera, enabled: false },
            ),
            (
                EngineEvent::VideoFailed { source: cac_voice::VideoSource::Camera, error: "voice-camera-no-frames".into() },
                VoiceEvent::VideoFailed { source: VideoSource::Camera, code: "voice-camera-no-frames".into() },
            ),
            (EngineEvent::MicUnavailable { error: "voice-no-mic".into() }, VoiceEvent::MicUnavailable { code: "voice-no-mic".into() }),
        ];
        for (from, to) in cases {
            assert_eq!(to_core(from), to);
        }
    }

    /// Cerrar la última ventana cuelga, cerrar otra no, y salir de la app
    /// también cuelga.
    ///
    /// Roturas que atrapa: no colgar al cerrar la última ventana (en macOS
    /// la llamada seguiría sin ventana; en Windows dependía de que el proceso
    /// muriera); colgar al cerrar una ventana con otra abierta; no colgar al
    /// salir (el actualizador, Cmd-Q).
    #[gpui_kit::test]
    fn closing_the_last_window_or_quitting_hangs_up(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{AppContext, EmptyView, WindowOptions};
        use std::cell::Cell;
        use std::rc::Rc;
        let hung = Rc::new(Cell::new(0));
        let counter = hung.clone();
        cx.update(|cx| hang_up_on_exit(Rc::new(move || counter.set(counter.get() + 1)), cx));
        let open = |cx: &mut gpui_kit::TestAppContext| cx.update(|cx| cx.open_window(WindowOptions::default(), |_, cx| cx.new(|_| EmptyView)).expect("open test window"));
        let (first, second) = (open(cx), open(cx));
        cx.update_window(first.into(), |_, window, _| window.remove_window()).unwrap();
        cx.run_until_parked();
        assert_eq!(hung.get(), 0, "colgó con otra ventana abierta");
        cx.update_window(second.into(), |_, window, _| window.remove_window()).unwrap();
        cx.run_until_parked();
        assert_eq!(hung.get(), 1, "cerrar la última ventana no colgó");
        cx.quit();
        assert_eq!(hung.get(), 2, "salir de la app no colgó");
    }

    /// Una orden empieza después de la anterior aunque la anterior tarde en
    /// su primera vuelta, y sin esperar a que la anterior acabe.
    ///
    /// Roturas que atrapa: esperar cada orden entera (apagar la cámara
    /// esperaría a que termine de encenderse); soltarlas sin su primera
    /// vuelta (la de detrás puede empezar antes y la cámara queda encendida
    /// después de apagarla).
    #[test]
    fn orders_start_in_turn_without_waiting_for_each_other() {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let started = Arc::new(Mutex::new(Vec::new()));
        let (orders, received) = mpsc::unbounded_channel::<Order>();
        runtime.spawn(run_in_order(received));
        let (slow, quick) = (started.clone(), started.clone());
        // Como encender una cámara: su primera vuelta aparta lo que había y
        // lanza el hilo, y luego espera sin fin a que publique.
        orders
            .send(Box::pin(async move {
                std::thread::sleep(std::time::Duration::from_millis(50));
                slow.lock().unwrap().push("enciende");
                std::future::pending::<()>().await;
            }))
            .unwrap();
        orders.send(Box::pin(async move { quick.lock().unwrap().push("apaga") })).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while started.lock().unwrap().len() < 2 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(*started.lock().unwrap(), ["enciende", "apaga"]);
    }
}
