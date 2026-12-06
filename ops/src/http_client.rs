//! El cliente de peticiones de las DevTools (`app/src-tauri/src/http_client.rs`):
//! manda una petición HTTP cualquiera desde esta máquina y devuelve estado,
//! tiempo, cabeceras y cuerpo.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub key: String,
    pub value: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<Header>,
    pub body: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<Header>,
    pub body: String,
    pub size_bytes: usize,
    pub elapsed_ms: u128,
}

/// Una petición sin esquema («localhost:3000/x») se manda por `http://`: es
/// lo que se escribe para probar algo local.
pub fn with_scheme(url: &str) -> String {
    let url = url.trim();
    if url.contains("://") {
        url.to_string()
    } else {
        format!("http://{url}")
    }
}

pub async fn execute(request: HttpRequest) -> Result<HttpResponse, String> {
    let client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::limited(10)).timeout(Duration::from_secs(60)).build().map_err(|error| error.to_string())?;
    let method = reqwest::Method::from_bytes(request.method.trim().to_uppercase().as_bytes()).map_err(|error| error.to_string())?;
    let mut builder = client.request(method, with_scheme(&request.url));
    for header in request.headers.iter().filter(|header| header.enabled && !header.key.trim().is_empty()) {
        builder = builder.header(header.key.trim(), &header.value);
    }
    if let Some(body) = request.body.filter(|body| !body.is_empty()) {
        builder = builder.body(body);
    }
    let started = Instant::now();
    let response = builder.send().await.map_err(|error| error.to_string())?;
    let elapsed_ms = started.elapsed().as_millis();
    let status = response.status();
    let headers = response.headers().iter().map(|(key, value)| Header { key: key.to_string(), value: value.to_str().unwrap_or("<binary>").to_string(), enabled: true }).collect();
    let bytes = response.bytes().await.map_err(|error| error.to_string())?;
    Ok(HttpResponse {
        status: status.as_u16(),
        status_text: status.canonical_reason().unwrap_or("").to_string(),
        headers,
        body: String::from_utf8_lossy(&bytes).to_string(),
        size_bytes: bytes.len(),
        elapsed_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Un servidor de una sola respuesta que devuelve lo que recibió.
    async fn echo() -> (String, tokio::task::JoinHandle<String>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut seen = vec![0u8; 4096];
            let read = socket.read(&mut seen).await.unwrap();
            let seen = String::from_utf8_lossy(&seen[..read]).to_string();
            socket.write_all(b"HTTP/1.1 201 Created\r\ncontent-type: application/json\r\ncontent-length: 8\r\nconnection: close\r\n\r\n{\"ok\":1}").await.unwrap();
            seen
        });
        (address.to_string(), task)
    }

    fn header(key: &str, value: &str, enabled: bool) -> Header {
        Header { key: key.into(), value: value.into(), enabled }
    }

    /// Manda sólo las cabeceras encendidas, el método y el cuerpo escritos, y
    /// devuelve estado, cabeceras y cuerpo.
    ///
    /// Roturas que atrapa: mandar una cabecera apagada; ignorar el cuerpo;
    /// perder el estado o el texto del estado; olvidar las cabeceras de la
    /// respuesta.
    #[tokio::test]
    async fn only_the_enabled_headers_go_and_the_answer_comes_back_whole() {
        let (address, seen) = echo().await;
        let response = execute(HttpRequest {
            method: "post".into(),
            url: address,
            headers: vec![header("X-On", "yes", true), header("X-Off", "no", false), header("  ", "blank", true)],
            body: Some("{\"a\":1}".into()),
        })
        .await
        .unwrap();
        assert_eq!((response.status, response.status_text.as_str(), response.body.as_str(), response.size_bytes), (201, "Created", "{\"ok\":1}", 8));
        assert!(response.headers.iter().any(|h| h.key == "content-type" && h.value == "application/json"));
        let seen = seen.await.unwrap().to_lowercase();
        assert!(seen.starts_with("post / http/1.1"), "{seen}");
        assert!(seen.contains("x-on: yes") && !seen.contains("x-off") && seen.ends_with("{\"a\":1}"), "{seen}");
    }

    #[test]
    fn a_bare_host_goes_by_http() {
        assert_eq!(with_scheme(" localhost:3000/x "), "http://localhost:3000/x");
        assert_eq!(with_scheme("https://a.b"), "https://a.b");
    }

    #[tokio::test]
    async fn an_unreachable_host_says_why() {
        let error = execute(HttpRequest { method: "GET".into(), url: "127.0.0.1:9".into(), headers: vec![], body: None }).await.unwrap_err();
        assert!(!error.is_empty());
    }
}
