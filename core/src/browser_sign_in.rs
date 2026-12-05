//! Entrar con el navegador (command-and-control-632).
//!
//! Los campos de la app nativa los pinta GPUI y ningún gestor de contraseñas
//! los ve. Así que la contraseña se escribe en la web, donde 1Password la
//! rellena, y la sesión vuelve a la app con un código de un solo uso:
//!
//! 1. la app genera el `code_verifier` y el `state`, escucha en
//!    `127.0.0.1:<efímero>` y pide el pedido con el **challenge** (nunca el
//!    verifier);
//! 2. la web aprueba con la contraseña y redirige a
//!    `http://127.0.0.1:<puerto>/callback?code=…&state=…`;
//! 3. el loopback comprueba el `state` y suelta el puerto;
//! 4. el canje manda el código con el verifier y acaba en `sign_in`: la sesión
//!    es la misma que la de `login`.
//!
//! Por qué loopback y no `cac://`, y el resto de la seguridad, en el plan de
//! la tarea. Lo que vigila cada regla, en las pruebas de aquí abajo y en
//! `tests/browser_sign_in.rs`.

use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;

use crate::error::ApiError;
use crate::session::{unwrap_data, AuthData, Session};
use crate::texts::{text, Locale};
use crate::Core;

/// La ruta fija de la vuelta.
pub const CALLBACK_PATH: &str = "/callback";

/// Lo más que se lee de la línea de petición. Lo que no cabe se corta: una
/// línea sin fin no puede tener al listener comiendo memoria.
pub const MAX_REQUEST_LINE: usize = 8 * 1024;

/// Cuánto espera una conexión a que llegue su línea. Una que se abre y no
/// manda nada no puede tapar la vuelta de verdad.
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(5);

/// Cuántas conexiones se atienden a la vez. Con más abiertas, se deja de
/// aceptar hasta que alguna acabe: nadie puede llenar la memoria abriendo
/// sockets.
const MAX_OPEN_VISITS: usize = 16;

const BASE64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64url sin relleno (RFC 4648 §5), como `base64.RawURLEncoding` de Go.
fn base64url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
        let chars = chunk.len() + 1;
        for i in 0..chars {
            out.push(BASE64URL[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

fn random_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).expect("el sistema no da aleatorios");
    base64url(&bytes)
}

/// `BASE64URL(SHA256(verifier))`, el método S256 (RFC 7636 §4.2).
pub fn challenge_of(verifier: &str) -> String {
    base64url(&Sha256::digest(verifier.as_bytes()))
}

/// Un verifier (32 bytes aleatorios: 43 caracteres) y su challenge.
pub fn pkce_pair() -> (String, String) {
    let verifier = random_token();
    let challenge = challenge_of(&verifier);
    (verifier, challenge)
}

/// El `state`: lo genera la app, el servidor lo devuelve y la app lo compara.
pub fn random_state() -> String {
    random_token()
}

/// Igualdad sin cortar en el primer byte distinto.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Por qué el loopback no trajo un código.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoopbackError {
    /// Pasó el plazo del pedido sin que volviera nadie.
    Expired,
    /// El sistema no dejó escuchar o aceptar.
    Io(String),
}

/// Lo que dijo una conexión al loopback.
enum Visit {
    Code(String),
    /// Ruta, `state` o línea que no valen: se contesta y se sigue escuchando.
    Refused,
}

/// El puerto local donde vuelve el navegador. Un solo uso: `wait` lo consume
/// y, al volver, el puerto queda cerrado.
pub struct Loopback {
    listener: TcpListener,
    port: u16,
    done_page: String,
}

