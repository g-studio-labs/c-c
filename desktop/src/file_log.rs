//! El diario de la app en un fichero, para poder diagnosticar a quien está
//! lejos: «mándame lo que hay en la carpeta de logs» (command-and-control-585).
//!
//! Rotado (`MAX_BYTES` por fichero, `KEEP` anteriores) y sin secretos: cada
//! línea pasa por `scrub` antes de tocar el disco. Lo de cac y de LiveKit va
//! desde `Info`; lo de las demás bibliotecas, sólo avisos y errores, que no
//! llenen el fichero de ruido.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// El fichero de ahora. Los anteriores llevan `.1`, `.2`…
pub const LOG_NAME: &str = "cac-desktop.log";
const MAX_BYTES: u64 = 1024 * 1024;
const KEEP: usize = 3;

/// Lo que se escribe desde `Info`: el resto, desde `Warn`.
const CHATTY_OK: [&str; 3] = ["cac", "livekit", "gpui"];

/// Dónde está el diario, para «Abrir la carpeta de logs» del menú de la
/// cuenta.
pub struct LogsFolder(pub PathBuf);

impl gpui_kit::Global for LogsFolder {}

pub struct FileLog {
    dir: PathBuf,
    max_bytes: u64,
    /// También a la salida de errores (`CAC_LOG=1`), y entonces todo desde
    /// `Info`: es para medir.
    echo: bool,
    file: Mutex<Option<(File, u64)>>,
}

impl FileLog {
    pub fn new(dir: PathBuf, echo: bool) -> Self {
        FileLog { dir, max_bytes: MAX_BYTES, echo, file: Mutex::new(None) }
    }

    /// Lo instala como el diario del proceso, y con él lo que revienta: un
    /// panic que se lleva un hilo tiene que quedar escrito.
    pub fn install(self) {
        if log::set_boxed_logger(Box::new(self)).is_ok() {
            log::set_max_level(log::LevelFilter::Info);
            let previous = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                log::error!("panic: {info}");
                log::logger().flush();
                previous(info);
            }));
        }
    }

    fn write_line(&self, line: &str) {
        let mut slot = self.file.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let bytes = line.len() as u64 + 1;
        if slot.as_ref().is_some_and(|(_, size)| size + bytes > self.max_bytes) {
            *slot = None;
            rotate(&self.dir);
        }
        if slot.is_none() {
            *slot = open(&self.dir);
        }
        if let Some((file, size)) = slot.as_mut() {
            if writeln!(file, "{line}").is_ok() {
                *size += bytes;
            }
        }
    }
}

fn open(dir: &Path) -> Option<(File, u64)> {
    std::fs::create_dir_all(dir).ok()?;
    let file = OpenOptions::new().create(true).append(true).open(dir.join(LOG_NAME)).ok()?;
    let size = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    Some((file, size))
}

/// `.log` pasa a `.log.1`, éste a `.log.2`…; el más viejo se va.
fn rotate(dir: &Path) {
    let named = |n: usize| if n == 0 { dir.join(LOG_NAME) } else { dir.join(format!("{LOG_NAME}.{n}")) };
    let _ = std::fs::remove_file(named(KEEP));
    for n in (0..KEEP).rev() {
        let _ = std::fs::rename(named(n), named(n + 1));
    }
}

impl log::Log for FileLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Warn || (metadata.level() <= log::Level::Info && (self.echo || CHATTY_OK.iter().any(|prefix| metadata.target().starts_with(prefix))))
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = scrub(&format!("{} [{}] {}: {}", utc_now(), record.level(), record.target(), record.args()));
        if self.echo {
            eprintln!("{line}");
        }
        self.write_line(&line);
    }

    fn flush(&self) {
        if let Some((file, _)) = self.file.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_mut() {
            let _ = file.flush();
        }
    }
}

/// Las claves cuyo valor nunca se escribe, venga como `clave=valor` (una
/// URL), `clave: valor` o `"clave":"valor"` (JSON). También como final de
/// otro nombre (`refreshToken`, `room_password`).
const SECRET_KEYS: [&str; 8] = ["access_token", "refresh_token", "token", "password", "secret", "api_key", "apikey", "authorization"];

