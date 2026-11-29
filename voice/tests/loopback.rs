//! Una llamada de verdad entre dos pares, sin micrófono ni altavoz
//! (command-and-control-586, fase 4).
//!
//! Las demás pruebas del motor no ven si WebRTC conecta, negocia y lleva audio
//! en cada sistema. Ésta sí: arranca `livekit-server --dev` en 127.0.0.1, mete
//! dos salas, A publica un tono de 440 Hz por `NativeAudioSource` y B lo busca
//! con Goertzel en el `NativeAudioStream` de la pista remota. Sin cpal: el
//! audio entra y sale por las mismas puertas que usa el motor, pero sin
//! dispositivos.
//!
//! A publica además una pista señuelo a 1000 Hz. Así «llega audio» no basta:
//! B tiene que oír la pista que pidió y en su frecuencia.
//!
//! Va con `#[ignore]` porque necesita el servidor. El CI lo baja (versión
//! exacta y suma comprobada) y la corre con `--ignored`:
//!
//! - `CAC_VOICE_SFU_URL`: dónde está el servidor (`ws://127.0.0.1:7880`).
//!   Obligatoria: corrida con `--ignored` y sin ella, la prueba **falla**, no se
//!   salta.
//! - `CAC_VOICE_LIVEKIT_SERVER`: la ruta del binario. Con ella la prueba lo
//!   arranca y lo para; sin ella, habla con uno que ya esté corriendo.

use std::f64::consts::PI;
use std::fs::File;
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use futures::StreamExt;
use livekit::options::TrackPublishOptions;
use livekit::track::{LocalAudioTrack, LocalTrack, RemoteTrack, TrackSource};
use livekit::webrtc::audio_source::native::NativeAudioSource;
use livekit::webrtc::audio_source::{AudioSourceOptions, RtcAudioSource};
use livekit::webrtc::audio_stream::native::NativeAudioStream;
use livekit::webrtc::prelude::AudioFrame;
use livekit::{Room, RoomEvent, RoomOptions};
use livekit_api::access_token::{AccessToken, VideoGrants};

const SAMPLE_RATE: u32 = 48_000;
const TONE_HZ: f64 = 440.0;
const DECOY_HZ: f64 = 1_000.0;
const TONE_TRACK: &str = "tone";
const DECOY_TRACK: &str = "decoy";
/// La pista que escucha B. Cambiarla por el señuelo tiene que poner la prueba
/// en rojo.
const LISTEN_TO: &str = TONE_TRACK;
/// Un tope de espera, no un cronómetro: la prueba acaba en cuanto oye el tono.
const DEADLINE: Duration = Duration::from_secs(10);
/// 100 ms: 44 ciclos de 440 Hz y 100 de 1000 Hz, los dos enteros.
const WINDOW: usize = (SAMPLE_RATE / 10) as usize;
/// Ventanas seguidas que tienen que pasar, para que una suelta no decida.
const WINDOWS_IN_A_ROW: usize = 3;
/// El tono sale a un cuarto de la escala; por debajo de esto es silencio.
const MIN_RMS: f64 = 1_000.0;
/// Qué parte de la energía tiene que estar en 440 Hz (un seno puro da 1).
const MIN_TONE_SHARE: f64 = 0.5;