impl Loopback {
    /// Escucha en el literal `127.0.0.1` (no `localhost`, que puede ser `::1`
    /// u otra cosa: RFC 8252 §8.3), en el puerto que dé el sistema.
    pub async fn bind() -> Result<Loopback, LoopbackError> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| LoopbackError::Io(e.to_string()))?;
        let port = listener.local_addr().map_err(|e| LoopbackError::Io(e.to_string()))?.port();
        Ok(Loopback { listener, port, done_page: done_page(Locale::Es) })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// La dirección donde escucha, para comprobar que es loopback.
    pub fn local_addr(&self) -> std::net::SocketAddr {
        self.listener.local_addr().expect("listener sin dirección")
    }

    fn set_locale(&mut self, locale: Locale) {
        self.done_page = done_page(locale);
    }

    /// Espera a que vuelva el navegador con el `state` bueno, o hasta
    /// `deadline`. Una ruta que no es, un `state` ajeno o una línea sin fin
    /// se rechazan **sin dejar de escuchar**: una web cualquiera que dispare
    /// `127.0.0.1:<puerto>/callback?...` no tumba el intento.
    ///
    /// Cada conexión se atiende aparte: los navegadores abren sockets de más
    /// (el *preconnect* de Chrome) que no mandan nada, y atendidas en fila
    /// una muda retenía la vuelta de verdad hasta `CONNECTION_TIMEOUT`. Al
    /// volver, las que queden se cortan con el `JoinSet`.
    pub async fn wait(self, state: &str, deadline: Instant) -> Result<String, LoopbackError> {
        let Loopback { listener, done_page, .. } = self;
        let page: Arc<str> = done_page.into();
        let state: Arc<str> = state.into();
        let mut visits = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                Some(done) = visits.join_next(), if !visits.is_empty() => {
                    if let Ok(Ok(Visit::Code(code))) = done {
                        return Ok(code);
                    }
                }
                accepted = listener.accept(), if visits.len() < MAX_OPEN_VISITS => {
                    let (stream, _) = accepted.map_err(|error| LoopbackError::Io(error.to_string()))?;
                    let (page, state) = (page.clone(), state.clone());
                    visits.spawn(async move { tokio::time::timeout(CONNECTION_TIMEOUT, visit(stream, &state, &page)).await });
                }
                _ = tokio::time::sleep_until(deadline) => return Err(LoopbackError::Expired),
            }
        }
    }
}

async fn visit(mut stream: TcpStream, state: &str, done_page: &str) -> Visit {
    let Some(line) = read_request_line(&mut stream).await else {
        respond(&mut stream, "400 Bad Request", "").await;
        return Visit::Refused;
    };
    match callback_code(&line, state) {
        Callback::Code(code) => {
            respond(&mut stream, "200 OK", done_page).await;
            Visit::Code(code)
        }
        Callback::NotHere => {
            respond(&mut stream, "404 Not Found", "").await;
            Visit::Refused
        }
        Callback::Refused => {
            respond(&mut stream, "400 Bad Request", "").await;
            Visit::Refused
        }
    }
}

/// La primera línea de la petición, sin el salto. `None` si no llega entera
/// antes de `MAX_REQUEST_LINE` bytes o si se corta la conexión.
async fn read_request_line(stream: &mut TcpStream) -> Option<String> {
    let mut buffer = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        if let Some(end) = buffer.iter().position(|b| *b == b'\n') {
            let line = &buffer[..end];
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            return String::from_utf8(line.to_vec()).ok();
        }
        if buffer.len() >= MAX_REQUEST_LINE {
            return None;
        }
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            return None;
        }
        let room = MAX_REQUEST_LINE - buffer.len();
        buffer.extend_from_slice(&chunk[..read.min(room)]);
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Callback {
    Code(String),
    NotHere,
    Refused,
}

/// Lee `GET /callback?code=…&state=… HTTP/1.1`.
fn callback_code(line: &str, expected_state: &str) -> Callback {
    let mut parts = line.split(' ');
    let (Some(method), Some(target)) = (parts.next(), parts.next()) else { return Callback::Refused };
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != CALLBACK_PATH {
        return Callback::NotHere;
    }
    if method != "GET" {
        return Callback::Refused;
    }
    let (mut code, mut state) = (None, None);
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let value = percent_decode(value);
        match key {
            "code" => code = value,
            "state" => state = value,
            _ => {}
        }
    }
    match (code, state) {
        (Some(code), Some(state)) if !code.is_empty() && same(&state, expected_state) => Callback::Code(code),
        _ => Callback::Refused,
    }
}

fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// La página que ve el navegador al volver: estática, sin scripts, que no se
/// guarda y que no dice de dónde viene.
fn done_page(locale: Locale) -> String {
    let message = text(locale, "common:account.loopbackDone")
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>cac</title></head>\
         <body style=\"font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;margin:0\">\
         <p>{message}</p></body></html>"
    )
}

async fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(body.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// El equipo que pide entrar, tal como lo enseñará la web.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserDevice {
    /// El nombre de la máquina.
    pub name: String,
    /// `linux`, `macos` o `windows`.
    pub os: String,
    pub app_version: String,
    /// El idioma de la página que se ve al volver.
    pub locale: Locale,
}

/// Un intento en marcha: lo que hay que abrir y lo que hace falta para
/// terminarlo. El verifier y el `state` no salen de aquí.
pub struct BrowserSignIn {
    /// La página de la web donde se aprueba. Sólo `https://`, o `http://` a
    /// esta máquina al desarrollar.
    pub authorize_url: String,
    pub expires_at: String,
    verifier: String,
    state: String,
    loopback: Loopback,
    deadline: Instant,
}

impl std::fmt::Debug for BrowserSignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrowserSignIn").field("authorize_url", &self.authorize_url).field("port", &self.loopback.port).finish_non_exhaustive()
    }
}

