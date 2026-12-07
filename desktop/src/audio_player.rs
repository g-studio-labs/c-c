//! Oír una grabación dentro de la app (command-and-control-661).
//!
//! Una grabación es un `.m4a` (sólo voces) o un `.mp4` (con la pantalla que se
//! compartió): AAC dentro de ISO/MP4. [`Source`] lo decodifica con symphonia
//! (Rust puro, sin bibliotecas del sistema) y [`AudioPlayer`] lo hace sonar por
//! `cpal`, la misma salida que los tonos de aviso. **El vídeo no se decodifica**:
//! de un `.mp4` se oye la pista de audio y la imagen se abre fuera.
//!
//! Qué hace falta para una frecuencia o un número de canales distinto al de la
//! salida (pasar a estéreo, cambiar la frecuencia) y cómo se lee una posición
//! lo decide el core (`cac_core::playback`).

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cac_core::playback::{to_stereo, Resampler};
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as DecodeError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Time;

/// Cuánto audio se tiene decodificado por delante, en segundos.
const AHEAD_SECONDS: usize = 1;

/// Lo que da la siguiente lectura de un fichero.
pub(crate) enum Chunk {
    /// Audio estéreo intercalado, a esta frecuencia.
    Audio { rate: u32 },
    End,
}

/// Un fichero de audio abierto, decodificado paquete a paquete.
pub(crate) struct Source {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    duration_ms: Option<u64>,
    scratch: Vec<f32>,
}

impl Source {
    pub(crate) fn open(path: &Path) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
        let stream = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(extension) = path.extension().and_then(|extension| extension.to_str()) {
            hint.with_extension(extension);
        }
        let format = symphonia::default::get_probe().probe(&hint, stream, FormatOptions::default(), MetadataOptions::default()).map_err(|error| error.to_string())?;
        let track = format.default_track(TrackType::Audio).ok_or("no audio track")?;
        let params = track.codec_params.as_ref().and_then(|params| params.audio()).ok_or("no audio codec parameters")?;
        let decoder = symphonia::default::get_codecs().make_audio_decoder(params, &AudioDecoderOptions::default()).map_err(|error| error.to_string())?;
        let duration_ms = track.duration.zip(track.time_base).and_then(|(duration, base)| base.calc_duration(duration)).map(|time| time.as_millis().max(0) as u64);
        let track_id = track.id;
        Ok(Self { format, decoder, track_id, duration_ms, scratch: Vec::new() })
    }

    /// Lo que dura, si el fichero lo dice.
    pub(crate) fn duration_ms(&self) -> Option<u64> {
        self.duration_ms
    }

    /// Decodifica hasta el siguiente paquete de la pista de audio y añade su
    /// audio, ya en estéreo, a `out`. Un paquete roto se salta.
    pub(crate) fn next(&mut self, out: &mut Vec<f32>) -> Chunk {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => return Chunk::End,
                Err(DecodeError::DecodeError(_)) => continue,
                Err(error) => {
                    log::debug!("la grabación se acabó leyendo: {error}");
                    return Chunk::End;
                }
            };
            if packet.track_id != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(buffer) => {
                    let (rate, channels) = (buffer.spec().rate(), buffer.spec().channels().count());
                    buffer.copy_to_vec_interleaved::<f32>(&mut self.scratch);
                    to_stereo(&self.scratch, channels, out);
                    return Chunk::Audio { rate };
                }
                Err(DecodeError::DecodeError(_)) | Err(DecodeError::IoError(_)) => continue,
                Err(error) => {
                    log::debug!("la grabación no se pudo decodificar: {error}");
                    return Chunk::End;
                }
            }
        }
    }

    /// Salta a ese milisegundo. Devuelve dónde quedó de verdad, o `None` si el
    /// fichero no se deja.
    pub(crate) fn seek(&mut self, ms: u64) -> Option<u64> {
        let time = Time::try_from_secs_f64(ms as f64 / 1000.)?;
        let reached = self.format.seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(self.track_id) }).ok()?;
        self.decoder.reset();
        let base = self.format.tracks().iter().find(|track| track.id == self.track_id)?.time_base?;
        base.calc_time(reached.actual_ts).map(|time| time.as_millis().max(0) as u64)
    }
}

/// Lo que se le pide al hilo del sonido.
enum Command {
    Play,
    Pause,
    Seek(u64),
}

/// Lo que el hilo le cuenta a la pantalla.
#[derive(Default)]
struct Shared {
    playing: AtomicBool,
    ended: AtomicBool,
    position_ms: AtomicU64,
}

/// Las muestras que el hilo de la salida de audio pide y el decodificador
/// pone, y cuántos cuadros han salido ya por el altavoz.
#[derive(Default)]
struct Queue {
    samples: Mutex<VecDeque<f32>>,
    played_frames: AtomicU64,
}

/// Una grabación sonando. Soltarla la para y libera la salida.
pub(crate) struct AudioPlayer {
    shared: Arc<Shared>,
    commands: Sender<Command>,
    duration_ms: u64,
}

