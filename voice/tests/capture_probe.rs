//! Medir qué hace libwebrtc al capturar pantalla (y nokhwa al listar cámaras)
//! en Windows y macOS (command-and-control-594, fase 0).
//!
//! No prueba nada: imprime una tabla (`--nocapture`). Va con `#[ignore]` y se
//! corre a mano desde `desktop-platforms.yml` (`workflow_dispatch`).
//!
//! Cada caso corre en su propio hilo con un tope de 20 s: un capturador que
//! espera a un diálogo que nadie pulsa en un runner no puede colgar la corrida.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use livekit::webrtc::desktop_capturer::{CaptureError, DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions};

const CASE_LIMIT: Duration = Duration::from_secs(20);

/// Corre `body` en un hilo y devuelve su texto, o «HANG» si pasa del tope.
fn timed<F: FnOnce() -> String + Send + 'static>(body: F) -> String {
    let (sent, received) = mpsc::channel();
    let started = Instant::now();
    std::thread::spawn(move || {
        let _ = sent.send(body());
    });
    match received.recv_timeout(CASE_LIMIT) {
        Ok(text) => format!("{text} [{} ms]", started.elapsed().as_millis()),
        Err(_) => format!("HANG (más de {} s)", CASE_LIMIT.as_secs()),
    }
}

fn row(cells: &[&str]) {
    println!("| {} |", cells.join(" | "));
}

fn kinds() -> Vec<(&'static str, DesktopCaptureSourceType)> {
    let mut kinds = vec![("Screen", DesktopCaptureSourceType::Screen), ("Window", DesktopCaptureSourceType::Window)];
    #[cfg(target_os = "macos")]
    kinds.push(("Generic", DesktopCaptureSourceType::Generic));
    kinds
}

/// El selector del sistema sólo existe en macOS; en los demás, un solo caso.
fn pickers() -> Vec<Option<bool>> {
    if cfg!(target_os = "macos") {
        vec![Some(true), Some(false)]
    } else {
        vec![None]
    }
}

fn options(kind: DesktopCaptureSourceType, _picker: Option<bool>) -> DesktopCapturerOptions {
    let mut options = DesktopCapturerOptions::new(kind);
    options.set_include_cursor(true);
    #[cfg(target_os = "macos")]
    if let Some(on) = _picker {
        options.set_sck_system_picker(on);
    }
    options
}

#[cfg(target_os = "macos")]
#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
}

fn preflight() -> String {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: función de CoreGraphics sin argumentos.
        return unsafe { CGPreflightScreenCaptureAccess() }.to_string();
    }
    #[allow(unreachable_code)]
    "n/a".into()
}

/// COM en el hilo, para ver si WGC lo necesita. 0 = MTA, 2 = STA.
#[derive(Clone, Copy)]
enum Com {
    None,
    Mta,
    Sta,
}

impl Com {
    fn name(self) -> &'static str {
        match self {
            Com::None => "sin COM",
            Com::Mta => "CoInitializeEx(MTA)",
            Com::Sta => "CoInitializeEx(STA)",
        }
    }

    fn init(self) -> String {
        #[cfg(windows)]
        {
            #[link(name = "ole32")]
            extern "system" {
                fn CoInitializeEx(reserved: *mut std::ffi::c_void, flags: u32) -> i32;
            }
            let flags = match self {
                Com::None => return "-".into(),
                Com::Mta => 0,
                Com::Sta => 2,
            };
            // SAFETY: se llama una vez al empezar un hilo nuevo.
            return format!("hr={:#x}", unsafe { CoInitializeEx(std::ptr::null_mut(), flags) });
        }
        #[allow(unreachable_code)]
        "-".into()
    }
}

