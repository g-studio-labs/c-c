//! `cac-voice`: el motor de voz de la app nativa de cac (command-and-control-427).
//!
//! Entra a una sala de LiveKit, publica el micrófono procesado (eco, paso
//! alto, ruido), mezcla a los demás en una sola salida —que es también la
//! referencia del cancelador de eco— y cuenta lo que pasa por un
//! `Fn(EngineEvent)`. Recibe el vídeo de los demás (cámara y pantalla) y lo
//! deja listo para pintar, y publica tu cámara y tu pantalla (o una
//! ventana) con su vista previa. Sin interfaz.
//!
//! ```ignore
//! let engine = Engine::new();
//! let call = engine.join(&url, &token, Arc::new(|event| println!("{event:?}"))).await?;
//! call.set_mic(false);
//! call.leave().await;
//! ```
//!
//! **Todo el estado vive en la instancia.** El spike y el motor de Tauri
//! usaban globales (`TRACKS`, `RENDER_REFERENCE`, `DEAFENED`…); aquí son de
//! `Engine` (lo que sobrevive a una llamada) o de `Call`. Lo guarda
//! `tests::no_global_state`.
//!
//! De dónde sale cada cosa: el audio, de `spikes/calls-native/src/call.rs`
//! (ya en LiveKit 0.12); silenciar, ensordecer, dispositivos, medidor, quién
//! habla, latencia y grabación, de `app/src-tauri/src/voice.rs` (en 0.8.3).

mod camera;
mod capture;
mod devices;
mod dsp;
mod engine;
mod error;
mod events;
mod mixer;
mod output;
mod permission;
mod publish;
mod recording;
mod release;
mod screen;
mod video;

pub use capture::InputFormat;
pub use devices::{Device, DeviceKind, Devices};
pub use engine::{Call, Engine, MicLevel};
pub use error::{JoinError, VoiceError};
pub use events::{EngineEvent, EventSink};
pub use recording::{recording_from_metadata, RecordingSignal};
pub use screen::{ScreenSource, ScreenSources};
pub use video::{FrameWake, VideoFeeds, VideoFrame, VideoSource};

/// Quién elige qué pantalla o ventana se comparte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenChooser {
    /// La app enseña su selector con `screen_sources()` y comparte la elegida.
    App,
    /// Elige el sistema (el portal de Wayland, o el selector de Apple en
    /// macOS 14 o superior): `screen_sources()` viene vacía y se comparte con
    /// `None`.
    System,
    /// No elige nadie: se comparte la pantalla principal (macOS 12 y 13, sin
    /// el selector de Apple, con el permiso de «Grabación de pantalla»).
    /// `screen_sources()` viene vacía y se comparte con `None`.
    Main,
}

/// Qué puede publicar el motor en este sistema además del micrófono, y se
/// mide en la máquina (`Engine::capabilities`), no se lee del sistema
/// operativo en la compilación. Que haya una webcam no es una capacidad: es
/// la lista de `Engine::devices()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    pub camera: bool,
    /// `None`: este sistema no puede compartir pantalla.
    pub screen: Option<ScreenChooser>,
}

#[cfg(test)]
mod tests {
    /// Quien pregunta es el motor de cada quien, no una función suelta: dos
    /// motores dan lo mismo y lo guardan en su instancia.
    ///
    /// Roturas que atrapa: volver a una función libre que lee el sistema en
    /// la compilación; una cámara encendida donde no hay backend, o apagada
    /// en Windows o macOS, que ya lo tienen.
    #[test]
    fn capabilities_are_asked_of_the_engine() {
        let engine = crate::Engine::new();
        let first = engine.capabilities();
        assert_eq!(first, engine.capabilities());
        assert_eq!(first.camera, cfg!(any(target_os = "linux", target_os = "windows", target_os = "macos")), "la cámara, en los tres");
    }

    /// Lo que el motor puede publicar se mide en la máquina: ni `cfg!` ni
    /// `cfg(` de sistema en lo que decide `Capabilities` (vive en
    /// `camera.rs` y `screen.rs`, que son quienes saben de su sistema).
    ///
    /// Roturas que atrapa: volver a `cfg!(target_os = …)` en `lib.rs` o en
    /// `Engine::capabilities`.
    #[test]
    fn capabilities_are_not_decided_by_the_compiler_in_lib_rs() {
        let code = include_str!("lib.rs").split("#[cfg(test)]").next().unwrap();
        assert!(!code.contains(concat!("cfg!(target", "_os")), "lib.rs decide por sistema en la compilación");
        let engine = include_str!("engine.rs");
        let body = engine.split("pub fn capabilities").nth(1).and_then(|rest| rest.split("pub fn devices").next()).unwrap();
        assert!(!body.contains(concat!("target", "_os")), "Engine::capabilities decide por sistema en la compilación");
    }

    /// Las fuentes del crate, para leerlas.
    const SOURCES: [(&str, &str); 14] = [
        ("lib.rs", include_str!("lib.rs")),
        ("camera.rs", include_str!("camera.rs")),
        ("publish.rs", include_str!("publish.rs")),
        ("capture.rs", include_str!("capture.rs")),
        ("devices.rs", include_str!("devices.rs")),
        ("dsp.rs", include_str!("dsp.rs")),
        ("engine.rs", include_str!("engine.rs")),
        ("error.rs", include_str!("error.rs")),
        ("events.rs", include_str!("events.rs")),
        ("mixer.rs", include_str!("mixer.rs")),
        ("output.rs", include_str!("output.rs")),
        ("recording.rs", include_str!("recording.rs")),
        ("screen.rs", include_str!("screen.rs")),
        ("video.rs", include_str!("video.rs")),
    ];

    /// Ni un global: ni `static` (las constantes sí), ni `thread_local!`, ni
    /// `LazyLock`/`OnceLock`. Con un global, dos `Engine` volverían a
    /// compartir pistas o referencia del eco sin que ninguna otra prueba lo
    /// notara si cada una usa un solo motor.
    #[test]
    fn no_global_state() {
        // Las palabras se arman por partes para que la prueba no se encuentre
        // a sí misma.
        let keyword = concat!("sta", "tic");
        let others = [concat!("thread", "_local!"), concat!("Lazy", "Lock"), concat!("Once", "Lock"), concat!("lazy", "_static")];
        for (file, source) in SOURCES {
            for (n, line) in source.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                // `'static` es un tiempo de vida, no un global: el apóstrofo
                // se queda pegado a la palabra.
                let mut words = code.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '\''));
                let global = words.any(|w| w == keyword) || others.iter().any(|o| code.contains(o));
                assert!(!global, "{file}:{}: estado global: {line}", n + 1);
            }
        }
    }
}
