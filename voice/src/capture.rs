//! El micrófono: de cpal a tramas de 10 ms, procesadas y publicadas.
//!
//! Portado de `start_capture` del spike y `start_capture_thread` de
//! `app/src-tauri/src/voice.rs`. Todo lo que allí eran globales (`MUTED`,
//! `NOISE_SUPPRESSION`, `PEAK_PERMILLE`, `PUBLISHING`…) vive en `MicState`,
//! uno por llamada.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, StreamTrait};
use livekit::webrtc::audio_source::native::NativeAudioSource;
use livekit::webrtc::native::apm::AudioProcessingModule;
use livekit::webrtc::prelude::AudioFrame;
use serde::Serialize;
use tokio::runtime::Handle;
use tokio::sync::mpsc;

use crate::devices::{self, DeviceKind};
use crate::dsp::{drain_frames, interleaved_to_mono, peak_permille, resample, Phase, VoiceActivity, CHANNELS, SAMPLES_PER_FRAME, SAMPLE_RATE};
use crate::error::VoiceError;
use crate::events::{EngineEvent, EventSink};
use crate::mixer::Mixer;
use crate::permission::{self, MediaKind, MediaPermission, SystemPermission};

/// Lo que se tarda como mucho en abrir un dispositivo de audio. Abrirlo puede
/// colgarse (Windows reenumerando); sin plazo, `join` no volvía nunca.
pub(crate) const OPEN_TIMEOUT: Duration = Duration::from_secs(15);

/// Con qué formato quedó abierto el micrófono: la primera pregunta de
/// cualquier «no se me oye».
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputFormat {
    pub device: String,
    pub rate_hz: u32,
    pub channels: u16,
    pub sample_format: String,
    /// Si el dispositivo ya va a 48 kHz. Si no, se remuestrea (bien), pero es
    /// lo primero que mirar si la voz suena rara.
    pub matches_rate: bool,
}

/// El estado del micrófono de una llamada.
pub(crate) struct MicState {
    /// Lo que se publica son ceros (silenciado o ensordecido). La fase del
    /// remuestreo sigue corriendo.
    pub(crate) silent: AtomicBool,
    pub(crate) noise_suppression: AtomicBool,
    /// El pico de la última trama enviada, en tanto por mil.
    pub(crate) peak: AtomicU32,
    /// Cuántos bucles de publicación hay vivos. Un contador y no un booleano:
    /// al cambiar de micrófono conviven el viejo y el nuevo un instante, y el
    /// viejo al morir apagaba el «publicando» del nuevo.
    pub(crate) publishers: AtomicU32,
    pub(crate) frames_published: AtomicU64,
    pub(crate) last_error: Mutex<Option<String>>,
    pub(crate) input_format: Mutex<Option<InputFormat>>,
}

impl MicState {
    pub(crate) fn new(noise_suppression: bool) -> Self {
        MicState {
            // Hasta que se pida abrirlo: ver `Engine::join`.
            silent: AtomicBool::new(true),
            noise_suppression: AtomicBool::new(noise_suppression),
            peak: AtomicU32::new(0),
            publishers: AtomicU32::new(0),
            frames_published: AtomicU64::new(0),
            last_error: Mutex::new(None),
            input_format: Mutex::new(None),
        }
    }
}

/// Lo que necesita una captura. Se clona para cada una: cambiar de micrófono
/// levanta otra sobre la misma fuente publicada.
#[derive(Clone)]
pub(crate) struct CaptureCtx {
    pub(crate) source: NativeAudioSource,
    pub(crate) mic: Arc<MicState>,
    /// De donde sale la referencia del eco: lo que suena en **esta** llamada.
    pub(crate) mixer: Arc<Mixer>,
    pub(crate) sink: EventSink,
    pub(crate) handle: Handle,
}

/// Lo que se espera, como mucho, a que un hilo de audio suelte su
/// dispositivo al colgar. Soltar un flujo de WASAPI es parar el hilo de cpal
/// y esperarlo (`join`): normalmente milisegundos. Si se cuelga, se sale
/// igual y se apunta.
pub(crate) const RELEASE_TIMEOUT: Duration = Duration::from_secs(2);

