//! Una llamada de verdad con vídeo entre dos pares, sin cámara ni pantalla
//! (command-and-control-594, fase 2).
//!
//! Lo mismo que `loopback.rs` hace con el audio: A publica por
//! `NativeVideoSource` una pista de 320×240 de un color plano conocido (I420
//! sintético) y B, suscrito por `NativeVideoStream`, tiene que recibir
//! fotogramas de ese tamaño y de ese color. A publica además un señuelo de
//! otro color: «llega vídeo» no basta, B tiene que ver la pista que pidió.
//!
//! Corre con `--ignored` y las mismas variables que `loopback.rs`.

use std::time::{Duration, Instant};

use futures::StreamExt;
use livekit::options::TrackPublishOptions;
use livekit::track::{LocalTrack, LocalVideoTrack, RemoteTrack, TrackSource};
use livekit::webrtc::prelude::{I420Buffer, VideoBuffer, VideoFrame, VideoResolution, VideoRotation};
use livekit::webrtc::video_source::native::NativeVideoSource;
use livekit::webrtc::video_source::RtcVideoSource;
use livekit::webrtc::video_stream::native::NativeVideoStream;
use livekit::{Room, RoomEvent, RoomOptions};

mod common;

const ROOM: &str = "video-loopback";
const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;
/// (Y, U, V) del color que se busca (un rojo) y del señuelo (un azul claro).
const TARGET: (u8, u8, u8) = (80, 90, 200);
const DECOY: (u8, u8, u8) = (170, 190, 80);
const TARGET_TRACK: &str = "target";
const DECOY_TRACK: &str = "decoy";
/// La pista que mira B. Cambiarla por el señuelo tiene que poner la prueba en
/// rojo.
const LISTEN_TO: &str = TARGET_TRACK;
/// Lo que el códec puede mover un plano plano.
const TOLERANCE: f64 = 14.0;
const DEADLINE: Duration = Duration::from_secs(10);
/// Fotogramas seguidos del color que tienen que pasar.
const FRAMES_IN_A_ROW: usize = 5;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "necesita livekit-server: el CI la corre con --ignored y CAC_VOICE_SFU_URL"]
async fn a_color_published_by_one_peer_reaches_the_other() {
    let url = common::url();
    let _server = common::start_server(&url);

    let (a, _a_events) = Room::connect(&url, &common::token(ROOM, "a"), RoomOptions::default()).await.expect("A no conectó con el servidor");
    let target = publish(&a, TARGET_TRACK, TARGET).await;
    let decoy = publish(&a, DECOY_TRACK, DECOY).await;

    let (b, mut b_events) = Room::connect(&url, &common::token(ROOM, "b"), RoomOptions::default()).await.expect("B no conectó con el servidor");
    let started = Instant::now();
    let deadline = tokio::time::Instant::from_std(started + DEADLINE);

    let track = loop {
        let event = tokio::time::timeout_at(deadline, b_events.recv())
            .await
            .unwrap_or_else(|_| panic!("B no se suscribió a «{LISTEN_TO}» en {DEADLINE:?}"))
            .expect("la sala de B se cerró antes de suscribirse");
        if let RoomEvent::TrackSubscribed { track: RemoteTrack::Video(video), publication, .. } = event {
            if publication.name() == LISTEN_TO {
                break video;
            }
        }
    };
    println!("B suscrito a «{LISTEN_TO}» tras {} ms", started.elapsed().as_millis());

    let mut stream = NativeVideoStream::new(track.rtc_track());
    let mut in_a_row = 0;
    let mut last = None;
    let seen = loop {
        let frame = match tokio::time::timeout_at(deadline, stream.next()).await {
            Ok(Some(frame)) => frame,
            Ok(None) => panic!("la pista de B se cerró sin ver el color; lo último medido: {}", describe(last)),
            Err(_) => panic!("B no vio el color {TARGET:?} en {DEADLINE:?}; lo último medido: {}", describe(last)),
        };
        let measure = Measure::of(&frame.buffer.to_i420());
        last = Some(measure);
        in_a_row = if measure.is(TARGET) { in_a_row + 1 } else { 0 };
        if in_a_row >= FRAMES_IN_A_ROW {
            break measure;
        }
    };
    println!("B ve el color tras {} ms: {}", started.elapsed().as_millis(), describe(Some(seen)));

    target.abort();
    decoy.abort();
    let _ = tokio::time::timeout(Duration::from_secs(5), b.close()).await;
    let _ = tokio::time::timeout(Duration::from_secs(5), a.close()).await;
}

