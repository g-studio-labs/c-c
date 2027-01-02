//! `cac-mcp listen wait` con el binario de verdad, contra un cac de mentira:
//! esperar sin caducar los avisos y «Mi PC», no perder ni repetir entre dos
//! llamadas, y que la sesión siga «escuchando» mientras viva quien la abrió y
//! no mientras viva un proceso (command-and-control-761). Nada sale a internet.
#![cfg(unix)]

use cac_mcp::listen::fake::{envelope, FakeCac};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TOKEN: &str = "cac_pat_WAITSECRET0123456789";
const BIN: &str = env!("CARGO_BIN_EXE_cac-mcp");

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cac-mcp-wait-it-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn prepare(mut cmd: Command, dir: &Path) -> Command {
    cmd.env_remove("CAC_TOKEN")
        .env_remove("CAC_URL")
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .env("HOME", dir)
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("CLAUDE_CONFIG_DIR", dir.join("claude"))
        .env("CAC_MCP_STATE_DIR", dir.join("state"))
        .env("CAC_PC_CREDENTIAL_FILE", dir.join("pc.json"))
        .env("CAC_MCP_NO_UPDATE_CHECK", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

fn binary(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = prepare(Command::new(BIN), dir);
    cmd.args(args);
    cmd
}

/// El servicio, que se mata al soltarlo aunque la prueba falle.
struct Service(Child);

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn service(dir: &Path, events: &FakeCac) -> Service {
    let child = binary(dir, &["listen", "run"]).env("CAC_TOKEN", TOKEN).env("CAC_URL", &events.base).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    Service(child)
}

fn eventually(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "no pasó: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn finish(mut child: Child, what: &str) -> Output {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !exited(&mut child) {
        assert!(Instant::now() < deadline, "no pasó: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().unwrap()
}

fn exited(child: &mut Child) -> bool {
    child.try_wait().unwrap().is_some()
}

fn lines(out: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&out.stdout).lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

fn ev(seq: u64) -> Value {
    envelope(seq, "basecamp:event", "2099-01-01T00:00:00Z", json!({ "text": format!("evento {seq}") }))
}

/// «Mi PC» de mentira: registra sesiones y entrega a cada una sus mensajes
/// hasta que los toma.
#[derive(Default)]
struct Pc {
    /// (sesión, mensaje) todavía sin tomar.
    pending: Vec<(String, Value)>,
    /// Método y ruta de cada petición.
    asked: Vec<String>,
    /// `take` contesta que el mensaje ya es de otra sesión.
    taken_elsewhere: bool,
}

fn fake_pc(dir: &Path) -> Arc<Mutex<Pc>> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let credential = json!({ "url": url, "token": "pc-token", "pcId": "pc1", "name": "Portátil" });
    std::fs::write(dir.join("pc.json"), credential.to_string()).unwrap();
    let state = Arc::new(Mutex::new(Pc::default()));
    let shared = state.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let shared = shared.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    return;
                }
                let mut parts = line.split_whitespace();
                let (method, path) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
                let mut length = 0;
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap_or(0) == 0 || header.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0; length];
                let _ = reader.read_exact(&mut body);
                let path = path.split('?').next().unwrap().trim_start_matches("/api/v1/linked-pc-agent").to_string();
                let steps: Vec<&str> = path.trim_matches('/').split('/').collect();
                let reply_to = serde_json::from_slice::<Value>(&body).ok().and_then(|v| v["replyTo"].as_str().map(String::from));
                let (status, data) = {
                    let mut pc = shared.lock().unwrap();
                    pc.asked.push(format!("{method} {path}"));
                    let ok = |data: Value| ("200 OK", json!({ "success": true, "data": data }));
                    let conflict = |code: &str| ("409 Conflict", json!({ "success": false, "error": code }));
                    match steps.as_slice() {
                        ["sessions"] if String::from_utf8_lossy(&body).contains("s-refused") => conflict("session-in-use"),
                        ["sessions"] => ok(json!({ "key": "session-key" })),
                        ["sessions", id, "next"] => {
                            let messages: Vec<Value> = pc.pending.iter().filter(|(s, _)| s == id).map(|(_, m)| m.clone()).collect();
                            ok(json!({ "owner": "Ana", "messages": messages }))
                        }
                        ["sessions", _, "messages", id, "take"] => {
                            pc.pending.retain(|(_, m)| m["id"] != *id);
                            if pc.taken_elsewhere { conflict("assigned-elsewhere") } else { ok(json!({})) }
                        }
                        // El de verdad da por tomado lo que se contesta.
                        ["sessions", _, "messages"] => {
                            pc.pending.retain(|(_, m)| m["id"].as_str() != reply_to.as_deref());
                            ok(json!({}))
                        }
                        _ => ok(json!({})),
                    }
                };
                let out = data.to_string();
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len());
            });
        }
    });
    state
}

