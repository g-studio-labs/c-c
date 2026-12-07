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
/// Lo que se le pone a una línea que no cabe en un fichero entero.
const CLIPPED: &str = " …[cortada]";

type Rename = fn(&Path, &Path) -> std::io::Result<()>;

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
    rename: Rename,
}

impl FileLog {
    pub fn new(dir: PathBuf, echo: bool) -> Self {
        FileLog { dir, max_bytes: MAX_BYTES, echo, file: Mutex::new(None), rename: |from, to| std::fs::rename(from, to) }
    }

    /// Lo instala como el diario del proceso, y con él lo que revienta: un
    /// panic que se lleva un hilo tiene que quedar escrito.
    pub fn install(self) {
        let self_dir = self.dir.clone();
        if log::set_boxed_logger(Box::new(self)).is_ok() {
            log::set_max_level(log::LevelFilter::Info);
            let previous = std::panic::take_hook();
            let dir = self_dir;
            std::panic::set_hook(Box::new(move |info| {
                log::error!("panic: {info}");
                // Para fichar la tarjeta al siguiente arranque (`crash_report.rs`).
                crate::crash_report::record(
                    &dir,
                    &cac_core::PanicReport {
                        message: crate::crash_report::payload_text(info.payload()),
                        location: info.location().map(|at| format!("{}:{}:{}", at.file(), at.line(), at.column())).unwrap_or_default(),
                        at: chrono::Utc::now().to_rfc3339(),
                        version: env!("CARGO_PKG_VERSION").to_string(),
                        os: std::env::consts::OS.to_string(),
                    },
                );
                log::logger().flush();
                previous(info);
            }));
        }
    }