impl AudioPlayer {
    /// Abre el fichero y la salida de audio. Empieza en pausa. `fallback_ms` es
    /// lo que dura según el servidor, por si el fichero no lo dice.
    pub(crate) fn open(path: &Path, fallback_ms: u64) -> Result<Self, String> {
        let source = Source::open(path)?;
        let duration_ms = source.duration_ms().filter(|ms| *ms > 0).unwrap_or(fallback_ms);
        let shared = Arc::new(Shared::default());
        let (commands, receiver) = channel();
        let (ready_sender, ready) = channel();
        let thread_shared = shared.clone();
        std::thread::Builder::new()
            .name("cac-playback".into())
            .spawn(move || run(source, thread_shared, receiver, ready_sender))
            .map_err(|error| error.to_string())?;
        ready.recv_timeout(Duration::from_secs(5)).map_err(|_| "the audio output did not answer".to_string())??;
        Ok(Self { shared, commands, duration_ms })
    }

    pub(crate) fn duration_ms(&self) -> u64 {
        self.duration_ms
    }

    pub(crate) fn position_ms(&self) -> u64 {
        self.shared.position_ms.load(Ordering::Relaxed).min(self.duration_ms.max(1))
    }

    pub(crate) fn is_playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    pub(crate) fn has_ended(&self) -> bool {
        self.shared.ended.load(Ordering::Relaxed)
    }

    /// Suena; si ya había llegado al final, desde el principio.
    pub(crate) fn play(&self) {
        if self.has_ended() {
            let _ = self.commands.send(Command::Seek(0));
        }
        self.shared.playing.store(true, Ordering::Relaxed);
        let _ = self.commands.send(Command::Play);
    }

    pub(crate) fn pause(&self) {
        self.shared.playing.store(false, Ordering::Relaxed);
        let _ = self.commands.send(Command::Pause);
    }

    pub(crate) fn seek(&self, ms: u64) {
        self.shared.position_ms.store(ms, Ordering::Relaxed);
        let _ = self.commands.send(Command::Seek(ms));
    }
}