/// Un hilo que mantiene vivo un flujo de cpal (que no es `Send`) hasta que se
/// suelta esto. La forma honesta de guardar un flujo en algo compartido.
///
/// Soltarlo sólo avisa al hilo; `release` además espera a que el flujo se
/// haya soltado. Colgar tiene que esperar: sin eso, volver a entrar abría el
/// micrófono con el viejo todavía abierto (command-and-control-591).
pub(crate) struct ThreadGuard {
    stop: Option<std::sync::mpsc::Sender<()>>,
    released: std::sync::mpsc::Receiver<()>,
}

/// La otra mitad, la del hilo: guarda el flujo hasta que le dicen que pare,
/// lo suelta y lo cuenta. Si el hilo acaba sin llegar a guardar nada (no
/// abrió), soltar esto también cuenta como suelto.
pub(crate) struct Holder {
    stop: std::sync::mpsc::Receiver<()>,
    released: std::sync::mpsc::Sender<()>,
}

pub(crate) fn guard_pair() -> (ThreadGuard, Holder) {
    let (stop_tx, stop_rx) = std::sync::mpsc::channel();
    let (released_tx, released_rx) = std::sync::mpsc::channel();
    (ThreadGuard { stop: Some(stop_tx), released: released_rx }, Holder { stop: stop_rx, released: released_tx })
}

impl Holder {
    /// Bloquea hasta que se suelta (o se libera) su `ThreadGuard`.
    pub(crate) fn hold<T>(self, resource: T) {
        let _ = self.stop.recv();
        drop(resource);
        let _ = self.released.send(());
    }
}

impl ThreadGuard {
    /// Para el hilo y espera a que suelte el dispositivo, como mucho `limit`.
    /// `false` si no lo soltó a tiempo.
    pub(crate) fn release(mut self, limit: Duration) -> bool {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        !matches!(self.released.recv_timeout(limit), Err(std::sync::mpsc::RecvTimeoutError::Timeout))
    }
}