    fn write_line(&self, line: &str) {
        let clipped;
        let line = if line.len() as u64 + 1 > self.max_bytes {
            let mut end = (self.max_bytes as usize).saturating_sub(1 + CLIPPED.len());
            while !line.is_char_boundary(end) {
                end -= 1;
            }
            clipped = format!("{}{CLIPPED}", &line[..end]);
            clipped.as_str()
        } else {
            line
        };
        let mut slot = self.file.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let bytes = line.len() as u64 + 1;
        if slot.as_ref().is_some_and(|(_, size)| size + bytes > self.max_bytes) {
            *slot = None;
            rotate(&self.dir, self.rename);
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
fn rotate(dir: &Path, rename: Rename) {
    let named = |n: usize| if n == 0 { dir.join(LOG_NAME) } else { dir.join(format!("{LOG_NAME}.{n}")) };
    let _ = std::fs::remove_file(named(KEEP));
    for n in (1..KEEP).rev() {
        let _ = rename(&named(n), &named(n + 1));
    }
    // Si el de ahora no se aparta (en Windows, otro programa que lo tenga
    // abierto sin compartir), se vacía: si no, cada escritura lo reabriría
    // lleno y crecería sin tope.
    if rename(&named(0), &named(1)).is_err() {
        let _ = OpenOptions::new().write(true).truncate(true).open(named(0));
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
/// otro nombre (`refreshToken`, `room_password`, `x-api-key`), y sin
/// distinguir `-` de `_`.
const SECRET_KEYS: [&str; 15] = [
    "access_token",
    "refresh_token",
    "token",
    "password",
    "passwd",
    "pwd",
    "secret",
    "private_key",
    "api_key",
    "apikey",
    "authorization",
    "cookie",
    "sig",
    "x_amz_signature",
    "x_amz_credential",
];

/// Las de una cabecera cuyo valor tiene blancos (`Basic …`, `a=1; b=2`): se
/// tapa hasta el final de la línea o la comilla de cierre, no la primera
/// palabra. Cubren `proxy-authorization` y `set-cookie` por ser final.
const WHOLE_VALUE_KEYS: [&str; 2] = ["authorization", "cookie"];

const MASK: &str = "<secreto>";

/// Quita de una línea lo que puede ser un secreto: el `usuario:clave@` de
/// una URL, los valores de `SECRET_KEYS`, lo que va detrás de `Bearer` y
/// cualquier JWT (el pase de una sala de voz lo es), también dentro de otra
/// palabra o escrito en una URL (`%3D`, `%3A`, `%2E`).
pub fn scrub(line: &str) -> String {
    let line = decode_separators(line);
    let line = scrub_userinfo(&line);
    let line = scrub_keys(&line);
    let line = scrub_bearer(&line);
    scrub_jwts(&line)
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

fn ends_value(c: char) -> bool {
    c.is_whitespace() || matches!(c, '&' | '"' | '\'' | ',' | ';' | ')' | ']' | '}' | '>')
}

fn end_of_line(text: &str) -> usize {
    text.find(['\n', '\r']).unwrap_or(text.len())
}

/// `access_token%3D…` es `access_token=…` para quien lo lea: se decodifica
/// lo que separa una clave de su valor o las partes de un JWT, y así lo ven
/// los demás filtros. También codificado dos veces (`%253D`): pasa con una
/// URL dentro de otra (`redirect_uri`).
fn decode_separators(line: &str) -> String {
    let separator = |code: Option<&str>| match code.map(str::to_ascii_uppercase).as_deref() {
        Some("3D") => Some('='),
        Some("3A") => Some(':'),
        Some("2E") => Some('.'),
        _ => None,
    };
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        let twice = rest.get(at + 1..at + 3).is_some_and(|code| code == "25");
        let decoded = match separator(rest.get(at + 3..at + 5)) {
            Some(c) if twice => Some((c, 5)),
            _ => separator(rest.get(at + 1..at + 3)).map(|c| (c, 3)),
        };
        match decoded {
            Some((c, len)) => {
                out.push(c);
                rest = &rest[at + len..];
            }
            None => {
                out.push('%');
                rest = &rest[at + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `https://ana:clave@host/` → `https://<secreto>@host/`. Con `rfind`: una
/// clave mal escrita puede llevar su propia `@`.
fn scrub_userinfo(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(found) = rest.find("://") {
        let authority_at = found + 3;
        out.push_str(&rest[..authority_at]);
        let authority = &rest[authority_at..];
        let end = authority.find(|c: char| c.is_whitespace() || matches!(c, '/' | '?' | '#' | '"' | '\'' | '<' | '>')).unwrap_or(authority.len());
        match authority[..end].rfind('@') {
            Some(at) if at > 0 => {
                out.push_str(MASK);
                rest = &authority[at..];
            }
            _ => rest = authority,
        }
    }
    out.push_str(rest);
    out
}

fn scrub_keys(line: &str) -> String {
    // Mismo largo en bytes que `line`: los índices valen para las dos.
    let folded: String = line.chars().map(|c| if c == '-' { '_' } else { c.to_ascii_lowercase() }).collect();
    let mut out = String::with_capacity(line.len());
    let mut at = 0;
    while at < line.len() {
        let found = SECRET_KEYS.iter().find_map(|key| {
            if !folded[at..].starts_with(key) {
                return None;
            }
            let after = at + key.len();
            // `"clave" : "valor"`, `clave=valor`, `clave: valor`. Sin
            // separador detrás no es una clave: `tokenizer`, `sin_token y`.
            let rest = line[after..].trim_start_matches(['"', '\'']).trim_start_matches([' ', '\t']);
            rest.chars().next().filter(|c| *c == '=' || *c == ':')?;
            let value = rest[1..].trim_start_matches([' ', '\t']);
            Some((line.len() - value.len(), WHOLE_VALUE_KEYS.contains(key)))
        });
        match found {
            Some((value_at, whole)) => {
                out.push_str(&line[at..value_at]);
                let (masked, consumed) = mask_value(&line[value_at..], whole);
                out.push_str(&masked);
                at = value_at + consumed;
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

/// Tapa el valor que empieza en `value` y dice cuántos bytes se comió. Uno
/// entre comillas, hasta su comilla de cierre (`"mi frase larga"` lleva
/// blancos); sin cierre, hasta el final de la línea. El `Debug` de Rust
/// envuelve la comilla (`Some("…")`, `Secret("…")`): se deja el envoltorio
/// y se tapa lo de dentro igual.
fn mask_value(value: &str, whole: bool) -> (String, usize) {
    if let Some(quote_at) = quote_after_wrappers(value).filter(|at| *at > 0) {
        let (masked, consumed) = mask_value(&value[quote_at..], whole);
        return (format!("{}{masked}", &value[..quote_at]), quote_at + consumed);
    }
    let mask = |inner: &str| if inner.is_empty() { String::new() } else { MASK.to_string() };
    if let Some(quote) = value.chars().next().filter(|c| *c == '"' || *c == '\'') {
        let inner = &value[1..];
        let mut escaped = false;
        let close = inner.char_indices().find_map(|(i, c)| {
            let hit = !escaped && c == quote;
            escaped = !escaped && c == '\\';
            hit.then_some(i)
        });
        return match close {
            Some(i) => (format!("{quote}{}{quote}", mask(&inner[..i])), i + 2),
            None => {
                let len = end_of_line(inner);
                (format!("{quote}{}", mask(&inner[..len])), len + 1)
            }
        };
    }
    let len = if whole { end_of_line(value) } else { value.find(ends_value).unwrap_or(value.len()) };
    (mask(&value[..len]), len)
}

/// Dónde empieza la comilla tras uno o más `Nombre(` (`Some(Secret("…`).
fn quote_after_wrappers(value: &str) -> Option<usize> {
    if value.starts_with(['"', '\'']) {
        return Some(0);
    }
    let name = value.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ':')).unwrap_or(value.len());
    if name == 0 || !value[name..].starts_with('(') {
        return None;
    }
    quote_after_wrappers(&value[name + 1..]).map(|at| name + 1 + at)
}

/// Una palabra corta en minúsculas no es un pase: es prosa
/// («the bearer of bad news»).
fn is_prose(word: &str) -> bool {
    word.len() <= 4 && word.chars().all(|c| c.is_ascii_lowercase())
}

/// `Bearer x`, en mayúsculas o no y con cualquier blanco detrás.
fn scrub_bearer(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let mut out = String::with_capacity(line.len());
    let mut at = 0;
    while let Some(found) = lower[at..].find("bearer") {
        let start = at + found;
        let after = start + "bearer".len();
        let blank = line[after..].len() - line[after..].trim_start().len();
        let alone = !line[..start].chars().next_back().is_some_and(is_word);
        if !alone || blank == 0 {
            out.push_str(&line[at..after]);
            at = after;
            continue;
        }
        let value_at = after + blank;
        out.push_str(&line[at..value_at]);
        let len = line[value_at..].find(ends_value).unwrap_or(line.len() - value_at);
        let value = &line[value_at..value_at + len];
        if is_prose(value) {
            out.push_str(value);
        } else {
            out.push_str(MASK);
        }
        at = value_at + len;
    }
    out.push_str(&line[at..]);
    out
}

/// Un JWT es `eyJ…` (`{"` en base64) con dos puntos, o con uno si no lleva
/// firma (`eyJ….eyJ…`): se reconoce sin saber de dónde salió, aunque vaya
/// pegado a otra cosa (`tok_eyJ…`).
fn scrub_jwts(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(found) = rest.find("eyJ") {
        out.push_str(&rest[..found]);
        let tail = &rest[found..];
        let run = tail.find(|c: char| !(is_word(c) || c == '.')).unwrap_or(tail.len());
        let token = &tail[..run];
        let unsigned = token.split_once('.').is_some_and(|(_, payload)| payload.starts_with("eyJ"));
        if token.matches('.').count() >= 2 || unsigned {
            out.push_str(MASK);
        } else {
            out.push_str(&tail[..run]);
        }
        rest = &tail[run..];
    }
    out.push_str(rest);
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

    /// Ningún secreto llega al disco, venga como venga, y lo de alrededor se
    /// queda como estaba. Cada fila dice la salida exacta y, aparte, qué
    /// trozos no pueden aparecer: un tapado a medias (la primera palabra de
    /// `Basic …`) no pasa por bueno.
    ///
    /// Roturas que atrapa (una por fila): el pase de una URL de LiveKit; una
    /// cabecera `Authorization`, `Proxy-Authorization`, `Cookie` o
    /// `Set-Cookie` tapada sólo hasta el primer blanco; `bearer` en
    /// minúsculas o con tabulador; un valor entre comillas cortado en su
    /// primer blanco o en una comilla escapada; un JWT pegado a otra palabra
    /// o con los puntos en `%2E`; una clave con `%3D` o `%3A`; el
    /// `usuario:clave@` de una URL; `x-api-key` con guiones; comerse el
    /// resto de la línea al tapar; el `Debug` de Rust (`Some("…")`, también
    /// anidado) tapado sólo hasta su comilla; decodificar una sola vez
    /// (`%253D`, `%252E`); un JWT sin firma; o `sig`, `x-amz-*`,
    /// `private_key`, `passwd` y `pwd` fuera de la lista.
    #[test]
    fn no_secret_reaches_the_file() {
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ1MSJ9.c2lnbmF0dXJh";
        let encoded_jwt = jwt.replace('.', "%2E");
        let cases: Vec<(String, &str, &[&str])> = vec![
            (format!("wss://sfu/rtc?access_token={jwt}&auto_subscribe=1 falló"), "wss://sfu/rtc?access_token=<secreto>&auto_subscribe=1 falló", &["eyJ"]),
            ("Authorization: Bearer abc.def-123".to_string(), "Authorization: <secreto>", &["abc.def-123"]),
            ("Authorization: Basic dXNlcjpmYWtl==".to_string(), "Authorization: <secreto>", &["dXNlcjpmYWtl"]),
            ("proxy-authorization: Digest user=\"x\", nonce=\"n-1\"".to_string(), "proxy-authorization: <secreto>", &["nonce", "n-1"]),
            (r#"headers: {"authorization": "Basic Zm9v YmFy", "accept": "*/*"}"#.to_string(), r#"headers: {"authorization": "<secreto>", "accept": "*/*"}"#, &["Zm9v", "YmFy"]),
            ("Cookie: session=s-abc; theme=dark".to_string(), "Cookie: <secreto>", &["s-abc", "dark"]),
            ("set-cookie: sid=s-2; Path=/; HttpOnly".to_string(), "set-cookie: <secreto>", &["s-2"]),
            ("enviando Bearer abc.def-123".to_string(), "enviando Bearer <secreto>", &["abc.def-123"]),
            ("enviando bearer\tzz-tok-1 listo".to_string(), "enviando bearer\t<secreto> listo", &["zz-tok-1"]),
            (r#"{"refreshToken":"x-1","password": "mi frase larga", "name":"Ana"}"#.to_string(), r#"{"refreshToken":"<secreto>","password": "<secreto>", "name":"Ana"}"#, &["x-1", "frase", "larga"]),
            (r#"{"secret":"a\"b c","n":1}"#.to_string(), r#"{"secret":"<secreto>","n":1}"#, &["b c"]),
            (format!("sdk: signal error {jwt}: closed"), "sdk: signal error <secreto>: closed", &["eyJ"]),
            (format!("pase tok_{jwt} caducado"), "pase tok_<secreto> caducado", &["eyJ"]),
            (format!("jwt={encoded_jwt} roto"), "jwt=<secreto> roto", &["eyJ"]),
            ("GET /rtc%3Faccess_token%3Dabc-777 404".to_string(), "GET /rtc%3Faccess_token=<secreto> 404", &["abc-777"]),
            ("token%3Aabc-9 fin".to_string(), "token:<secreto> fin", &["abc-9"]),
            ("clonando https://ana:clave-falsa@git.example.dev/repo.git".to_string(), "clonando https://<secreto>@git.example.dev/repo.git", &["ana", "clave-falsa"]),
            ("x-api-key: k-1 listo".to_string(), "x-api-key: <secreto> listo", &["k-1"]),
            ("token=t-1 TOKEN: t-2".to_string(), "token=<secreto> TOKEN: <secreto>", &["t-1", "t-2"]),
            (r#"Config { password: Some("frase con blancos"), user: "ana" }"#.to_string(), r#"Config { password: Some("<secreto>"), user: "ana" }"#, &["frase", "blancos"]),
            (r#"Credentials { secret: Some("s-1") }"#.to_string(), r#"Credentials { secret: Some("<secreto>") }"#, &["s-1"]),
            (r#"Keys { private_key: Some(Secret("pk-9")) }"#.to_string(), r#"Keys { private_key: Some(Secret("<secreto>")) }"#, &["pk-9"]),
            ("redirect_uri=https%3A%2F%2Fapp%2Fcb%3Faccess_token%253Dabc-88 fin".to_string(), "redirect_uri=https:%2F%2Fapp%2Fcb%3Faccess_token=<secreto> fin", &["abc-88"]),
            (format!("jwt={} roto", jwt.replace('.', "%252E")), "jwt=<secreto> roto", &["eyJ"]),
            ("pase eyJhbGciOiJub25lIn0.eyJzdWIiOiJ1MiJ9 sin firma".to_string(), "pase <secreto> sin firma", &["eyJ"]),
            ("GET /blob?sv=2024&sig=s1g-f4ke&se=x".to_string(), "GET /blob?sv=2024&sig=<secreto>&se=x", &["s1g-f4ke"]),
            ("s3?X-Amz-Credential=AK-FAKE%2F2026&X-Amz-Signature=f00d".to_string(), "s3?X-Amz-Credential=<secreto>&X-Amz-Signature=<secreto>", &["AK-FAKE", "f00d"]),
            ("db passwd=p-1 pwd: p-2".to_string(), "db passwd=<secreto> pwd: <secreto>", &["p-1", "p-2"]),
        ];
        for (raw, clean, secrets) in cases {
            let out = scrub(&raw);
            for secret in secrets {
                assert!(!out.contains(secret), "«{secret}» llega al fichero desde «{raw}»: {out}");
            }
            assert_eq!(out, clean, "en «{raw}»");
        }
    }

    /// Lo que no es secreto sale igual: un diario tapado de más no sirve
    /// para diagnosticar.
    ///
    /// Roturas que atrapa: tomar por `usuario@` un correo en la consulta de
    /// una URL; tapar lo que sigue a una palabra que sólo contiene `token`,
    /// sin `=` ni `:`; decodificar lo que no separa una clave (`%2F`); tapar
    /// tras un `bearer` pegado a otra palabra o seguido de prosa; tomar por
    /// JWT un `eyJ…` con un solo punto que no sigue con otro `eyJ`; o que el
    /// usuario de una URL no pare en `?`.
    #[test]
    fn an_ordinary_line_comes_out_the_same() {
        let lines = [
            "micro: «Micrófono (Realtek)» a 48000 Hz; tokenizer y sin_token quedan",
            "conectado a https://sfu.example.dev:7880/rtc?by=ana@example.dev en 120 ms (50% de pérdida, 3%2F)",
            "versión 0.1.6 en windows 10.0.19045; correo ana@example.dev",
            "esquema no_bearer activo y the bearer of bad news",
            "caché guardada en eyJ2IjoxfQ.json",
            "redirigido a https://sfu.example.dev?by=ana@example.dev",
        ];
        for line in lines {
            assert_eq!(scrub(line), line);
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

    /// Si el de ahora no se puede apartar (en Windows, otro programa que lo
    /// tenga abierto), se vacía en vez de crecer.
    ///
    /// Rotura que atrapa: dejarlo como está cuando el `rename` falla.
    #[test]
    fn a_log_that_cannot_rotate_is_emptied_instead_of_growing() {
        let dir = scratch("stuck");
        let mut log = FileLog::new(dir.clone(), false);
        log.max_bytes = 400;
        log.rename = |_, _| Err(std::io::Error::other("en uso"));
        for n in 0..40 {
            log.write_line(&format!("línea {n} con algo de relleno para llenar el fichero"));
        }
        let current = std::fs::metadata(dir.join(LOG_NAME)).unwrap().len();
        assert!(current <= 400, "creció sin tope: {current} bytes");
        assert!(std::fs::read_to_string(dir.join(LOG_NAME)).unwrap().contains("línea 39"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Una línea más grande que un fichero entero se corta, y por un sitio
    /// donde no parte una letra.
    ///
    /// Rotura que atrapa: escribirla entera.
    #[test]
    fn a_line_bigger_than_the_file_is_clipped() {
        let dir = scratch("clip");
        let mut log = FileLog::new(dir.clone(), false);
        log.max_bytes = 400;
        log.write_line(&"ñ".repeat(1_000));
        let written = std::fs::read_to_string(dir.join(LOG_NAME)).unwrap();
        assert!(written.len() <= 400, "{} bytes", written.len());
        assert!(written.ends_with("[cortada]\n"), "{written}");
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