/// El hilo del sonido: abre la salida, y mientras haya quien lo pida
/// decodifica por delante y lleva la cuenta de dónde va.
fn run(mut source: Source, shared: Arc<Shared>, commands: Receiver<Command>, ready: Sender<Result<(), String>>) {
    use cpal::traits::StreamTrait;

    let queue = Arc::new(Queue::default());
    let (stream, device_rate) = match open_output(queue.clone()) {
        Ok(output) => output,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let _ = ready.send(Ok(()));
    // Empieza en pausa: la salida no gasta nada hasta que se pide.
    let _ = stream.pause();

    let ahead_frames = device_rate as usize * AHEAD_SECONDS;
    let mut resampler: Option<(u32, Resampler)> = None;
    let (mut decoded, mut converted) = (Vec::new(), Vec::new());
    let mut base_ms = 0u64;
    let mut finished = false;
    loop {
        loop {
            match commands.try_recv() {
                Ok(Command::Play) => {
                    shared.ended.store(false, Ordering::Relaxed);
                    let _ = stream.play();
                }
                Ok(Command::Pause) => {
                    let _ = stream.pause();
                }
                Ok(Command::Seek(ms)) => {
                    let reached = source.seek(ms);
                    queue.samples.lock().expect("playback queue").clear();
                    queue.played_frames.store(0, Ordering::Relaxed);
                    if let Some((_, resampler)) = resampler.as_mut() {
                        resampler.reset();
                    }
                    base_ms = reached.unwrap_or(ms);
                    finished = false;
                    shared.ended.store(false, Ordering::Relaxed);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }

        let queued_frames = queue.samples.lock().expect("playback queue").len() / 2;
        if !finished && queued_frames < ahead_frames {
            decoded.clear();
            match source.next(&mut decoded) {
                Chunk::Audio { rate } => {
                    if resampler.as_ref().is_none_or(|(known, _)| *known != rate) {
                        resampler = Some((rate, Resampler::new(rate, device_rate)));
                    }
                    converted.clear();
                    if let Some((_, resampler)) = resampler.as_mut() {
                        resampler.process(&decoded, &mut converted);
                    }
                    queue.samples.lock().expect("playback queue").extend(converted.iter().copied());
                }
                Chunk::End => finished = true,
            }
        } else {
            std::thread::sleep(Duration::from_millis(15));
        }

        let played = queue.played_frames.load(Ordering::Relaxed);
        let position = base_ms + played * 1000 / device_rate.max(1) as u64;
        shared.position_ms.store(position, Ordering::Relaxed);
        if finished && queue.samples.lock().expect("playback queue").is_empty() && shared.playing.load(Ordering::Relaxed) {
            shared.playing.store(false, Ordering::Relaxed);
            shared.ended.store(true, Ordering::Relaxed);
            let _ = stream.pause();
        }
    }
}

/// La salida por defecto, leyendo de la cola. Devuelve la salida y su
/// frecuencia.
fn open_output(queue: Arc<Queue>) -> Result<(cpal::Stream, u32), String> {
    use cpal::traits::{DeviceTrait, HostTrait};
    use cpal::SampleFormat;

    let device = cpal::default_host().default_output_device().ok_or("no audio output")?;
    let supported = device.default_output_config().map_err(|error| error.to_string())?;
    let config = supported.config();
    let rate = config.sample_rate;
    let stream = match supported.sample_format() {
        SampleFormat::F32 => output::<f32>(&device, &config, queue),
        SampleFormat::I16 => output::<i16>(&device, &config, queue),
        SampleFormat::U16 => output::<u16>(&device, &config, queue),
        SampleFormat::I32 => output::<i32>(&device, &config, queue),
        other => return Err(format!("unsupported audio format: {other}")),
    }?;
    Ok((stream, rate))
}

/// Saca de la cola un cuadro estéreo por cuadro de la salida; sin audio que
/// dar, silencio.
fn output<T>(device: &cpal::Device, config: &cpal::StreamConfig, queue: Arc<Queue>) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    use cpal::traits::DeviceTrait;

    let channels = config.channels as usize;
    device
        .build_output_stream(
            config.clone(),
            move |data: &mut [T], _| {
                let mut samples = queue.samples.lock().expect("playback queue");
                let mut played = 0u64;
                for frame in data.chunks_mut(channels) {
                    let (left, right) = match (samples.pop_front(), samples.pop_front()) {
                        (Some(left), Some(right)) => {
                            played += 1;
                            (left, right)
                        }
                        _ => (0., 0.),
                    };
                    if channels == 1 {
                        frame[0] = T::from_sample((left + right) / 2.);
                    } else {
                        frame[0] = T::from_sample(left);
                        frame[1] = T::from_sample(right);
                        for extra in frame.iter_mut().skip(2) {
                            *extra = T::from_sample(0.);
                        }
                    }
                }
                queue.played_frames.fetch_add(played, Ordering::Relaxed);
            },
            |error| log::warn!("el audio de la grabación falló: {error}"),
            None,
        )
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{Chunk, Source};

    /// Dos segundos de un tono mono a 44,1 kHz en AAC dentro de un `.m4a`,
    /// hechos con ffmpeg (7 KB).
    fn tone() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tone.m4a")
    }

    fn drain(source: &mut Source) -> (usize, u32) {
        let (mut frames, mut rate) = (0, 0);
        loop {
            let mut out = Vec::new();
            match source.next(&mut out) {
                Chunk::Audio { rate: heard } => {
                    frames += out.len() / 2;
                    rate = heard;
                }
                Chunk::End => return (frames, rate),
            }
        }
    }

    /// Un `.m4a` se abre, dice lo que dura y se decodifica entero, en estéreo.
    ///
    /// Roturas que atrapa: quitar `isomp4` o `aac` de las dependencias; que la
    /// duración salga en otra unidad; devolver sólo mono (la mitad de los
    /// cuadros); dejar de leer antes del final.
    #[test]
    fn an_m4a_decodes_to_the_end_in_stereo() {
        let mut source = Source::open(&tone()).expect("open the tone");
        let duration = source.duration_ms().expect("the file says how long it is");
        assert!((1900..=2100).contains(&duration), "{duration} ms");
        let (frames, rate) = drain(&mut source);
        assert_eq!(rate, 44_100);
        let seconds = frames as f64 / rate as f64;
        assert!((1.9..=2.1).contains(&seconds), "{seconds} s decodificados");
    }

    /// Saltar a la mitad deja la mitad por oír, y dice dónde cayó de verdad.
    ///
    /// Roturas que atrapa: no resetear el decodificador tras saltar (el primer
    /// paquete sale con el eco del anterior y falla); devolver el sitio pedido
    /// en vez del alcanzado; saltar a un instante fuera de la pista.
    #[test]
    fn seeking_leaves_the_rest_to_hear() {
        let mut source = Source::open(&tone()).expect("open the tone");
        let reached = source.seek(1000).expect("an m4a can be seeked");
        assert!((900..=1100).contains(&reached), "cayó en {reached} ms");
        let (frames, rate) = drain(&mut source);
        let seconds = frames as f64 / rate as f64;
        assert!((0.8..=1.2).contains(&seconds), "{seconds} s por oír");
    }

    /// Lo que no es audio no se abre, y dice por qué en vez de colgarse.
    ///
    /// Rotura que atrapa: `unwrap` en vez de error al no reconocer el formato.
    #[test]
    fn something_that_is_not_audio_does_not_open() {
        let path = std::env::temp_dir().join(format!("cac-not-audio-{}.m4a", std::process::id()));
        std::fs::write(&path, b"this is not an mp4 file at all, not even close").unwrap();
        assert!(Source::open(&path).is_err());
        std::fs::remove_file(&path).ok();
        assert!(Source::open(&path).is_err(), "y uno que no existe tampoco");
    }
}
