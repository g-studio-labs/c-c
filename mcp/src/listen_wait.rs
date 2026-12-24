//! `cac-mcp listen wait`: la sesión espera sin caducar lo nuevo de cac y de
//! «Mi PC», y el proceso termina en cuanto llega algo (command-and-control-761).
//! Corriendo en segundo plano, una sesión en reposo no gasta ningún turno.
//!
//! «Mi PC» lo mantiene el servicio (`listen run`), no esta orden: mientras la
//! sesión trabaja no hay ningún `wait` en marcha, y la app tiene que seguir
//! diciendo que escucha. `wait --pc` sólo apunta qué sesión quiere escuchar y
//! de qué proceso depende; el servicio la registra, deja sus mensajes en un
//! fichero y la suelta cuando ese proceso termina.

use std::cell::Cell;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{listen, pc};

const USAGE: &str = "Usage: cac-mcp listen wait --consumer <name> [--pc [--name <name>] [--topic <text>] [--primary] [--session <id>]] [--project <id|name>] [--type <type>] [--mine]";
const ALIVE: &str = "listen.alive";
/// El servicio marca que vive cada segundo; más viejo que esto, no está.
const ALIVE_FRESH: Duration = Duration::from_secs(10);
/// Lo que se le espera al arrancar: una actualización lo reinicia.
const ALIVE_GRACE: Duration = Duration::from_secs(10);

/// El proceso del que depende una sesión. La hora de arranque distingue un pid
/// reutilizado.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Owner {
    pid: u32,
    started: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Want {
    name: String,
    topic: String,
    primary: bool,
    owner: Owner,
}

fn pc_file(state: &Path, session: &str, kind: &str) -> PathBuf {
    state.join("pc").join(format!("{session}.{kind}"))
}

// ── Quién es la sesión ──────────────────────────────────────────────────────

struct Process {
    parent: u32,
    started: String,
    name: String,
}

#[cfg(target_os = "linux")]
fn process(pid: u32) -> Option<Process> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (head, tail) = stat.rsplit_once(')')?;
    let fields: Vec<&str> = tail.split_whitespace().collect();
    // Un zombi ya terminó.
    if *fields.first()? == "Z" {
        return None;
    }
    Some(Process {
        parent: fields.get(1)?.parse().ok()?,
        started: fields.get(19)?.to_string(),
        name: head.split_once('(')?.1.to_string(),
    })
}

#[cfg(all(unix, not(target_os = "linux")))]
fn process(pid: u32) -> Option<Process> {
    let out = crate::host::command("ps").args(["-o", "ppid=,lstart=,comm=", "-p", &pid.to_string()]).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut words = text.split_whitespace();
    let parent = words.next()?.parse().ok()?;
    let started: Vec<&str> = words.by_ref().take(5).collect();
    let name = words.collect::<Vec<_>>().join(" ");
    Some(Process { parent, started: started.join(" "), name })
}

#[cfg(not(unix))]
fn process(_: u32) -> Option<Process> {
    None
}

/// Los programas que sólo corren la orden: mueren con ella y no son la sesión.
fn runs_a_command(name: &str) -> bool {
    let base = name.rsplit('/').next().unwrap_or(name).trim_start_matches('-');
    matches!(base, "sh" | "bash" | "zsh" | "dash" | "fish" | "ksh" | "env" | "timeout" | "nice" | "nohup" | "setsid")
}

/// El primer antepasado que no es un shell: el proceso de Claude Code. Sin
/// ninguno (lanzado desde un terminal), el padre.
#[cfg(unix)]
fn owner() -> Option<Owner> {
    let parent = std::os::unix::process::parent_id();
    let mut pid = parent;
    while pid > 1 {
        let Some(found) = process(pid) else { break };
        if !runs_a_command(&found.name) {
            return Some(Owner { pid, started: found.started });
        }
        pid = found.parent;
    }
    process(parent).map(|p| Owner { pid: parent, started: p.started })
}

#[cfg(not(unix))]
fn owner() -> Option<Owner> {
    None
}