/// Publica una pista de un color plano mientras viva la tarea que devuelve.
async fn publish(room: &Room, name: &str, color: (u8, u8, u8)) -> tokio::task::JoinHandle<()> {
    let source = NativeVideoSource::new(VideoResolution { width: WIDTH, height: HEIGHT }, false);
    let track = LocalVideoTrack::create_video_track(name, RtcVideoSource::Native(source.clone()));
    room.local_participant()
        .publish_track(LocalTrack::Video(track), TrackPublishOptions { source: TrackSource::Unknown, ..Default::default() })
        .await
        .unwrap_or_else(|e| panic!("A no publicó «{name}»: {e}"));
    tokio::spawn(async move {
        let buffer = solid(color);
        loop {
            let timestamp_us = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_micros() as i64).unwrap_or(0);
            source.capture_frame(&VideoFrame { rotation: VideoRotation::VideoRotation0, timestamp_us, frame_metadata: None, buffer: &buffer });
            tokio::time::sleep(Duration::from_millis(33)).await;
        }
    })
}

fn solid((y, u, v): (u8, u8, u8)) -> I420Buffer {
    let mut buffer = I420Buffer::new(WIDTH, HEIGHT);
    let (plane_y, plane_u, plane_v) = buffer.data_mut();
    plane_y.fill(y);
    plane_u.fill(u);
    plane_v.fill(v);
    buffer
}

#[derive(Debug, Clone, Copy)]
struct Measure {
    width: u32,
    height: u32,
    mean: (f64, f64, f64),
}

impl Measure {
    fn of(buffer: &I420Buffer) -> Measure {
        let (width, height) = (buffer.width(), buffer.height());
        let (stride_y, stride_u, stride_v) = buffer.strides();
        let (y, u, v) = buffer.data();
        let mean = |plane: &[u8], stride: u32, w: u32, h: u32| -> f64 {
            let mut sum = 0u64;
            for row in 0..h as usize {
                sum += plane[row * stride as usize..][..w as usize].iter().map(|&p| p as u64).sum::<u64>();
            }
            sum as f64 / (w as f64 * h as f64)
        };
        let (cw, ch) = (buffer.chroma_width(), buffer.chroma_height());
        Measure { width, height, mean: (mean(y, stride_y, width, height), mean(u, stride_u, cw, ch), mean(v, stride_v, cw, ch)) }
    }

    /// Del tamaño publicado y del color pedido, plano a plano.
    fn is(&self, (y, u, v): (u8, u8, u8)) -> bool {
        self.width == WIDTH
            && self.height == HEIGHT
            && (self.mean.0 - y as f64).abs() <= TOLERANCE
            && (self.mean.1 - u as f64).abs() <= TOLERANCE
            && (self.mean.2 - v as f64).abs() <= TOLERANCE
    }
}

fn describe(measure: Option<Measure>) -> String {
    match measure {
        None => "nada (no llegó ni un fotograma)".to_owned(),
        Some(m) => format!("{}×{}, Y/U/V medios {:.0}/{:.0}/{:.0}", m.width, m.height, m.mean.0, m.mean.1, m.mean.2),
    }
}

/// El detector, sin red: si mide mal, la llamada no prueba nada.
#[test]
fn the_detector_sees_the_target_color_and_nothing_else() {
    assert!(Measure::of(&solid(TARGET)).is(TARGET), "{:?}", Measure::of(&solid(TARGET)));
    assert!(!Measure::of(&solid(DECOY)).is(TARGET), "el señuelo pasa por el color");
    assert!(!Measure::of(&solid((16, 128, 128))).is(TARGET), "el negro pasa por el color");
    let small = I420Buffer::new(WIDTH / 2, HEIGHT / 2);
    assert!(!Measure::of(&small).is(TARGET), "un tamaño que no es el publicado pasa");
}