fn polls(pc: &Arc<Mutex<Pc>>, session: &str) -> usize {
    let wanted = format!("GET /sessions/{session}/next");
    pc.lock().unwrap().asked.iter().filter(|a| **a == wanted).count()
}

fn say(pc: &Arc<Mutex<Pc>>, session: &str, id: &str) {
    pc.lock().unwrap().pending.push((session.to_string(), json!({ "id": id, "body": format!("texto {id}") })));
}

/// Roturas que atrapa: volver sin que haya nada (cada vuelta es un turno de la
/// sesión), no volver al llegar algo, dar de nuevo lo confirmado, o perder lo
/// que llegó entre dos llamadas.
#[test]
fn wait_returns_only_when_something_new_arrives_and_loses_nothing_between_calls() {
    let dir = scratch("events");
    let fake = FakeCac::start(TOKEN);
    let _service = service(&dir, &fake);
    let wait = || binary(&dir, &["listen", "wait", "--consumer", "shop"]).spawn().unwrap();

    let mut first = wait();
    std::thread::sleep(Duration::from_secs(3));
    assert!(!exited(&mut first), "volvió sin que llegara nada");
    fake.push(ev(1));
    let out = finish(first, "vuelve con el 1");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(lines(&out).iter().map(|l| l["seq"].clone()).collect::<Vec<_>>(), [json!(1)]);

    // Llega algo sin nadie esperando, y se confirma sólo lo visto.
    fake.push(ev(2));
    let events = dir.join("cache").join("cac").join("events.jsonl");
    eventually("el servicio escribe el 2", || std::fs::read_to_string(&events).unwrap_or_default().contains("evento 2"));
    assert!(binary(&dir, &["listen", "ack", "--consumer", "shop", "1"]).status().unwrap().success());
    let out = finish(wait(), "da el 2 al momento");
    assert_eq!(lines(&out).iter().map(|l| l["seq"].clone()).collect::<Vec<_>>(), [json!(2)]);
}

/// Roturas que atrapa: que sin servicio espere para siempre en vez de decirlo,
/// o que `--pc` sin la compu vinculada haga lo mismo.
#[test]
fn wait_says_why_it_cannot_wait() {
    let dir = scratch("nothing");
    let out = finish(binary(&dir, &["listen", "wait", "--consumer", "shop"]).spawn().unwrap(), "sin servicio termina");
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("listen install"), "{out:?}");

    let fake = FakeCac::start(TOKEN);
    let _service = service(&dir, &fake);
    let out = finish(binary(&dir, &["listen", "wait", "--consumer", "shop", "--pc", "--session", "s-1"]).spawn().unwrap(), "sin vincular termina");
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("not linked"), "{out:?}");
    assert_eq!(binary(&dir, &["listen", "wait"]).status().unwrap().code(), Some(2));
}

/// El `wait` de una sesión con su propio proceso dueño. Dos con el mismo dueño
/// son una sesión y lo que dejó un `/clear`: la segunda saca a la primera.
/// Enlace y no copia: ejecutar un binario recién escrito puede dar ETXTBSY.
fn waiting_from_another_process(dir: &Path, session: &str) -> Child {
    let host = dir.join("claude-host");
    std::os::unix::fs::symlink("/bin/sh", &host).unwrap();
    let script = format!("'{BIN}' listen wait --consumer {session} --pc --session {session}; true");
    prepare(Command::new(&host), dir).args(["-c", &script]).spawn().unwrap()
}

