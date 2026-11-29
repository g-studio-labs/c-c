//! Lo que comparten las pruebas con servidor: `livekit-server --dev` en
//! 127.0.0.1 y los pases de la sala. Cada fichero de `tests/` es su propio
//! binario y corren uno tras otro, así que cada uno arranca (y para) el suyo.
#![allow(dead_code)]

use std::fs::File;
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use livekit_api::access_token::{AccessToken, VideoGrants};

/// `--dev` escucha siempre en el mismo puerto, y las pruebas de un mismo
/// binario corren en hilos a la vez: dos que arrancan servidor chocan en 7880.
/// Toda prueba con servidor lo toma primero.
static ONE_SERVER: Mutex<()> = Mutex::new(());

pub fn one_call_at_a_time() -> MutexGuard<'static, ()> {
    ONE_SERVER.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Las claves de `livekit-server --dev`.
pub const DEV_KEY: &str = "devkey";
pub const DEV_SECRET: &str = "secret";

/// La dirección del servidor: obligatoria. Corrida con `--ignored` y sin ella,
/// la prueba **falla**, no se salta.
pub fn url() -> String {
    std::env::var("CAC_VOICE_SFU_URL").expect("CAC_VOICE_SFU_URL no está puesta: esta prueba no se salta, falla")
}

/// Arranca el servidor si `CAC_VOICE_LIVEKIT_SERVER` lo pide; si no, se habla
/// con uno que ya esté corriendo.
pub fn start_server(url: &str) -> Option<Server> {
    std::env::var_os("CAC_VOICE_LIVEKIT_SERVER").map(|binary| Server::start(binary.into(), url))
}

pub fn token(room: &str, identity: &str) -> String {
    AccessToken::with_api_key(DEV_KEY, DEV_SECRET)
        .with_identity(identity)
        .with_grants(VideoGrants { room_join: true, room: room.to_owned(), ..Default::default() })
        .to_jwt()
        .expect("el pase se firma")
}

/// `livekit-server --dev`, vivo mientras viva esto.
pub struct Server {
    child: Child,
}

impl Server {
    pub fn start(binary: PathBuf, url: &str) -> Server {
        let address = url.trim_start_matches("ws://").trim_end_matches('/');
        // `--dev` escucha en 7880 y no tiene bandera para cambiarlo.
        assert_eq!(address, "127.0.0.1:7880", "con CAC_VOICE_LIVEKIT_SERVER, CAC_VOICE_SFU_URL tiene que ser ws://127.0.0.1:7880");
        let log = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("livekit-server.log");
        let out = File::create(&log).expect("el diario del servidor se crea");
        println!("livekit-server: {} (diario en {})", binary.display(), log.display());
        let child = Command::new(&binary)
            .args(["--dev", "--bind", "127.0.0.1", "--node-ip", "127.0.0.1"])
            .stdout(out.try_clone().expect("el diario se duplica"))
            .stderr(out)
            .stdin(Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("{} no arrancó: {e}", binary.display()));
        let mut server = Server { child };
        // Esperar a un proceso de fuera: no hay otra señal que preguntarle.
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = server.child.try_wait().expect("se puede preguntar por el servidor") {
                panic!("livekit-server salió con {status} antes de escuchar; mira {}", log.display());
            }
            if TcpStream::connect(address).is_ok() {
                return server;
            }
            assert!(Instant::now() < deadline, "livekit-server no escucha en {address} en 30 s; mira {}", log.display());
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