impl Drop for ThreadGuard {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

/// Suelta los dispositivos de una llamada y espera, cada uno con su tope.
/// Bloquea: desde código async, en `spawn_blocking`.
pub(crate) fn release_all(guards: Vec<(&'static str, ThreadGuard)>, limit: Duration) {
    for (what, guard) in guards {
        if guard.release(limit) {
            log::info!("{what}: soltado");
        } else {
            log::warn!("{what}: no se soltó en {} s; se sigue sin esperarlo", limit.as_secs());
        }
    }
}

/// Abre el micrófono (el elegido, o el del sistema) y empieza a publicar.
/// **Bloquea** hasta que abre o hasta `OPEN_TIMEOUT`: desde código async, en
/// `spawn_blocking`.
///
/// Sin probar: desenchufar el micrófono a media llamada (el flujo falla, se
/// apunta en `last_error` y la voz se para; el de Tauri tampoco lo recupera).
pub(crate) fn start(ctx: CaptureCtx, chosen: Option<String>) -> Result<ThreadGuard, VoiceError> {
    start_with(ctx, SystemPermission, move || {
        let host = cpal::default_host();
        // Lo primero que hace falta para un «no entra» remoto: qué ve el
        // sistema. Sólo nombres de dispositivo.
        let found = devices::list(chosen.as_deref(), None).inputs;
        log::info!("micro: el sistema ({:?}) ve {}: {:?}; elegido: {}", host.id(), found.len(), found.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), chosen.as_deref().unwrap_or("el del sistema"));
        devices::find(&host, DeviceKind::Input, chosen.as_deref())
    })
}

/// `start` con quien contesta por el permiso y quien encuentra el micrófono
/// aparte: las pruebas los cambian por un «no» del sistema o por «no hay
/// ninguno», que es lo que ve un PC sin micrófono.
///
/// El permiso se pregunta **en el hilo del micrófono**, antes de buscarlo:
/// así esperar el diálogo de macOS queda dentro de `OPEN_TIMEOUT`, y en
/// Windows ninguna llamada al sistema sale del hilo que abre el flujo.
pub(crate) fn start_with(ctx: CaptureCtx, permission: impl MediaPermission, find: impl FnOnce() -> Option<cpal::Device> + Send + 'static) -> Result<ThreadGuard, VoiceError> {
    let (guard, holder) = guard_pair();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), VoiceError>>();
    std::thread::Builder::new()
        .name("cac-voice-mic".into())
        .spawn(move || {
            if let Err(denied) = permission::ensure(&permission, MediaKind::Audio) {
                let _ = ready_tx.send(Err(denied));
                return;
            }
            let Some(device) = find() else {
                log::warn!("micro: no hay ninguno que abrir");
                let _ = ready_tx.send(Err(VoiceError::NoMic));
                return;
            };
            let (frames_tx, frames_rx) = mpsc::unbounded_channel::<Vec<i16>>();
            let opened = open_retrying(|| open_input(&device, &ctx.mic, frames_tx.clone()), || std::thread::sleep(BUSY_PAUSE));
            // Sólo el flujo puede tener `frames_tx`: el bucle de publicar
            // acaba cuando se suelta.
            drop(frames_tx);
            let stream = match opened {
                Ok(stream) => stream,
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            // El procesado y la publicación, en el runtime: `capture_frame` es
            // asíncrono. Acaba sola cuando este flujo se suelta (se cierra
            // `frames_tx`).
            ctx.handle.spawn(publish(ctx.clone(), frames_rx));
            let _ = ready_tx.send(Ok(()));
            holder.hold(stream);
        })
        .map_err(|e| VoiceError::MicOpen(format!("no se pudo lanzar el hilo del micrófono: {e}")))?;
    match ready_rx.recv_timeout(OPEN_TIMEOUT) {
        Ok(Ok(())) => Ok(guard),
        Ok(Err(e)) => Err(e),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            log::warn!("micro: quince segundos sin abrir el dispositivo, se abandona");
            Err(VoiceError::MicTimeout)
        }
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(VoiceError::MicThreadDied),
    }
}

/// Lo que se espera antes del segundo intento cuando el micrófono está
/// ocupado. Al colgar y volver a entrar, el sistema puede tardar un momento
/// en darlo por suelto.
const BUSY_PAUSE: Duration = Duration::from_millis(700);

/// Abre; si el micrófono está ocupado, espera (`pause`) y lo intenta **una**
/// vez más. Ningún otro fallo se reintenta: un permiso negado o un
/// dispositivo roto no cambian por esperar.
pub(crate) fn open_retrying<T>(mut open: impl FnMut() -> Result<T, VoiceError>, pause: impl FnOnce()) -> Result<T, VoiceError> {
    match open() {
        Err(VoiceError::MicBusy(text)) => {
            log::warn!("micro: ocupado ({text}); se reintenta una vez");
            pause();
            open()
        }
        other => other,
    }
}

/// El texto de un fallo de cpal para el diario, con su clase: el `Display`
/// de cpal sólo da el mensaje del sistema, y la clase (`DeviceBusy`…) es lo
/// que dice qué pasó.
pub(crate) fn cpal_text(e: &cpal::Error) -> String {
    format!("{:?}: {e}", e.kind())
}

