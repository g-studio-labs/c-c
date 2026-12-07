//! Un panic se ficha en el siguiente arranque (command-and-control-680).
//!
//! El proceso que revienta ya no puede hablar con el servidor, y en la app
//! de Tauri el `ErrorBoundary` fichaba la tarjeta desde la propia pantalla.
//! Aquí el gancho de panics deja el reporte en un fichero junto al diario, y
//! al abrir con sesión se ficha y se enseña la pantalla de error.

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

/// Lo deja escrito. Un fallo al escribir se calla: reportar un panic no puede
/// causar otro dentro del gancho.
pub(crate) fn record(dir: &Path, report: &PanicReport) {
    if let Ok(text) = serde_json::to_string(report) {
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

    /// El texto sale tanto de `panic!("fijo")` como de `panic!("{x}")`.
    #[test]
    fn the_text_comes_from_both_kinds_of_payload() {
        assert_eq!(payload_text(&"fijo"), "fijo");
        assert_eq!(payload_text(&String::from("con valor 3")), "con valor 3");
        assert_eq!(payload_text(&42_u8), "panic");
    }
}
