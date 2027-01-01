//! Un panic se ficha en el siguiente arranque (command-and-control-680).
//!
//! El proceso que revienta ya no puede hablar con el servidor, y en la app
//! de Tauri el `ErrorBoundary` fichaba la tarjeta desde la propia pantalla.
//! Aquí el gancho de panics deja el reporte en un fichero junto al diario, y
//! al abrir con sesión se ficha y se enseña la pantalla de error.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use cac_core::PanicReport;

const FILE: &str = "last-panic.json";

fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// El texto de un panic: casi siempre un `&str` o un `String`.
pub(crate) fn payload_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload.downcast_ref::<&str>().map(|text| text.to_string()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_else(|| "panic".to_string())
}

/// What the runtime says when something reaches a function that cannot unwind
/// (a macOS callback), and when a destructor panics during an unwind. Both
/// abort, and neither says why.
const CANNOT_UNWIND: &str = "panic in a function that cannot unwind";
const IN_CLEANUP: &str = "panic in a destructor during cleanup";
/// Added to an abort with no panic before it: what reached the function was
/// not a Rust panic, in macOS most likely an Objective-C exception.
const ALONE: &str = " (no panic came before it on this thread)";

thread_local! {
    /// The last two panics of this thread, the newest first.
    static RECENT: RefCell<[Option<PanicReport>; 2]> = const { RefCell::new([None, None]) };
}

/// Lo deja escrito. Un fallo al escribir se calla: reportar un panic no puede
/// causar otro dentro del gancho.
///
/// An abort is written as the panic that caused it, which is one of this same
/// thread: what is on disk may be from another run, or from a thread that
/// panicked and was survived (command-and-control-795).
pub(crate) fn record(dir: &Path, report: &PanicReport) {
    let recent = RECENT.try_with(|recent| recent.try_borrow().map(|recent| recent.clone()).unwrap_or_default()).unwrap_or_default();
    let cause = match report.message.as_str() {
        CANNOT_UNWIND => Some(recent[0].clone()),
        // The newest is the destructor's own: the unwind began with the other.
        IN_CLEANUP => Some(recent[1].clone().or(recent[0].clone())),
        _ => None,
    };
    let written = match cause {
        Some(Some(cause)) => cause,
        Some(None) => PanicReport { message: format!("{}{ALONE}", report.message), ..report.clone() },
        None => {
            let [newest, _] = recent;
            let _ = RECENT.try_with(|recent| recent.try_borrow_mut().map(|mut recent| *recent = [Some(report.clone()), newest]));
            report.clone()
        }
    };
    if let Ok(text) = serde_json::to_string(&written) {
        let _ = std::fs::write(path(dir), text);
    }
}

/// El reporte del arranque anterior, si lo hubo. Sigue en disco hasta que se
/// ficha (`forget`): sin sesión, o sin red, se reintenta en el siguiente.
pub(crate) fn pending(dir: &Path) -> Option<PanicReport> {
    serde_json::from_str(&std::fs::read_to_string(path(dir)).ok()?).ok()
}