/// Las claves de `livekit-server --dev`.
const DEV_KEY: &str = "devkey";
const DEV_SECRET: &str = "secret";
const ROOM: &str = "loopback";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "necesita livekit-server: el CI la corre con --ignored y CAC_VOICE_SFU_URL"]
async fn a_tone_published_by_one_peer_reaches_the_other() {
    let url = std::env::var("CAC_VOICE_SFU_URL").expect("CAC_VOICE_SFU_URL no está puesta: esta prueba no se salta, falla");
    let _server = std::env::var_os("CAC_VOICE_LIVEKIT_SERVER").map(|binary| Server::start(binary.into(), &url));

    let (a, _a_events) = Room::connect(&url, &token("a"), RoomOptions::default()).await.expect("A no conectó con el servidor");
    let tone = publish(&a, TONE_TRACK, TrackSource::Microphone, TONE_HZ).await;
    let decoy = publish(&a, DECOY_TRACK, TrackSource::Unknown, DECOY_HZ).await;

    let (b, mut b_events) = Room::connect(&url, &token("b"), RoomOptions::default()).await.expect("B no conectó con el servidor");
    let started = Instant::now();
    let deadline = tokio::time::Instant::from_std(started + DEADLINE);

    let track = loop {
        let event = tokio::time::timeout_at(deadline, b_events.recv())
            .await
            .unwrap_or_else(|_| panic!("B no se suscribió a «{LISTEN_TO}» en {DEADLINE:?}"))
            .expect("la sala de B se cerró antes de suscribirse");
        if let RoomEvent::TrackSubscribed { track: RemoteTrack::Audio(audio), publication, .. } = event {
            if publication.name() == LISTEN_TO {
                break audio;
            }
        }
    };
    println!("B suscrito a «{LISTEN_TO}» tras {} ms", started.elapsed().as_millis());

    let mut stream = NativeAudioStream::new(track.rtc_track(), SAMPLE_RATE as i32, 1);
    let mut window: Vec<f64> = Vec::with_capacity(WINDOW);
    let mut in_a_row = 0;
    let mut last = None;
    let heard = loop {
        let frame = match tokio::time::timeout_at(deadline, stream.next()).await {
            Ok(Some(frame)) => frame,
            Ok(None) => panic!("la pista de B se cerró sin oír el tono; lo último medido: {}", describe(last)),
            Err(_) => panic!("B no oyó {TONE_HZ} Hz en {DEADLINE:?}; lo último medido: {}", describe(last)),
        };
        let channels = frame.num_channels.max(1) as usize;
        for chunk in frame.data.chunks(channels) {
            window.push(chunk.iter().map(|&s| s as f64).sum::<f64>() / channels as f64);
            if window.len() < WINDOW {
                continue;
            }
            let measure = Measure::of(&window);
            window.clear();
            last = Some(measure);
            in_a_row = if measure.is_the_tone() { in_a_row + 1 } else { 0 };
        }
        if in_a_row >= WINDOWS_IN_A_ROW {
            break last.expect("hay medida si hay ventanas");
        }
    };
    println!("B oye el tono tras {} ms: {}", started.elapsed().as_millis(), describe(Some(heard)));

    tone.abort();
    decoy.abort();
    let _ = tokio::time::timeout(Duration::from_secs(5), b.close()).await;
    let _ = tokio::time::timeout(Duration::from_secs(5), a.close()).await;
}

fn token(identity: &str) -> String {
    AccessToken::with_api_key(DEV_KEY, DEV_SECRET)
        .with_identity(identity)
        .with_grants(VideoGrants { room_join: true, room: ROOM.to_owned(), ..Default::default() })
        .to_jwt()
        .expect("el pase se firma")
}

/// Publica una pista que suena a `hz` mientras viva la tarea que devuelve.
async fn publish(room: &Room, name: &str, source: TrackSource, hz: f64) -> tokio::task::JoinHandle<()> {
    // Cola de 100 ms: `capture_frame` espera cuando está llena, así que el
    // bucle va al ritmo del audio sin dormir.
    let audio = NativeAudioSource::new(AudioSourceOptions { echo_cancellation: false, noise_suppression: false, auto_gain_control: false }, SAMPLE_RATE, 1, 100);
    let track = LocalAudioTrack::create_audio_track(name, RtcAudioSource::Native(audio.clone()));
    room.local_participant()
        .publish_track(LocalTrack::Audio(track), TrackPublishOptions { source, ..Default::default() })
        .await
        .unwrap_or_else(|e| panic!("A no publicó «{name}»: {e}"));
    tokio::spawn(async move {
        let per_frame = (SAMPLE_RATE / 100) as usize;
        let mut n: u64 = 0;
        loop {
            let data: Vec<i16> = (0..per_frame)
                .map(|i| {
                    let t = (n + i as u64) as f64 / SAMPLE_RATE as f64;
                    ((2.0 * PI * hz * t).sin() * i16::MAX as f64 / 4.0) as i16
                })
                .collect();
            n += per_frame as u64;
            let frame = AudioFrame { data: data.into(), sample_rate: SAMPLE_RATE, num_channels: 1, samples_per_channel: per_frame as u32 };
            if audio.capture_frame(&frame).await.is_err() {
                return;
            }
        }
    })
}

#[derive(Debug, Clone, Copy)]
struct Measure {
    rms: f64,
    tone_share: f64,
    decoy_share: f64,
}

impl Measure {
    fn of(window: &[f64]) -> Measure {
        let energy: f64 = window.iter().map(|s| s * s).sum();
        let rms = (energy / window.len() as f64).sqrt();
        Measure { rms, tone_share: share(window, energy, TONE_HZ), decoy_share: share(window, energy, DECOY_HZ) }
    }

    fn is_the_tone(&self) -> bool {
        self.rms >= MIN_RMS && self.tone_share >= MIN_TONE_SHARE && self.tone_share > 10.0 * self.decoy_share
    }
}

