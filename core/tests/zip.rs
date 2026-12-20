//! Async integration tests for `.zip` attachment inspection via `Core`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_core::{ApiError, Config, Core, NoListener, Storage, ZipEntryKind, ZIP_TEXT_PREVIEW_LIMIT_BYTES};
use serde_json::json;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[derive(Default)]
struct MemoryStorage(Mutex<HashMap<String, String>>);

impl Storage for MemoryStorage {
    fn get(&self, key: &str) -> Option<String> {
        self.0.lock().unwrap().get(key).cloned()
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        self.0.lock().unwrap().insert(key.into(), value.into());
        Ok(())
    }

    fn remove(&self, key: &str) {
        self.0.lock().unwrap().remove(key);
    }
}

async fn signed_in_core() -> (MockServer, Core) {
    let server = MockServer::start().await;
    let core = Core::new(
        Config::new(server.uri()),
        Arc::new(MemoryStorage::default()),
        Arc::new(NoListener),
    )
    .unwrap();
    let user = serde_json::from_value(json!({ "id": "u1", "username": "ana" })).unwrap();
    core.sign_in(user, "access-1".into(), "refresh-1".into()).unwrap();
    (server, core)
}

#[tokio::test]
async fn fetches_zip_listing_and_refreshes_on_404_anti_idor() {
    let (server, core) = signed_in_core().await;

    Mock::given(method("GET"))
        .and(path("/api/v1/dm/c1/attachments/a1/zip"))
        .and(header("authorization", "Bearer access-1"))
        .respond_with(ResponseTemplate::new(404))
        .up_to_n_times(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/v1/auth/refresh"))
        .and(header("authorization", "Bearer refresh-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "success": true,
            "data": { "accessToken": "access-2", "refreshToken": "refresh-2" }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/dm/c1/attachments/a1/zip"))
        .and(header("authorization", "Bearer access-2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "success": true,
            "data": {
                "fileName": "shots.zip",
                "compressedBytes": 4096,
                "uncompressedBytes": 8192,
                "entryCount": 2,
                "entries": [
                    {
                        "index": 0,
                        "rawPath": "shots/screen.png",
                        "folder": "shots",
                        "name": "screen.png",
                        "uncompressedBytes": 4096,
                        "compressedBytes": 2048,
                        "kind": "image",
                        "contentType": "image/png"
                    },
                    {
                        "index": 1,
                        "rawPath": "notes/evil.html",
                        "folder": "notes",
                        "name": "evil.html",
                        "uncompressedBytes": 512,
                        "compressedBytes": 256,
                        "kind": "text",
                        "activeBlocked": true,
                        "contentType": "text/plain; charset=utf-8"
                    }
                ]
            }
        })))
        .mount(&server)
        .await;

    let listing = core
        .zip_listing("/api/v1/dm/c1/attachments/a1/raw")
        .await
        .expect("listing should succeed after refresh");
    assert_eq!(listing.file_name, "shots.zip");
    assert_eq!(listing.entry_count, 2);
    assert_eq!(listing.entries[0].kind, ZipEntryKind::Image);
    assert!(listing.entries[1].active_blocked);
}

#[tokio::test]
async fn surfaces_zip_refusal_codes_and_rejects_polyglot_images() {
    let (server, core) = signed_in_core().await;

    Mock::given(method("GET"))
        .and(path("/api/v1/posts/attachments/p1/zip"))
        .respond_with(ResponseTemplate::new(422).set_body_json(json!({
            "success": false,
            "error": "zip-too-large",
            "message": "Too big"
        })))
        .mount(&server)
        .await;

    let err = core
        .zip_listing("/api/v1/posts/attachments/p1/raw")
        .await
        .expect_err("oversized zip should fail with 422");
    assert!(matches!(
        err,
        ApiError::Server { status: 422, ref code, .. } if code == "zip-too-large"
    ));

    // Disguised SVG served from an image entry must fail magic-byte verification.
    Mock::given(method("GET"))
        .and(path("/api/v1/tasks/t1/attachments/a1/zip/entry"))
        .and(query_param("index", "0"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"<svg onload=alert(1)>"))
        .mount(&server)
        .await;

    let pic_err = core
        .zip_entry_picture("/api/v1/tasks/t1/attachments/a1/raw", 0)
        .await
        .expect_err("polyglot bytes must be rejected");
    assert!(matches!(
        pic_err,
        ApiError::Server { ref code, .. } if code == "not-an-image"
    ));

    // Valid PNG magic bytes succeed.
    Mock::given(method("GET"))
        .and(path("/api/v1/tasks/t1/attachments/a1/zip/entry"))
        .and(query_param("index", "1"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_bytes(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"),
        )
        .mount(&server)
        .await;

    let pic = core
        .zip_entry_picture("/api/v1/tasks/t1/attachments/a1/raw", 1)
        .await
        .expect("valid PNG bytes should succeed");
    assert_eq!(pic.mime, "image/png");
}

#[tokio::test]
async fn fetches_bounded_text_preview_and_saves_single_entry() {
    let (server, core) = signed_in_core().await;

    let oversized = vec![b'x'; ZIP_TEXT_PREVIEW_LIMIT_BYTES as usize + 128];
    Mock::given(method("GET"))
        .and(path("/api/v1/notes/n1/attachments/a1/zip/entry"))
        .and(query_param("index", "2"))
        .and(query_param("preview", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(oversized))
        .mount(&server)
        .await;

    let preview = core
        .zip_entry_text_preview("/api/v1/notes/n1/attachments/a1/raw", 2)
        .await
        .expect("text preview should succeed");
    assert!(preview.truncated);
    assert_eq!(preview.text.len(), ZIP_TEXT_PREVIEW_LIMIT_BYTES as usize);

    Mock::given(method("GET"))
        .and(path("/api/v1/docs/d1/attachments/a2/zip/entry"))
        .and(query_param("index", "4"))
        .and(query_param("download", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"entry-bytes"))
        .mount(&server)
        .await;

    let tmp_dir = std::env::temp_dir().join(format!("cac-zip-core-test-{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let target = tmp_dir.join("entry.bin");
    core.save_zip_entry("/api/v1/docs/d1/attachments/a2/raw", 4, &target)
        .await
        .expect("single-entry download should succeed");
    assert_eq!(std::fs::read(&target).unwrap(), b"entry-bytes");
    let _ = std::fs::remove_dir_all(&tmp_dir);

    // Cross-origin URLs must never hit the network.
    let cross_err = core
        .zip_listing("https://evil.example.com/api/v1/docs/d1/attachments/a2/raw")
        .await
        .expect_err("external origin must be rejected");
    assert!(matches!(
        cross_err,
        ApiError::Server { ref code, .. } if code == "not-an-attachment"
    ));
}

#[tokio::test]
async fn text_preview_streams_bounded_chunks_and_drops_oversized_body_early() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let bytes_written = Arc::new(AtomicUsize::new(0));
    let written_counter = bytes_written.clone();

    // Stream 4 MB in 16 KB chunks; client must drop the connection soon after 256 KB + 1.
    let server_task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut req_buf = [0u8; 2048];
        let _ = socket.read(&mut req_buf).await;
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nTransfer-Encoding: chunked\r\n\r\n")
            .await
            .unwrap();
        let chunk = vec![b'z'; 16 * 1024];
        let header = format!("{:x}\r\n", chunk.len());
        for _ in 0..256 {
            if socket.write_all(header.as_bytes()).await.is_err() {
                break;
            }
            if socket.write_all(&chunk).await.is_err() {
                break;
            }
            if socket.write_all(b"\r\n").await.is_err() {
                break;
            }
            written_counter.fetch_add(chunk.len(), Ordering::SeqCst);
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        let _ = socket.write_all(b"0\r\n\r\n").await;
    });

    let core = Core::new(
        Config::new(format!("http://{addr}")),
        Arc::new(MemoryStorage::default()),
        Arc::new(NoListener),
    )
    .unwrap();
    let user = serde_json::from_value(json!({ "id": "u1", "username": "ana" })).unwrap();
    core.sign_in(user, "access-1".into(), "refresh-1".into()).unwrap();

    let preview = core
        .zip_entry_text_preview("/api/v1/tasks/t1/attachments/a1/raw", 0)
        .await
        .expect("bounded streamed preview should succeed");
    assert!(preview.truncated);
    assert_eq!(preview.text.len(), ZIP_TEXT_PREVIEW_LIMIT_BYTES as usize);

    let _ = server_task.await;
    let sent = bytes_written.load(Ordering::SeqCst);
    assert!(
        sent <= (ZIP_TEXT_PREVIEW_LIMIT_BYTES as usize) + 128 * 1024,
        "client read too much of 4 MB stream: sent={sent}"
    );
}