/// Quita de una línea lo que puede ser un secreto: los valores de
/// `SECRET_KEYS`, lo que va detrás de `Bearer` y cualquier JWT suelto (el
/// pase de una sala de voz lo es).
pub fn scrub(line: &str) -> String {
    let line = scrub_after(line, "Bearer ");
    let line = scrub_keys(&line);
    scrub_jwts(&line)
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

fn ends_value(c: char) -> bool {
    c.is_whitespace() || matches!(c, '&' | '"' | '\'' | ',' | ';' | ')' | ']' | '}' | '>')
}

fn scrub_keys(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let mut out = String::with_capacity(line.len());
    let mut at = 0;
    while at < line.len() {
        let found = SECRET_KEYS.iter().find_map(|key| {
            if !lower[at..].starts_with(key) {
                return None;
            }
            let after = at + key.len();
            if line[after..].chars().next().is_some_and(is_word) {
                return None;
            }
            // `"clave" : "valor"`, `clave=valor`, `clave: valor`.
            let rest = &line[after..];
            let skipped = rest.len() - rest.trim_start_matches(['"', '\'']).trim_start().len();
            let rest = &rest[skipped..];
            let separator = rest.chars().next().filter(|c| *c == '=' || *c == ':')?;
            let rest = &rest[separator.len_utf8()..];
            let quote = rest.len() - rest.trim_start().trim_start_matches(['"', '\'']).len();
            Some(after + skipped + separator.len_utf8() + quote)
        });
        match found {
            Some(value_at) => {
                out.push_str(&line[at..value_at]);
                let value_len = line[value_at..].find(ends_value).unwrap_or(line.len() - value_at);
                if value_len > 0 {
                    out.push_str("<secreto>");
                }
                at = value_at + value_len;
            }
            None => {
                let c = line[at..].chars().next().expect("dentro de la línea");
                out.push(c);
                at += c.len_utf8();
            }
        }
    }
    out
}

fn scrub_after(line: &str, marker: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(found) = rest.find(marker) {
        let value_at = found + marker.len();
        out.push_str(&rest[..value_at]);
        let value_len = rest[value_at..].find(ends_value).unwrap_or(rest.len() - value_at);
        if value_len > 0 {
            out.push_str("<secreto>");
        }
        rest = &rest[value_at + value_len..];
    }
    out.push_str(rest);
    out
}

/// Un JWT es `eyJ…` (`{"` en base64) con dos puntos: se reconoce sin saber
/// de dónde salió.
fn scrub_jwts(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if word.starts_with("eyJ") && word.matches('.').count() >= 2 {
            out.push_str("<secreto>");
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for c in line.chars() {
        if is_word(c) || c == '.' {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// La hora en UTC, `2026-11-29T10:04:05Z`: la de quien lee el log puede ser
/// otra, y así no hay que adivinar la zona.
fn utc_now() -> String {
    utc(SystemTime::now().duration_since(UNIX_EPOCH).map(|at| at.as_secs()).unwrap_or(0))
}

fn utc(seconds: u64) -> String {
    let (days, of_day) = ((seconds / 86_400) as i64, seconds % 86_400);
    // Días desde 1970 a fecha civil (Howard Hinnant, `civil_from_days`).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", of_day / 3_600, of_day % 3_600 / 60, of_day % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use log::Log as _;

    fn scratch(name: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("cac-file-log-{name}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Ningún secreto llega al disco, venga como venga, y lo demás se queda
    /// como estaba.
    ///
    /// Roturas que atrapa: escribir el pase de la sala de una URL de LiveKit,
    /// el `Authorization` de una petición, un campo de JSON o un JWT suelto
    /// en un error del SDK; o comerse el resto de la línea al tapar.
    #[test]
    fn no_secret_reaches_the_file() {
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ1MSJ9.c2lnbmF0dXJh";
        let cases = [
            (format!("wss://sfu/rtc?access_token={jwt}&auto_subscribe=1 falló"), "wss://sfu/rtc?access_token=<secreto>&auto_subscribe=1 falló"),
            ("Authorization: Bearer abc.def-123 ok".to_string(), "Authorization: <secreto> <secreto> ok"),
            ("enviando Bearer abc.def-123".to_string(), "enviando Bearer <secreto>"),
            (r#"{"refreshToken":"x","password": "hunter2", "name":"Ana"}"#.to_string(), r#"{"refreshToken":"<secreto>","password": "<secreto>", "name":"Ana"}"#),
            (format!("sdk: signal error {jwt}: closed"), "sdk: signal error <secreto>: closed"),
            ("token=t-1 TOKEN: t-2".to_string(), "token=<secreto> TOKEN: <secreto>"),
            ("micro: «Micrófono (Realtek)» a 48000 Hz; tokenizer y sin_token quedan".to_string(), "micro: «Micrófono (Realtek)» a 48000 Hz; tokenizer y sin_token quedan"),
        ];
        for (raw, clean) in cases {
            assert_eq!(scrub(&raw), clean, "en «{raw}»");
        }
    }

    /// Lo que pasa se escribe en la carpeta, con hora, nivel y de quién; y
    /// un fichero lleno rota sin crecer sin fin.
    ///
    /// Roturas que atrapa: no escribir nada (la carpeta de logs vacía cuando
    /// alguien la abre para mandarla); escribir sin pasar por `scrub`; no
    /// rotar nunca, o rotar perdiendo lo anterior entero.
    #[test]
    fn it_writes_scrubbed_lines_and_rotates() {
        let dir = scratch("rotate");
        let mut log = FileLog::new(dir.clone(), false);
        log.max_bytes = 400;
        let record = |text: &str| {
            log.log(&log::Record::builder().level(log::Level::Info).target("cac_voice::engine").args(format_args!("{text}")).build());
        };
        record("sala: conectando a sfu.example.dev?token=t-9");
        let first = std::fs::read_to_string(dir.join(LOG_NAME)).unwrap();
        assert!(first.contains("[INFO] cac_voice::engine: sala: conectando a sfu.example.dev?token=<secreto>"), "escribió: {first}");
        assert!(first.starts_with("20") && first.contains('T') && first.contains("Z ["), "sin hora: {first}");
        for n in 0..40 {
            record(&format!("línea {n} con algo de relleno para llenar el fichero"));
        }
        let current = std::fs::metadata(dir.join(LOG_NAME)).unwrap().len();
        assert!(current <= 400, "el fichero de ahora creció sin rotar: {current} bytes");
        assert!(dir.join(format!("{LOG_NAME}.1")).exists(), "no rotó");
        assert!(!dir.join(format!("{LOG_NAME}.{}", KEEP + 1)).exists(), "guarda más de {KEEP} anteriores");
        let newest = std::fs::read_to_string(dir.join(LOG_NAME)).unwrap();
        assert!(newest.contains("línea 39"), "lo último no está en el fichero de ahora");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// El ruido de otras bibliotecas no entra en `Info`; lo de cac y LiveKit,
    /// sí, y un aviso de cualquiera también.
    #[test]
    fn only_cac_and_livekit_write_their_info() {
        let log = FileLog::new(PathBuf::new(), false);
        let at = |level, target| log.enabled(&log::Metadata::builder().level(level).target(target).build());
        assert!(at(log::Level::Info, "cac_voice::capture") && at(log::Level::Info, "livekit::room"));
        assert!(!at(log::Level::Info, "naga::front"), "el ruido de otra biblioteca entra en el log");
        assert!(at(log::Level::Warn, "naga::front"), "un aviso de otra biblioteca se pierde");
        assert!(!at(log::Level::Debug, "cac_voice::capture"));
    }

    #[test]
    fn the_time_is_utc_and_civil() {
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc(1_795_943_045), "2026-11-29T09:04:05Z");
        assert_eq!(utc(951_782_400), "2000-02-29T00:00:00Z");
    }
}