fn alive(owner: &Owner) -> bool {
    process(owner.pid).is_some_and(|p| p.started == owner.started)
}

// ── Lo pendiente de «Mi PC» ─────────────────────────────────────────────────

/// La última respuesta del servidor para una sesión. Manda él: lo que vuelve a
/// ofrecer se vuelve a dar.
#[derive(Default, Serialize, Deserialize)]
struct Offered {
    asked: u64,
    lines: Vec<(String, String)>,
}

pub(crate) fn now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or_default()
}

/// Lo que ofrece el servidor y la sesión no ha tomado ni contestado **después**
/// de esa pregunta: una respuesta anterior a un `take` todavía lo lista.
fn pending(state: &Path, session: &str) -> Vec<(String, String)> {
    let offered: Offered = fs::read_to_string(pc_file(state, session, "inbox")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let settled: HashMap<String, u64> = fs::read_to_string(pc_file(state, session, "taken"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.split_once(' ').and_then(|(id, at)| Some((id.to_string(), at.parse().ok()?))))
        .collect();
    offered.lines.into_iter().filter(|(id, _)| settled.get(id).map_or(true, |at| offered.asked > *at)).collect()
}

/// `pc take` y `pc reply`: hasta que el servidor lo vuelva a ofrecer, ese
/// mensaje ya no está pendiente.
pub(crate) fn settle(session: &str, id: &str) {
    let Some(state) = crate::update::state_dir() else { return };
    let path = pc_file(&state, session, "taken");
    let mut options = fs::OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let _ = options.open(path).and_then(|mut file| writeln!(file, "{id} {}", now()));
}

fn forget(state: &Path, session: &str, kinds: &[&str]) {
    for kind in kinds {
        let _ = fs::remove_file(pc_file(state, session, kind));
    }
}

// ── El lado del servicio ────────────────────────────────────────────────────

struct Listening {
    want: Want,
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

/// Registra la sesión y va dejando lo que se le ofrece hasta que se le pida
/// parar. Un «no» del servidor se le dice a la sesión y se deja de intentar.
fn listen_for(state: PathBuf, session: String, want: Want, stop: Arc<AtomicBool>) {
    let inbox = pc_file(&state, &session, "inbox");
    let run = || -> Result<(), String> {
        let credential = pc::load().map_err(|e| e.to_string())?.ok_or("this computer is not linked")?;
        let api = pc::Api::new(credential)?;
        let keep: pc::Keep = Box::new(move |asked, lines| {
            let value = serde_json::to_value(Offered { asked, lines }).map_err(io::Error::other)?;
            listen::write_atomic(&inbox, &value)
        });
        let options = pc::Options {
            session: session.clone(),
            name: want.name.clone(),
            topic: want.topic.clone(),
            primary: want.primary,
            keep: Some(keep),
            ..Default::default()
        };
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
        let mut silent = io::sink();
        runtime.block_on(async {
            tokio::select! {
                done = pc::listen(api, options, &mut silent) => done,
                () = async {
                    while !stop.load(Ordering::Relaxed) {
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                } => Ok(()),
            }
        })
    };
    if let Err(reason) = run() {
        let said = json!({ "type": "pc:stopped", "reason": reason });
        let _ = listen::write_atomic(&pc_file(&state, &session, "stopped"), &said);
        forget(&state, &session, &["want.json", "inbox"]);
    }
}

fn wanted(state: &Path) -> HashMap<String, Want> {
    fs::read_dir(state.join("pc"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let session = entry.file_name().to_str()?.strip_suffix(".want.json")?.to_string();
            let want = serde_json::from_str(&fs::read_to_string(entry.path()).ok()?).ok()?;
            pc::valid_session(&session).then_some((session, want))
        })
        .collect()
}

/// Sólo cambia la hora del fichero: escribirlo de nuevo cada segundo forzaría
/// un viaje al disco.
fn mark_alive(path: &Path) {
    let touched = fs::OpenOptions::new().write(true).open(path).and_then(|file| file.set_modified(SystemTime::now()));
    if touched.is_err() {
        let _ = listen::write_atomic(path, &json!({ "pid": std::process::id() }));
    }
}

fn keep(state: &Path, listening: &mut HashMap<String, Listening>) {
    mark_alive(&state.join(ALIVE));
    let mut wants = wanted(state);
    wants.retain(|session, want| {
        let lives = alive(&want.owner);
        if !lives {
            forget(state, session, &["want.json", "inbox", "taken", "stopped"]);
        }
        lives
    });
    listening.retain(|session, running| {
        let same = wants.get(session).is_some_and(|w| (&w.name, &w.topic, w.primary) == (&running.want.name, &running.want.topic, running.want.primary));
        if !same {
            running.stop.store(true, Ordering::Relaxed);
        }
        // El que se para sigue en la lista hasta que termina: dos registros a
        // la vez de la misma sesión se pelearían por la llave.
        !running.thread.is_finished()
    });
    // Lo que dejó una sesión que ya no pide escuchar.
    for entry in fs::read_dir(state.join("pc")).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(session) = name.strip_suffix(".inbox").or_else(|| name.strip_suffix(".taken")) else { continue };
        if !wants.contains_key(session) && !listening.contains_key(session) {
            let _ = fs::remove_file(entry.path());
        }
    }
    for (session, want) in wants {
        listening.entry(session.clone()).or_insert_with(|| {
            let stop = Arc::new(AtomicBool::new(false));
            let (state, asked, flag) = (state.to_path_buf(), want.clone(), stop.clone());
            let thread = std::thread::spawn(move || listen_for(state, session, asked, flag));
            Listening { want, stop, thread }
        });
    }
}

/// Lo que `listen run` hace además de escribir eventos, en su hilo.
pub(crate) fn serve(state: PathBuf) {
    std::thread::spawn(move || {
        let mut listening = HashMap::new();
        loop {
            keep(&state, &mut listening);
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

// ── La orden ────────────────────────────────────────────────────────────────

#[derive(Default)]
struct Asked {
    consumer: String,
    filter: listen::Filter,
    pc: bool,
    name: String,
    topic: String,
    primary: bool,
    session: String,
}

fn parse(args: &[&str]) -> Result<Asked, String> {
    let mut asked = Asked::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = || rest.next().map(|v| v.to_string()).ok_or(format!("{arg} needs a value"));
        match *arg {
            "--consumer" => asked.consumer = value()?,
            "--project" => asked.filter.projects.extend(value()?.split(',').map(|v| v.trim().to_string()).filter(|v| !v.is_empty())),
            "--type" => asked.filter.types.extend(value()?.split(',').map(|v| v.trim().to_string()).filter(|v| !v.is_empty())),
            "--mine" => asked.filter.mine = true,
            "--pc" => asked.pc = true,
            "--name" => asked.name = value()?,
            "--topic" => asked.topic = value()?,
            "--primary" => asked.primary = true,
            "--session" => asked.session = value()?,
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    if !listen::valid_consumer(&asked.consumer) {
        return Err("--consumer <name> is required: letters, digits, dot, dash and underscore".into());
    }
    if asked.session.is_empty() {
        asked.session = std::env::var("CLAUDE_CODE_SESSION_ID").unwrap_or_default();
    }
    if asked.pc && !pc::valid_session(&asked.session) {
        return Err("--pc needs --session <id> (or CLAUDE_CODE_SESSION_ID)".into());
    }
    if asked.name.is_empty() {
        asked.name = asked.consumer.clone();
    }
    Ok(asked)
}

fn service_is_alive(state: &Path) -> bool {
    let fresh = || {
        fs::metadata(state.join(ALIVE))
            .and_then(|m| m.modified())
            .is_ok_and(|at| at.elapsed().map_or(true, |age| age < ALIVE_FRESH))
    };
    let deadline = Instant::now() + ALIVE_GRACE;
    while !fresh() {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    true
}

/// Uno que escribe eventos (dejó su estado y su proceso vive) pero no marca que
/// vive: es anterior a `wait`.
fn an_older_service_runs(state: &Path) -> bool {
    let status = fs::read_to_string(listen::status_file(state)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
    status.and_then(|s| s["pid"].as_u64()).is_some_and(|pid| process(pid as u32).is_some())
}

/// Apunta que esta sesión escucha «Mi PC». Un proceso de Claude Code tiene una
/// sesión cada vez: la que dejó atrás (`/clear`) deja de escuchar.
fn ask_to_listen(state: &Path, asked: &Asked, owner: Owner) -> Result<(), String> {
    for (session, want) in wanted(state) {
        if session != asked.session && want.owner == owner {
            forget(state, &session, &["want.json", "stopped"]);
        }
    }
    // Una petición nueva empieza limpia: lo de una escucha anterior es viejo.
    if !wanted(state).contains_key(&asked.session) {
        forget(state, &asked.session, &["inbox"]);
    }
    forget(state, &asked.session, &["stopped"]);
    let want = Want { name: asked.name.clone(), topic: asked.topic.clone(), primary: asked.primary, owner };
    let value = serde_json::to_value(want).map_err(|e| e.to_string())?;
    listen::write_atomic(&pc_file(state, &asked.session, "want.json"), &value).map_err(|e| format!("could not write the request to listen: {e}"))
}

/// Dice si algo se escribió, que es cuando hay que volver.
struct Noting<'a, W: Write>(W, &'a Cell<bool>);

impl<W: Write> Write for Noting<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.1.set(true);
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

fn wait(asked: &Asked, events: &Path, state: &Path) -> Result<(), String> {
    if !service_is_alive(state) {
        return Err(if an_older_service_runs(state) {
            "the running listener service is from an earlier version: restart it with `cac-mcp listen uninstall` and `cac-mcp listen install`".into()
        } else {
            "the listener service is not running: install it with `cac-mcp listen install` (or leave `cac-mcp listen run` open)".into()
        });
    }
    let owner = owner();
    if asked.pc {
        if pc::load().map_err(|e| e.to_string())?.is_none() {
            return Err("this computer is not linked. Use «Conectar esta PC» in the cac desktop app".into());
        }
        let owner = owner.clone().ok_or("«Mi PC» can only be listened to on Linux and macOS")?;
        ask_to_listen(state, asked, owner)?;
    }
    let printed = Cell::new(false);
    let stdout = io::stdout();
    let mut out = Noting(stdout.lock(), &printed);
    let stopped = pc_file(state, &asked.session, "stopped");
    let keep_waiting = || {
        let said = asked.pc && (stopped.exists() || !pending(state, &asked.session).is_empty());
        !printed.get() && !said && owner.as_ref().map_or(true, alive)
    };
    let gone = |e: io::Error| if e.kind() == io::ErrorKind::BrokenPipe { Ok(()) } else { Err(e.to_string()) };
    if let Err(e) = listen::follow(events, state, &asked.consumer, &asked.filter, false, &mut out, Duration::from_millis(500), &keep_waiting) {
        return gone(e);
    }
    if asked.pc {
        for (_, line) in pending(state, &asked.session) {
            if let Err(e) = writeln!(out, "{line}").and_then(|()| out.flush()) {
                return gone(e);
            }
        }
        // Que se dejó de escuchar se dice una vez.
        if let Ok(said) = fs::read_to_string(&stopped) {
            let said = serde_json::from_str::<Value>(&said).map_err(|e| e.to_string())?;
            if let Err(e) = writeln!(out, "{said}").and_then(|()| out.flush()) {
                return gone(e);
            }
            let _ = fs::remove_file(&stopped);
        }
    }
    Ok(())
}

pub fn main(args: &[&str]) -> i32 {
    let asked = match parse(args) {
        Ok(asked) => asked,
        Err(e) => {
            eprintln!("cac-mcp listen: {e}. {USAGE}");
            return 2;
        }
    };
    let (events, state) = match listen::dirs() {
        Ok(found) => found,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    match wait(&asked, &events, &state) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("cac-mcp listen: {e}");
            1
        }
    }
}