impl BrowserSignIn {
    /// El puerto donde espera la vuelta.
    pub fn port(&self) -> u16 {
        self.loopback.port
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Started {
    authorize_url: String,
    #[serde(default)]
    expires_at: String,
}

/// La página de aprobar sólo se abre si es de fiar: `https://`, o `http://`
/// a esta máquina (un servidor local al desarrollar). Un servidor con una
/// redirección rara no manda a nadie a otro sitio con un enlace en claro.
fn trusted_authorize_url(url: &str) -> bool {
    if url.starts_with("https://") {
        return true;
    }
    let Some(rest) = url.strip_prefix("http://") else { return false };
    let host = rest.split(['/', '#', '?']).next().unwrap_or("");
    let host = host.rsplit_once(':').map(|(host, _)| host).unwrap_or(host);
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

fn refused(status: u16, code: &str) -> ApiError {
    ApiError::Server { status, code: code.into(), message: code.into() }
}

impl Core {
    /// Empieza: escucha en loopback y pide el pedido al servidor. Lo que
    /// devuelve se abre (`authorize_url`) y se pasa a
    /// [`Core::finish_browser_sign_in`].
    pub async fn begin_browser_sign_in(&self, device: BrowserDevice) -> Result<BrowserSignIn, ApiError> {
        let mut loopback = Loopback::bind().await.map_err(|error| match error {
            LoopbackError::Io(message) => ApiError::Network(message),
            LoopbackError::Expired => ApiError::Network("loopback".into()),
        })?;
        loopback.set_locale(device.locale);
        let (verifier, challenge) = pkce_pair();
        let state = random_state();
        let body = serde_json::json!({
            "codeChallenge": challenge,
            "codeChallengeMethod": "S256",
            "state": state,
            "port": loopback.port(),
            "deviceName": device.name,
            "deviceOs": device.os,
            "appVersion": device.app_version,
        });
        let reply = self.request("POST", "/api/v1/auth/desktop/requests", Some(body.to_string()), false).await?;
        let started: Started = unwrap_data(&reply)?;
        if !trusted_authorize_url(&started.authorize_url) {
            return Err(refused(502, "authorize-url"));
        }
        let deadline = Instant::now() + self.inner.config.browser_sign_in_for;
        Ok(BrowserSignIn { authorize_url: started.authorize_url, expires_at: started.expires_at, verifier, state, loopback, deadline })
    }

    /// Espera la vuelta del navegador, canjea el código y entra. Cancelar es
    /// soltar este futuro: el listener se suelta con él y el puerto se
    /// cierra.
    ///
    /// Si el plazo pasa sin vuelta, contesta `request-expired`, la misma
    /// etiqueta que daría el servidor.
    pub async fn finish_browser_sign_in(&self, attempt: BrowserSignIn) -> Result<Session, ApiError> {
        let BrowserSignIn { verifier, state, loopback, deadline, .. } = attempt;
        let code = loopback.wait(&state, deadline).await.map_err(|error| match error {
            LoopbackError::Expired => refused(410, "request-expired"),
            LoopbackError::Io(message) => ApiError::Network(message),
        })?;
        let body = serde_json::json!({ "code": code, "codeVerifier": verifier });
        let reply = self.request("POST", "/api/v1/auth/desktop/token", Some(body.to_string()), false).await?;
        let data: AuthData = unwrap_data(&reply)?;
        self.sign_in(data.session.clone(), data.access_token, data.refresh_token)?;
        Ok(data.session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// El vector de RFC 7636 (apéndice B). **El mismo que
    /// `RFC7636Verifier` / `RFC7636Challenge` del backend**
    /// (`domain/desktop_sign_in_test.go`): si cambia uno, cambia el otro.
    ///
    /// Rotura que atrapa: base64 con relleno o con `+/`, o un SHA mal hecho:
    /// el servidor rechazaría cada canje.
    #[test]
    fn pkce_matches_the_rfc_vector() {
        assert_eq!(challenge_of("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn base64url_has_no_padding() {
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
    }

    /// Rotura que atrapa: un verifier que el servidor no acepta (largo o
    /// alfabeto de RFC 7636 §4.1) o uno fijo.
    #[test]
    fn a_verifier_is_43_url_safe_chars_and_never_repeats() {
        let (first, challenge) = pkce_pair();
        let (second, _) = pkce_pair();
        assert_eq!(first.len(), 43);
        assert!(first.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'), "{first}");
        assert_ne!(first, second);
        assert_eq!(challenge, challenge_of(&first));
        assert_eq!(random_state().len(), 43);
        assert_ne!(random_state(), random_state());
    }

    async fn get(port: u16, target: &str) -> std::io::Result<String> {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await?;
        stream.write_all(format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes()).await?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await?;
        Ok(answer)
    }

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(20)
    }

    /// Rotura que atrapa: escuchar en todas las interfaces (`0.0.0.0`), donde
    /// otra máquina de la red podría mandar su código.
    #[tokio::test]
    async fn the_loopback_listens_only_on_127_0_0_1() {
        let loopback = Loopback::bind().await.unwrap();
        assert_eq!(loopback.local_addr().ip(), std::net::IpAddr::from([127, 0, 0, 1]));
        assert!(loopback.port() >= 1024);
    }

    /// Roturas que atrapa: aceptar el código de otra ruta o con otro `state`
    /// (el «login CSRF»); dejar de escuchar tras el primer intento ajeno.
    #[tokio::test]
    async fn a_wrong_path_or_state_is_refused_and_it_keeps_listening() {
        let loopback = Loopback::bind().await.unwrap();
        let port = loopback.port();
        let waiting = tokio::spawn(async move { loopback.wait("the-state", soon()).await });

        assert!(get(port, "/favicon.ico").await.unwrap().starts_with("HTTP/1.1 404"));
        assert!(get(port, "/callback?code=evil&state=other").await.unwrap().starts_with("HTTP/1.1 400"));
        assert!(get(port, "/callback?code=evil").await.unwrap().starts_with("HTTP/1.1 400"));
        assert!(get(port, "/callback?code=&state=the-state").await.unwrap().starts_with("HTTP/1.1 400"));
        assert!(!waiting.is_finished());

        let answer = get(port, "/callback?code=good&state=the-state").await.unwrap();
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        assert_eq!(waiting.await.unwrap(), Ok("good".into()));
    }

    /// Roturas que atrapa: dejar el puerto abierto tras la vuelta; una página
    /// de vuelta que se guarda, que lleva scripts o que cuenta de dónde
    /// viene.
    #[tokio::test]
    async fn the_right_state_returns_the_code_and_closes_the_port() {
        let mut loopback = Loopback::bind().await.unwrap();
        loopback.set_locale(Locale::En);
        let port = loopback.port();
        let waiting = tokio::spawn(async move { loopback.wait("s", soon()).await });

        let answer = get(port, "/callback?code=a%2Db&state=s").await.unwrap();
        assert_eq!(waiting.await.unwrap(), Ok("a-b".into()));
        assert!(answer.contains("Cache-Control: no-store"));
        assert!(answer.contains("Referrer-Policy: no-referrer"));
        assert!(answer.contains(&text(Locale::En, "common:account.loopbackDone")));
        assert!(!answer.contains("<script"));
        assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err(), "el puerto sigue abierto");
    }

    /// Rotura que atrapa: esperar para siempre (o usar el reloj de pared, que
    /// con el reloj en pausa no avanzaría).
    #[tokio::test(start_paused = true)]
    async fn it_gives_up_at_the_deadline() {
        let loopback = Loopback::bind().await.unwrap();
        let deadline = Instant::now() + Duration::from_secs(600);
        let started = Instant::now();
        assert_eq!(loopback.wait("s", deadline).await, Err(LoopbackError::Expired));
        assert!(started.elapsed() >= Duration::from_secs(600));
    }

    /// Roturas que atrapa: leer una línea sin fin entera (memoria sin tope);
    /// que esa conexión tape la vuelta de verdad.
    #[tokio::test]
    async fn an_endless_request_line_is_cut() {
        let loopback = Loopback::bind().await.unwrap();
        let port = loopback.port();
        let waiting = tokio::spawn(async move { loopback.wait("s", soon()).await });

        // Exactamente el tope y sin salto: el listener contesta sin esperar
        // a que acabe la línea, y sin bytes sin leer que vuelvan el cierre un
        // RST.
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let prefix = "GET /callback?code=";
        let endless = format!("{prefix}{}", "x".repeat(MAX_REQUEST_LINE - prefix.len()));
        stream.write_all(endless.as_bytes()).await.unwrap();
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer).await;
        assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");

        assert!(get(port, "/callback?code=ok&state=s").await.unwrap().starts_with("HTTP/1.1 200"));
        assert_eq!(waiting.await.unwrap(), Ok("ok".into()));
    }

    /// Rotura que atrapa: atender las conexiones en fila. Una que se abre y
    /// no manda nada (el *preconnect* de un navegador) retenía a las demás
    /// hasta que vencía su plazo, y la vuelta de verdad esperaba con ella.
    /// En fila, la muda se suelta (se cierra) antes de contestar a la
    /// siguiente; atendidas aparte, sigue abierta cuando la otra ya tiene
    /// respuesta.
    #[tokio::test]
    async fn a_silent_connection_does_not_hold_up_the_way_back() {
        let loopback = Loopback::bind().await.unwrap();
        let port = loopback.port();
        let waiting = tokio::spawn(async move { loopback.wait("s", soon()).await });

        let silent = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        assert!(get(port, "/callback?code=evil&state=other").await.unwrap().starts_with("HTTP/1.1 400"));
        let mut byte = [0u8; 1];
        match silent.try_read(&mut byte) {
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            other => panic!("la muda ya se había soltado cuando la otra tuvo respuesta: {other:?}"),
        }

        assert!(get(port, "/callback?code=ok&state=s").await.unwrap().starts_with("HTTP/1.1 200"));
        assert_eq!(waiting.await.unwrap(), Ok("ok".into()));
    }

    #[test]
    fn only_https_or_this_machine_is_opened() {
        assert!(trusted_authorize_url("https://cac.guz-studio.dev/app/desktop-authorize#r"));
        assert!(trusted_authorize_url("http://127.0.0.1:5173/app/desktop-authorize#r"));
        assert!(trusted_authorize_url("http://localhost/app/desktop-authorize#r"));
        assert!(!trusted_authorize_url("http://evil.example/app#r"));
        assert!(!trusted_authorize_url("http://127.0.0.1.evil.example/app#r"));
        assert!(!trusted_authorize_url("javascript:alert(1)"));
        assert!(!trusted_authorize_url("file:///etc/passwd"));
    }
}