fn describe(measure: Option<Measure>) -> String {
    match measure {
        None => "nada (no llegó ni una ventana)".to_owned(),
        Some(m) => format!("rms {:.0}, energía en {TONE_HZ} Hz {:.1} %, en {DECOY_HZ} Hz {:.1} %", m.rms, m.tone_share * 100.0, m.decoy_share * 100.0),
    }
}

/// La parte de la energía de la ventana que cae en `hz` (Goertzel). Un seno
/// puro de esa frecuencia, con ciclos enteros en la ventana, da 1.
fn share(window: &[f64], energy: f64, hz: f64) -> f64 {
    if energy == 0.0 {
        return 0.0;
    }
    let coeff = 2.0 * (2.0 * PI * hz / SAMPLE_RATE as f64).cos();
    let (mut s1, mut s2) = (0.0, 0.0);
    for &x in window {
        let s0 = x + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    let power = s1 * s1 + s2 * s2 - coeff * s1 * s2;
    2.0 * power / (window.len() as f64 * energy)
}

/// `livekit-server --dev`, vivo mientras viva esto.
struct Server {
    child: Child,
}

impl Server {
    fn start(binary: PathBuf, url: &str) -> Server {
        let address = url.trim_start_matches("ws://").trim_end_matches('/');
        // `--dev` escucha en 7880 y no tiene bandera para cambiarlo.
        assert_eq!(address, "127.0.0.1:7880", "con CAC_VOICE_LIVEKIT_SERVER, CAC_VOICE_SFU_URL tiene que ser ws://127.0.0.1:7880");
        let log = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("livekit-server.log");
        let out = File::create(&log).expect("el diario del servidor se crea");
        println!("livekit-server: {} (diario en {})", binary.display(), log.display());
        let child = Command::new(&binary)
            .args(["--dev", "--bind", "127.0.0.1", "--node-ip", "127.0.0.1"])
            .stdout(out.try_clone().expect("el diario se duplica"))
            .stderr(out)
            .stdin(Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("{} no arrancó: {e}", binary.display()));
        let mut server = Server { child };
        // Esperar a un proceso de fuera: no hay otra señal que preguntarle.
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = server.child.try_wait().expect("se puede preguntar por el servidor") {
                panic!("livekit-server salió con {status} antes de escuchar; mira {}", log.display());
            }
            if TcpStream::connect(address).is_ok() {
                return server;
            }
            assert!(Instant::now() < deadline, "livekit-server no escucha en {address} en 30 s; mira {}", log.display());
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// El detector, sin red: si mide mal, la llamada no prueba nada.
#[test]
fn the_detector_hears_440_and_nothing_else() {
    let sine = |hz: f64| -> Vec<f64> { (0..WINDOW).map(|n| (2.0 * PI * hz * n as f64 / SAMPLE_RATE as f64).sin() * 8_000.0).collect() };
    assert!(Measure::of(&sine(TONE_HZ)).is_the_tone(), "{:?}", Measure::of(&sine(TONE_HZ)));
    assert!(!Measure::of(&sine(DECOY_HZ)).is_the_tone(), "el señuelo pasa por el tono");
    let mixed: Vec<f64> = sine(TONE_HZ).iter().zip(sine(DECOY_HZ)).map(|(a, b)| a + b).collect();
    assert!(!Measure::of(&mixed).is_the_tone(), "una mezcla de 440 Hz y el señuelo al mismo nivel pasa por el tono");
    // Con el tono tres veces más fuerte pasa de la mitad de la energía (90 %
    // contra 10 %): sólo el cociente con el señuelo lo rechaza.
    let dominant: Vec<f64> = sine(TONE_HZ).iter().zip(sine(DECOY_HZ)).map(|(a, b)| a + b / 3.0).collect();
    let m = Measure::of(&dominant);
    assert!(m.tone_share >= MIN_TONE_SHARE && m.rms >= MIN_RMS, "la mezcla dominante tiene que pasar los otros umbrales: {m:?}");
    assert!(!m.is_the_tone(), "un tono con el señuelo colado (10 % de la energía) pasa por el tono: {m:?}");
    assert!(!Measure::of(&vec![0.0; WINDOW]).is_the_tone(), "el silencio pasa por el tono");
    let quiet: Vec<f64> = sine(TONE_HZ).iter().map(|s| s / 100.0).collect();
    assert!(!Measure::of(&quiet).is_the_tone(), "un tono por debajo del ruido pasa por el tono");
}