/// Un intento de abrir el micrófono y arrancarlo.
fn open_input(device: &cpal::Device, mic: &Arc<MicState>, frames_tx: mpsc::UnboundedSender<Vec<i16>>) -> Result<cpal::Stream, VoiceError> {
    let config = device.default_input_config().map_err(|e| permission::open_failure(format!("el micrófono no dice su formato: {}", cpal_text(&e))))?;
    let input_rate = config.sample_rate();
    let input_channels = config.channels() as usize;
    let format = InputFormat {
        device: device.to_string(),
        rate_hz: input_rate,
        channels: config.channels(),
        sample_format: format!("{:?}", config.sample_format()),
        matches_rate: input_rate == SAMPLE_RATE,
    };
    log::info!("micro: «{}» a {} Hz, {} canal(es), {}", format.device, format.rate_hz, format.channels, format.sample_format);
    *mic.input_format.lock().unwrap() = Some(format);

    // Muestras ya a 48 kHz: una trama de `SAMPLES_PER_FRAME` son siempre
    // 10 ms, venga el dispositivo al ritmo que venga.
    let mut accumulator: Vec<i16> = Vec::with_capacity(SAMPLES_PER_FRAME * 2);
    let mut phase = Phase::default();
    let step = input_rate as f32 / SAMPLE_RATE as f32;
    let (mic, mic_for_errors) = (mic.clone(), mic.clone());
    let stream = device
        .build_input_stream(
            config.config(),
            move |samples: &[f32], _: &cpal::InputCallbackInfo| {
                let silent = mic.silent.load(Ordering::Relaxed);
                resample(&interleaved_to_mono(samples, input_channels), step, &mut phase, silent, &mut accumulator);
                for frame in drain_frames(&mut accumulator) {
                    let _ = frames_tx.send(frame);
                }
            },
            move |e| {
                let text = cpal_text(&e);
                log::warn!("micro: el flujo de captura falló: {text}");
                *mic_for_errors.last_error.lock().unwrap() = Some(text);
            },
            None,
        )
        .map_err(|e| permission::open_failure(format!("no se pudo abrir «{device}»: {}", cpal_text(&e))))?;
    stream.play().map_err(|e| permission::open_failure(format!("no se pudo arrancar «{device}»: {}", cpal_text(&e))))?;
    Ok(stream)
}

/// Procesa cada trama, la mide y la publica.
async fn publish(ctx: CaptureCtx, mut frames: mpsc::UnboundedReceiver<Vec<i16>>) {
    let mut processor = Processor::default();
    let mut activity = VoiceActivity::default();
    let mut warned = false;
    ctx.mic.publishers.fetch_add(1, Ordering::Relaxed);
    while let Some(mut frame) = frames.recv().await {
        // Primero el procesado y todo lo demás detrás: el medidor y «estás
        // hablando» miran lo que de verdad se manda. Medido antes, el
        // ventilador encendía el aro de hablar.
        let on = ctx.mic.noise_suppression.load(Ordering::Relaxed);
        if let Err(e) = processor.process_frame(on, &mut frame, ctx.mixer.take_reference()) {
            if !warned {
                log::warn!("micro: trama sin procesar: {e}");
                warned = true;
            }
        }
        ctx.mic.peak.store(peak_permille(&frame), Ordering::Relaxed);
        if let Some(speaking) = activity.update(&frame, Instant::now()) {
            (ctx.sink)(EngineEvent::SelfSpeaking { speaking });
        }
        let rtc_frame = AudioFrame { data: frame.into(), sample_rate: SAMPLE_RATE, num_channels: CHANNELS, samples_per_channel: SAMPLES_PER_FRAME as u32 };
        // Un rechazo del SDK no puede pasar en silencio: era el fallo
        // «micrófono abierto, nadie te oye» de la v1.6.5x.
        if let Err(e) = ctx.source.capture_frame(&rtc_frame).await {
            log::warn!("micro: el SDK rechazó una trama y se deja de publicar: {e}");
            *ctx.mic.last_error.lock().unwrap() = Some(e.to_string());
            break;
        }
        ctx.mic.frames_published.fetch_add(1, Ordering::Relaxed);
    }
    ctx.mic.publishers.fetch_sub(1, Ordering::Relaxed);
}