/// Roturas que atrapa: que la sesión deje de estar escuchando en cuanto `wait`
/// vuelve (la app diría «ninguna» mientras trabaja), que un mensaje ya tomado
/// vuelva, que uno sin tomar se pierda, que dos sesiones reciban el mismo, o
/// que el mensaje llegue sin el aviso de lo que no aprueba.
#[test]
fn phone_messages_reach_their_session_which_stays_listening_while_it_works() {
    let dir = scratch("pc");
    let fake = FakeCac::start(TOKEN);
    let pc = fake_pc(&dir);
    let _service = service(&dir, &fake);
    let wait = |session: &str| binary(&dir, &["listen", "wait", "--consumer", session, "--pc", "--session", session]).spawn().unwrap();

    let first = wait("s-1");
    eventually("s-1 queda registrada", || polls(&pc, "s-1") > 0);
    let mut other = waiting_from_another_process(&dir, "s-2");
    eventually("s-2 queda registrada", || polls(&pc, "s-2") > 0);
    say(&pc, "s-1", "m1");
    let out = finish(first, "s-1 recibe");
    let got = lines(&out);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0]["id"], "m1");
    assert_eq!(got[0]["notice"], cac_mcp::pc::NOTICE);
    assert!(!exited(&mut other), "la otra sesión se llevó un mensaje ajeno");

    // Sin ningún `wait` de s-1 en marcha, sigue escuchando.
    let before = polls(&pc, "s-1");
    eventually("el servicio sigue preguntando por s-1", || polls(&pc, "s-1") > before + 1);

    // Sin tomarlo vuelve; tomado, no.
    let again = finish(wait("s-1"), "sin tomar vuelve");
    assert_eq!(lines(&again)[0]["id"], "m1");
    assert!(binary(&dir, &["pc", "take", "m1", "--session", "s-1"]).status().unwrap().success());
    let mut idle = wait("s-1");
    std::thread::sleep(Duration::from_secs(3));
    assert!(!exited(&mut idle), "un mensaje tomado volvió");
    say(&pc, "s-1", "m2");
    let out = finish(idle, "llega el siguiente");
    assert_eq!(lines(&out).iter().map(|l| l["id"].clone()).collect::<Vec<_>>(), [json!("m2")]);
    let _ = other.kill();
    let _ = other.wait();
}

/// Roturas que atrapa: seguir diciendo que escucha una sesión que ya terminó
/// (o su `wait` huérfano para siempre), o tomar por sesión el shell que corre
/// la orden, que muere al acabar.
#[test]
fn the_session_stops_listening_when_whoever_opened_it_is_gone() {
    let dir = scratch("gone");
    let fake = FakeCac::start(TOKEN);
    let pc = fake_pc(&dir);
    let _service = service(&dir, &fake);
    let want = dir.join("state").join("pc").join("s-9.want.json");
    let owner = || std::fs::read_to_string(&want).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).map(|v| v["owner"]["pid"].clone());

    // Con un shell por en medio, el dueño es quien lanzó el shell.
    let script = format!("'{BIN}' listen wait --consumer s-9 --pc --session s-9; true");
    let mut shell = prepare(Command::new("sh"), &dir);
    let mut shell = shell.args(["-c", &script]).spawn().unwrap();
    eventually("apunta quién la abrió", || owner().is_some());
    assert_eq!(owner().unwrap(), json!(std::process::id()));
    let _ = Command::new("pkill").args(["-f", "--", "--session s-9"]).status();
    let _ = shell.kill();
    let _ = shell.wait();
    std::fs::remove_file(&want).unwrap();

    // Una «sesión» propia, que no es un shell por su nombre, y que termina.
    let host = dir.join("claude-host");
    std::fs::copy("/bin/sh", &host).unwrap();
    let mut session = prepare(Command::new(&host), &dir);
    let mut session = session.args(["-c", &format!("sh -c \"{script}\"; true")]).spawn().unwrap();
    eventually("apunta la sesión", || owner() == Some(json!(session.id())) && polls(&pc, "s-9") > 0);
    session.kill().unwrap();
    session.wait().unwrap();
    eventually("deja de escuchar", || !want.exists());
    std::thread::sleep(Duration::from_secs(3));
    let after = polls(&pc, "s-9");
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(polls(&pc, "s-9"), after, "sigue preguntando por una sesión que terminó");
    let waiting = Command::new("pgrep").args(["-f", "--", "--session s-9"]).status().unwrap();
    assert!(!waiting.success(), "quedó un `wait` huérfano");
}

fn ids(out: &Output) -> Vec<String> {
    lines(out).iter().map(|l| l["id"].as_str().unwrap_or_default().to_string()).collect()
}

/// Deja pasar consultas enteras del servicio.
fn after_polls(pc: &Arc<Mutex<Pc>>, session: &str) {
    let before = polls(pc, session);
    eventually("el servicio vuelve a preguntar", || polls(pc, session) > before + 1);
}