pub(crate) fn forget(dir: &Path) {
    let _ = std::fs::remove_file(path(dir));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cac-crash-report-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Lo que deja el gancho es lo que lee el arranque siguiente, y olvidarlo
    /// lo borra; sin fichero o con basura no hay reporte.
    ///
    /// Roturas que atrapa: leer de otro nombre que el que se escribe; que
    /// `forget` deje el fichero (se ficharía en cada arranque); que un
    /// fichero a medias tire el arranque.
    #[test]
    fn what_the_hook_leaves_the_next_start_reads_once() {
        let dir = scratch("round-trip");
        assert_eq!(pending(&dir), None);
        let report = PanicReport { message: "boom".into(), location: "src/a.rs:1:1".into(), at: "2026-12-07T10:00:00Z".into(), version: "0.1.0".into(), os: "linux".into() };
        record(&dir, &report);
        assert_eq!(pending(&dir), Some(report));
        forget(&dir);
        assert_eq!(pending(&dir), None);
        std::fs::write(path(&dir), "{ no es json").unwrap();
        assert_eq!(pending(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What is left on disk by a process that really aborts, with the hook the
    /// app installs: the words and the order are Rust's, not a copy of them.
    /// Each way starts with the report of another run still on disk.
    ///
    /// Breakages it catches: the abort hiding its cause (the card of
    /// command-and-control-795 said nothing useful); blaming another run, or a
    /// thread that panicked and was survived; blaming the destructor instead
    /// of the panic that was unwinding; Rust changing what it says.
    #[test]
    fn an_abort_is_reported_as_the_panic_that_caused_it() {
        for (way, expected) in [
            ("callback", "the cause"),
            ("callback-after-another-thread", "the cause"),
            ("destructor", "the cause"),
        ] {
            let dir = scratch(way);
            let stale = PanicReport { message: "another run".into(), location: "src/a.rs:1:1".into(), at: "2026-12-01T10:00:00Z".into(), version: "0.0.9".into(), os: "linux".into() };
            std::fs::write(path(&dir), serde_json::to_string(&stale).unwrap()).unwrap();
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "crash_report::tests::abort_for_real", "--ignored", "--nocapture", "--test-threads=1"])
                .env("CAC_TEST_ABORT", way)
                .env("CAC_TEST_ABORT_DIR", &dir)
                .output()
                .unwrap();
            assert!(!child.status.success(), "{way}: it did not abort");
            let left = pending(&dir).map(|report| report.message);
            assert_eq!(left.as_deref(), Some(expected), "{way}: {}", String::from_utf8_lossy(&child.stderr));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// The child of the test above; run by hand it does nothing.
    #[test]
    #[ignore = "aborts on purpose: an_abort_is_reported_as_the_panic_that_caused_it runs it"]
    fn abort_for_real() {
        struct PanicsOnDrop;
        impl Drop for PanicsOnDrop {
            fn drop(&mut self) {
                panic!("the destructor");
            }
        }
        extern "C" fn callback() {
            panic!("the cause");
        }
        let (Ok(way), Ok(dir)) = (std::env::var("CAC_TEST_ABORT"), std::env::var("CAC_TEST_ABORT_DIR")) else { return };
        crate::file_log::FileLog::new(dir.into(), false).install();
        if way.ends_with("after-another-thread") {
            let _ = std::thread::spawn(|| panic!("survived")).join();
        }
        if way == "destructor" {
            let _guard = PanicsOnDrop;
            panic!("the cause");
        } else {
            callback();
        }
    }

    /// The abort comes with no panic before it on its thread: it says so, and
    /// does not blame what another run or another thread left on disk.
    #[test]
    fn an_abort_with_no_cause_of_its_own_blames_nobody() {
        let report = |message: &str| PanicReport { message: message.into(), location: "src/a.rs:1:1".into(), at: "2026-12-31T10:00:00Z".into(), version: "0.1.0".into(), os: "macos".into() };
        let dir = scratch("alone");
        for message in [CANNOT_UNWIND, IN_CLEANUP] {
            std::thread::scope(|scope| {
                scope.spawn(|| record(&dir, &report("of another thread")));
            });
            assert_eq!(pending(&dir), Some(report("of another thread")));
            std::thread::scope(|scope| {
                scope.spawn(|| record(&dir, &report(message)));
            });
            assert_eq!(pending(&dir), Some(report(&format!("{message}{ALONE}"))));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two threads panic at once and the other one writes last: the abort puts
    /// back the cause of its own thread.
    #[test]
    fn an_abort_puts_its_cause_back_over_a_later_one() {
        let report = |message: &str| PanicReport { message: message.into(), location: "src/a.rs:1:1".into(), at: "2026-12-31T10:00:00Z".into(), version: "0.1.0".into(), os: "macos".into() };
        let dir = scratch("two-threads");
        record(&dir, &report("mine"));
        std::thread::scope(|scope| {
            scope.spawn(|| record(&dir, &report("theirs")));
        });
        assert_eq!(pending(&dir), Some(report("theirs")));
        record(&dir, &report(CANNOT_UNWIND));
        assert_eq!(pending(&dir), Some(report("mine")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// El texto sale tanto de `panic!("fijo")` como de `panic!("{x}")`.
    #[test]
    fn the_text_comes_from_both_kinds_of_payload() {
        assert_eq!(payload_text(&"fijo"), "fijo");
        assert_eq!(payload_text(&String::from("con valor 3")), "con valor 3");
        assert_eq!(payload_text(&42_u8), "panic");
    }
}