#[test]
#[ignore = "mide en el CI, a mano"]
fn screen_capturer_table() {
    println!("\n## SO");
    let os = std::process::Command::new(if cfg!(target_os = "macos") { "sw_vers" } else { "cmd" })
        .args(if cfg!(target_os = "macos") { vec![] } else { vec!["/C", "ver"] })
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).replace('\n', " ").trim().to_string())
        .unwrap_or_else(|e| format!("sin datos: {e}"));
    println!("{os}");
    println!("CGPreflightScreenCaptureAccess antes: {}", preflight());

    println!("\n## Crear el capturador y listar fuentes");
    row(&["tipo", "selector del sistema", "new", "fuentes", "primeras", "resultado"]);
    row(&["---", "---", "---", "---", "---", "---"]);
    for (name, kind) in kinds() {
        for picker in pickers() {
            let label = picker.map_or("n/a".to_string(), |p| if p { "encendido".into() } else { "apagado".into() });
            let report = timed(move || match DesktopCapturer::new(options(kind, picker)) {
                None => "None|0|-".to_string(),
                Some(capturer) => {
                    let sources = capturer.get_source_list();
                    let first: Vec<String> = sources.iter().take(3).map(|s| format!("{}:{}", s.id(), s.title().chars().take(30).collect::<String>())).collect();
                    format!("Some|{}|{}", sources.len(), first.join(", "))
                }
            });
            let (head, tail) = report.split_once(" [").map_or((report.as_str(), ""), |(a, b)| (a, b));
            let parts: Vec<&str> = head.split('|').collect();
            if parts.len() == 3 {
                row(&[name, &label, parts[0], parts[1], parts[2], tail.trim_end_matches(']')]);
            } else {
                row(&[name, &label, "?", "?", "?", &report]);
            }
        }
    }

    println!("\n## Capturar 5 s con la primera pantalla (selector apagado)");
    row(&["COM en el hilo", "resultado"]);
    row(&["---", "---"]);
    let coms: Vec<Com> = if cfg!(windows) { vec![Com::None, Com::Mta, Com::Sta] } else { vec![Com::None] };
    for com in coms {
        let report = timed(move || {
            let init = com.init();
            let Some(mut capturer) = DesktopCapturer::new(options(DesktopCaptureSourceType::Screen, pickers()[0].map(|_| false))) else {
                return format!("{init}; new=None");
            };
            let source = capturer.get_source_list().into_iter().next();
            let source_text = source.as_ref().map_or("None (lo elige el sistema)".to_string(), |s| format!("{}:{}", s.id(), s.title()));
            let (sent, received) = mpsc::channel();
            capturer.start_capture(source, move |result| {
                let _ = sent.send(match result {
                    Ok(frame) => format!("frame {}x{} stride {}", frame.width(), frame.height(), frame.stride()),
                    Err(CaptureError::Temporary) => "Temporary".to_string(),
                    Err(CaptureError::Permanent) => "Permanent".to_string(),
                });
            });
            let (mut frames, mut temporary, mut permanent) = (0, 0, 0);
            let mut first: Option<String> = None;
            let mut first_at = None;
            let started = Instant::now();
            while started.elapsed() < Duration::from_secs(5) {
                capturer.capture_frame();
                for result in received.try_iter() {
                    match result.as_str() {
                        "Temporary" => temporary += 1,
                        "Permanent" => permanent += 1,
                        _ => {
                            frames += 1;
                            if first.is_none() {
                                first = Some(result);
                                first_at = Some(started.elapsed().as_millis());
                            }
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(33));
            }
            format!(
                "{init}; fuente {source_text}; fotogramas={frames} temporary={temporary} permanent={permanent}; primero={} a los {} ms",
                first.unwrap_or_else(|| "ninguno".into()),
                first_at.map_or("-".into(), |t| t.to_string())
            )
        });
        row(&[com.name(), &report]);
    }

    println!("\nCGPreflightScreenCaptureAccess después: {}", preflight());
    // Un caso colgado deja su hilo vivo: salir sin esperarlo.
    std::process::exit(0);
}

#[cfg(any(windows, target_os = "macos"))]
fn nokhwa_query() -> String {
    match nokhwa::query(nokhwa::utils::ApiBackend::Auto) {
        Ok(list) => format!("Ok({} cámaras: {:?})", list.len(), list.iter().map(|c| c.human_name()).collect::<Vec<_>>()),
        Err(e) => format!("Err({e:?})"),
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn nokhwa_query() -> String {
    "n/a en este sistema".into()
}

fn cpal_listing() -> String {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    let inputs = host.input_devices().map(|d| d.filter_map(|d| d.id().ok()).count()).map_err(|e| e.to_string());
    let outputs = host.output_devices().map(|d| d.filter_map(|d| d.id().ok()).count()).map_err(|e| e.to_string());
    format!("cpal entradas={inputs:?} salidas={outputs:?}")
}

/// Como `Engine::devices()`: cpal lista y después nokhwa, en el mismo hilo; y
/// luego otra vez nokhwa en un hilo nuevo (el de `spawn_capture`).
#[test]
#[ignore = "mide en el CI, a mano"]
fn camera_query_after_cpal() {
    println!("\n## nokhwa::query tras cpal en el mismo hilo, y luego en un hilo nuevo");
    row(&["dónde", "resultado"]);
    row(&["---", "---"]);
    row(&["hilo de devices (cpal antes)", &timed(|| format!("{}; nokhwa {}", cpal_listing(), nokhwa_query()))]);
    row(&["hilo nuevo (después)", &timed(nokhwa_query)]);
    std::process::exit(0);
}

/// El otro orden: el primer `query` del proceso en un hilo nuevo sin cpal. Es
/// aparte porque nokhwa inicializa COM una sola vez por proceso, en el hilo que
/// llame primero.
#[test]
#[ignore = "mide en el CI, a mano"]
fn camera_query_fresh_thread_first() {
    println!("\n## nokhwa::query, primera llamada del proceso, en hilos nuevos");
    row(&["dónde", "resultado"]);
    row(&["---", "---"]);
    row(&["hilo nuevo 1 (primero del proceso)", &timed(nokhwa_query)]);
    row(&["hilo nuevo 2", &timed(nokhwa_query)]);
    row(&["hilo de devices (cpal) después", &timed(|| format!("{}; nokhwa {}", cpal_listing(), nokhwa_query()))]);
    std::process::exit(0);
}