/// Un servicio, «Mi PC» y la sesión `s-1` con `m1` ya entregado.
fn delivered(name: &str) -> (PathBuf, FakeCac, Arc<Mutex<Pc>>, Service) {
    let dir = scratch(name);
    let fake = FakeCac::start(TOKEN);
    let pc = fake_pc(&dir);
    let service = service(&dir, &fake);
    let first = waiting(&dir, "s-1");
    eventually("registrada", || polls(&pc, "s-1") > 0);
    say(&pc, "s-1", "m1");
    assert_eq!(ids(&finish(first, "recibe m1")), ["m1"]);
    (dir, fake, pc, service)
}

fn waiting(dir: &Path, session: &str) -> Child {
    binary(dir, &["listen", "wait", "--consumer", session, "--pc", "--session", session]).spawn().unwrap()
}

/// Rotura que atrapa: recordar para siempre lo tomado. La persona puede volver a
/// dárselo a la misma sesión.
#[test]
fn a_message_the_server_hands_out_again_arrives_again() {
    let (dir, _fake, pc, _service) = delivered("again");
    assert!(binary(&dir, &["pc", "take", "m1", "--session", "s-1"]).status().unwrap().success());
    after_polls(&pc, "s-1");
    say(&pc, "s-1", "m1");
    assert_eq!(ids(&finish(waiting(&dir, "s-1"), "vuelve a llegar")), ["m1"]);
}

/// Rotura que atrapa: la compu dormida. El servidor contesta «es de otra» antes
/// de que el servicio vuelva a preguntar, y luego se lo devuelve.
#[test]
fn a_message_refused_as_elsewhere_arrives_when_it_comes_back() {
    let (dir, _fake, pc, _service) = delivered("asleep");
    pc.lock().unwrap().taken_elsewhere = true;
    assert!(!binary(&dir, &["pc", "take", "m1", "--session", "s-1"]).status().unwrap().success());
    after_polls(&pc, "s-1");
    say(&pc, "s-1", "m1");
    assert_eq!(ids(&finish(waiting(&dir, "s-1"), "vuelve a llegar")), ["m1"]);
}

/// Rotura que atrapa: contestar sin `take` y que el mensaje salga otra vez.
#[test]
fn a_message_answered_without_taking_it_does_not_come_back() {
    let (dir, _fake, pc, _service) = delivered("answered");
    assert!(binary(&dir, &["pc", "reply", "--to", "m1", "--session", "s-1", "hecho"]).status().unwrap().success());
    let mut idle = waiting(&dir, "s-1");
    after_polls(&pc, "s-1");
    std::thread::sleep(Duration::from_secs(2));
    assert!(!exited(&mut idle), "lo contestado volvió");
    let _ = idle.kill();
    let _ = idle.wait();
}

/// Roturas que atrapa: que un «no» del servidor no se le diga a la sesión, que
/// se le repita para siempre, o que lo de antes de un `/clear` se quede en disco.
#[test]
fn a_refusal_is_told_once_and_a_cleared_session_leaves_nothing_behind() {
    let (dir, _fake, _pc, _service) = delivered("cleared");
    let out = finish(waiting(&dir, "s-refused"), "dice por qué no escucha");
    let got = lines(&out);
    assert_eq!(got.len(), 1, "{out:?}");
    assert_eq!(got[0]["type"], "pc:stopped");
    assert!(got[0]["reason"].as_str().unwrap().contains("session id"), "{got:?}");
    let pc_dir = dir.join("state").join("pc");
    assert!(!pc_dir.join("s-refused.stopped").exists());
    eventually("se borra lo de la sesión anterior", || !pc_dir.join("s-1.inbox").exists());
}

/// Rotura que atrapa: con el servicio de una versión anterior en marcha, decir
/// que no está corriendo en vez de que hay que reiniciarlo.
#[test]
fn an_older_service_is_told_apart_from_none() {
    let dir = scratch("older");
    std::fs::create_dir_all(dir.join("state")).unwrap();
    std::fs::write(dir.join("state").join("listen.status.json"), json!({ "pid": std::process::id() }).to_string()).unwrap();
    let out = finish(binary(&dir, &["listen", "wait", "--consumer", "shop"]).spawn().unwrap(), "termina");
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("restart"), "{out:?}");
}
