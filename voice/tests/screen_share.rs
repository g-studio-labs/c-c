//! Compartir pantalla de punta a punta, sin personas (command-and-control-594,
//! fase 2).
//!
//! A es el motor de verdad (`Engine::join`, sin micrófono: entra a escuchar) y
//! comparte la primera pantalla que le da `Call::screen_sources()`; B es un
//! par suelto que espera la pista `ScreenShare` de A y exige fotogramas de más
//! de 0×0. Es lo que en Windows pasa por Windows Graphics Capture y en Linux
//! por X11 (en el CI, con `xvfb-run`).
//!
//! Va con `#[ignore]` y exige `CAC_VOICE_SCREEN_CI=1` además de las variables
//! de `loopback.rs`: necesita un escritorio, y corrida con `--ignored` sin
//! ellas, **falla**, no se salta.

use std::sync::Arc;
use std::time::{Duration, Instant};

use cac_voice::Engine;
use futures::StreamExt;
use livekit::track::{RemoteTrack, TrackSource};
use livekit::webrtc::video_stream::native::NativeVideoStream;
use livekit::{Room, RoomEvent, RoomOptions};

mod common;

const ROOM: &str = "screen-share";
/// La pista que espera B. Cambiarla por la cámara tiene que poner la prueba
/// en rojo.
const LISTEN_TO: TrackSource = TrackSource::Screenshare;
const DEADLINE: Duration = Duration::from_secs(15);

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "necesita livekit-server y un escritorio: el CI la corre con --ignored, CAC_VOICE_SFU_URL y CAC_VOICE_SCREEN_CI=1"]
async fn b_receives_the_screen_a_shares() {
    assert_eq!(
        std::env::var("CAC_VOICE_SCREEN_CI").as_deref(),
        Ok("1"),
        "CAC_VOICE_SCREEN_CI=1 no está puesta: esta prueba no se salta, falla"
    );
    let url = common::url();
    let _server = common::start_server(&url);

    let (b, mut b_events) = Room::connect(&url, &common::token(ROOM, "b"), RoomOptions::default()).await.expect("B no conectó con el servidor");

    let engine = Engine::new();
    let call = engine.join(&url, &common::token(ROOM, "a"), Arc::new(|event| println!("A: {event:?}"))).await.expect("A no entró a la sala");

    let sources = call.screen_sources();
    println!("pantallas: {:?}; ventanas: {}", sources.screens, sources.windows.len());
    let screen = sources.screens.first().cloned().expect("el sistema no da ni una pantalla para compartir");
    call.share(Some(screen)).await.expect("A no pudo compartir la pantalla");

    let started = Instant::now();
    let deadline = tokio::time::Instant::from_std(started + DEADLINE);
    let track = loop {
        let event = tokio::time::timeout_at(deadline, b_events.recv())
            .await
            .unwrap_or_else(|_| panic!("B no se suscribió a la pantalla de A en {DEADLINE:?}"))
            .expect("la sala de B se cerró antes de suscribirse");
        if let RoomEvent::TrackSubscribed { track: RemoteTrack::Video(video), publication, .. } = event {
            if publication.source() == LISTEN_TO {
                break video;
            }
        }
    };

    let mut stream = NativeVideoStream::new(track.rtc_track());
    let (width, height) = loop {
        let frame = tokio::time::timeout_at(deadline, stream.next())
            .await
            .unwrap_or_else(|_| panic!("B no recibió ni un fotograma de la pantalla en {DEADLINE:?}"))
            .expect("la pista de la pantalla se cerró sin fotogramas");
        let (width, height) = (frame.buffer.width(), frame.buffer.height());
        if width > 0 && height > 0 {
            break (width, height);
        }
    };
    println!("B recibe la pantalla: {width}×{height} tras {} ms", started.elapsed().as_millis());

    call.leave().await;
    let _ = tokio::time::timeout(Duration::from_secs(5), b.close()).await;
}