/// El procesado de la voz que WebRTC no hace por nosotros.
///
/// Con una fuente nativa (`capture_frame`) las opciones de
/// `AudioSourceOptions` **no se aplican**: las tramas van directas a los
/// sumideros. El procesado de verdad es éste: cancelación de eco (con lo que
/// suena como referencia), paso alto y supresión de ruido, y **sin control de
/// ganancia**, que con el cancelador encendido volvía a subir el ruido que el
/// supresor acababa de bajar (medido en voice.rs, `processing_tests`).
///
/// Apagado (música, un instrumento) no toca nada, eco incluido.
#[derive(Default)]
pub(crate) struct Processor {
    apm: Option<AudioProcessingModule>,
}

impl Processor {
    /// Procesa una trama en su sitio, después de darle al cancelador lo que
    /// sonó desde la anterior. Apagado suelta el módulo: al volver empieza
    /// limpio.
    ///
    /// `process_stream` **hace panic** si la longitud no es múltiplo de 10 ms:
    /// se comprueba antes, y una trama que no cuadra se devuelve sin tocar.
    pub(crate) fn process_frame(&mut self, on: bool, frame: &mut [i16], reference: Vec<Vec<i16>>) -> Result<(), String> {
        if !on {
            self.apm = None;
            return Ok(());
        }
        if frame.is_empty() || !frame.len().is_multiple_of(SAMPLES_PER_FRAME) {
            return Err(format!("trama de {} muestras, no múltiplo de 10 ms", frame.len()));
        }
        // (eco, ganancia, paso alto, ruido).
        let apm = self.apm.get_or_insert_with(|| AudioProcessingModule::new(true, false, true, true));
        for mut played in reference {
            apm.process_reverse_stream(&mut played, SAMPLE_RATE as i32, CHANNELS as i32).map_err(|e| e.to_string())?;
        }
        apm.process_stream(frame, SAMPLE_RATE as i32, CHANNELS as i32).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Una trama que no es de 10 ms no llega al módulo (que haría panic y se
    /// llevaría la captura): vuelve como error y sin tocar.
    #[test]
    fn a_frame_that_is_not_10ms_is_refused_not_a_panic() {
        let mut processor = Processor::default();
        let mut odd = vec![1_000i16; SAMPLES_PER_FRAME - 1];
        assert!(processor.process_frame(true, &mut odd, Vec::new()).is_err());
        assert!(odd.iter().all(|&s| s == 1_000));
        let mut good = vec![0i16; SAMPLES_PER_FRAME];
        assert!(processor.process_frame(true, &mut good, vec![vec![0; SAMPLES_PER_FRAME]]).is_ok());
    }

    /// Un micrófono ocupado se intenta otra vez tras la pausa, una sola; los
    /// demás fallos no se reintentan. La pausa es de mentira: se cuenta, no
    /// se cronometra.
    ///
    /// Roturas que atrapa: no reintentar (el «otra app lo está usando» justo
    /// al volver a entrar); reintentar sin la pausa; reintentar un permiso
    /// negado o un dispositivo roto; reintentar sin fin.
    #[test]
    fn only_a_busy_microphone_is_tried_again_once_after_a_pause() {
        let attempt = |answers: Vec<Result<u8, VoiceError>>| {
            let (mut answers, mut tries, mut pauses) = (answers.into_iter(), 0, 0);
            let result = open_retrying(
                || {
                    tries += 1;
                    answers.next().expect("un intento de más")
                },
                || pauses += 1,
            );
            (result, tries, pauses)
        };
        let busy = || Err(VoiceError::MicBusy("DeviceBusy".into()));
        assert_eq!(attempt(vec![busy(), Ok(7)]), (Ok(7), 2, 1), "ocupado y luego libre");
        assert_eq!(attempt(vec![busy(), busy(), Ok(7)]), (busy(), 2, 1), "más de un reintento");
        assert_eq!(attempt(vec![Ok(7)]), (Ok(7), 1, 0));
        for other in [VoiceError::MicDenied, VoiceError::MicOpen("DeviceNotAvailable".into()), VoiceError::NoMic] {
            assert_eq!(attempt(vec![Err(other.clone()), Ok(7)]), (Err(other.clone()), 1, 0), "{other} no cambia por esperar");
        }
    }

    /// Un PC sin micrófono contesta «no hay micrófono» enseguida, sin
    /// colgarse ni reventar: es la etiqueta con la que se entra a escuchar.
    ///
    /// Roturas que atrapa: tratar «no hay ninguno» como un fallo al abrir (el
    /// aviso diría otra cosa) o esperar los quince segundos del plazo.
    #[test]
    fn a_machine_without_a_microphone_says_so_at_once() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let ctx = ctx(&runtime);
        let started = Instant::now();
        // Con el permiso ya dado: el de verdad, en un runner de macOS,
        // sacaría un diálogo que nadie contesta.
        let granted = crate::permission::tests::Fake::new(crate::permission::MediaStatus::Authorized, false);
        let result = start_with(ctx, granted, || None);
        assert!(matches!(result, Err(VoiceError::NoMic)), "sin micrófono no dijo «no hay micrófono»");
        assert!(started.elapsed() < Duration::from_secs(5), "esperó al plazo para decir que no hay");
    }

    /// Con el permiso negado no se busca ni se abre el micrófono, y se dice
    /// enseguida; sin decidir, se pregunta primero y la respuesta manda.
    ///
    /// Roturas que atrapa: abrir el micrófono con el permiso negado (en macOS
    /// se publicaría silencio «con micrófono»); abrirlo sin esperar al
    /// diálogo; contestar con otra etiqueta, que no lleva a los ajustes.
    #[test]
    fn a_denied_microphone_is_never_opened() {
        use crate::permission::{tests::Fake, MediaStatus};
        use std::sync::atomic::AtomicU32;
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        for (status, grant, asks) in [(MediaStatus::Denied, true, 0), (MediaStatus::Restricted, true, 0), (MediaStatus::NotDetermined, false, 1)] {
            let fake = Fake::new(status, grant);
            let asked = fake.counter();
            let looked = Arc::new(AtomicU32::new(0));
            let seen = looked.clone();
            let started = Instant::now();
            let result = start_with(ctx(&runtime), fake, move || {
                seen.fetch_add(1, Ordering::SeqCst);
                None
            });
            assert!(matches!(result, Err(VoiceError::MicDenied)), "{status:?}: {result:?}", result = result.as_ref().err());
            assert_eq!(looked.load(Ordering::SeqCst), 0, "{status:?}: buscó el micrófono sin permiso");
            assert_eq!(asked.load(Ordering::SeqCst), asks, "{status:?}");
            assert!(started.elapsed() < Duration::from_secs(5), "{status:?}: esperó al plazo para decir que no");
        }
        // Con un sí se sigue: aquí no hay micrófono que abrir.
        let fake = Fake::new(MediaStatus::NotDetermined, true);
        let asked = fake.counter();
        let result = start_with(ctx(&runtime), fake, || None);
        assert!(matches!(result, Err(VoiceError::NoMic)), "con el sí no fue a abrirlo");
        assert_eq!(asked.load(Ordering::SeqCst), 1);
    }

    fn ctx(runtime: &tokio::runtime::Runtime) -> CaptureCtx {
        let source = NativeAudioSource::new(livekit::webrtc::audio_source::AudioSourceOptions { echo_cancellation: false, noise_suppression: false, auto_gain_control: false }, SAMPLE_RATE, CHANNELS, 1_000);
        CaptureCtx { source, mic: Arc::new(MicState::new(true)), mixer: Arc::new(Mixer::default()), sink: Arc::new(|_| {}), handle: runtime.handle().clone() }
    }

    /// Apagado no toca nada: para mandar música tal cual.
    #[test]
    fn off_leaves_the_sound_untouched() {
        let mut processor = Processor::default();
        let original: Vec<i16> = (0..SAMPLES_PER_FRAME).map(|i| ((i as f32 * 0.3).sin() * 9_000.0) as i16).collect();
        let mut frame = original.clone();
        processor.process_frame(false, &mut frame, vec![original.clone()]).unwrap();
        assert_eq!(frame, original);
    }
}
