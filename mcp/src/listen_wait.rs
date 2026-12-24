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
use std::collections::{HashMap, HashSet};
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

/// Lo dicho a la sesión que todavía no se tomó, una vez cada uno. El servicio
/// sólo añade al final y `take` sólo apunta: nadie reescribe.
fn pending(state: &Path, session: &str) -> Vec<(String, String)> {
    let taken: HashSet<String> = fs::read_to_string(pc_file(state, session, "taken")).unwrap_or_default().lines().map(String::from).collect();
    let mut seen = HashSet::new();
    fs::read_to_string(pc_file(state, session, "inbox"))
        .unwrap_or_default()
        .split_inclusive('\n')
        // La última línea puede estar a medio escribir.
        .filter(|line| line.ends_with('\n'))
        .filter_map(|line| {
            let id = serde_json::from_str::<Value>(line).ok()?["id"].as_str()?.to_string();
            (!taken.contains(&id) && seen.insert(id.clone())).then(|| (id, line.to_string()))
        })
        .collect()
}

fn append(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut options = fs::OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(text.as_bytes())
}

/// `pc take`: ese mensaje ya no está pendiente para la sesión.
pub(crate) fn mark_taken(session: &str, id: &str) {
    if let Some(state) = crate::update::state_dir() {
        let _ = append(&pc_file(&state, session, "taken"), &format!("{id}\n"));
    }
}

// ── El lado del servicio ────────────────────────────────────────────────────

struct Inbox(PathBuf, Vec<u8>);

impl Write for Inbox {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.1.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    /// Líneas enteras de una vez: quien lee no ve media.
    fn flush(&mut self) -> io::Result<()> {
        let text = String::from_utf8_lossy(&std::mem::take(&mut self.1)).into_owned();
        append(&self.0, &text)
    }
}

struct Listening {
    want: Want,
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

/// Registra la sesión y le va dejando sus mensajes hasta que se le pida parar.
/// Un «no» del servidor se le dice a la sesión y se deja de intentar.
fn listen_for(state: PathBuf, session: String, want: Want, stop: Arc<AtomicBool>) {
    let inbox = pc_file(&state, &session, "inbox");
    let run = || -> Result<(), String> {
        let credential = pc::load().map_err(|e| e.to_string())?.ok_or("this computer is not linked")?;
        let api = pc::Api::new(credential)?;
        let options = pc::Options { session: session.clone(), name: want.name.clone(), topic: want.topic.clone(), primary: want.primary, ..Default::default() };
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
        let mut out = Inbox(inbox.clone(), Vec::new());
        runtime.block_on(async {
            tokio::select! {
                done = pc::listen(api, options, &mut out) => done,
                () = async {
                    while !stop.load(Ordering::Relaxed) {
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                } => Ok(()),
            }
        })
    };
    if let Err(reason) = run() {
        let id = format!("stopped-{}", SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default());
        let _ = append(&inbox, &format!("{}\n", json!({ "type": "pc:stopped", "id": id, "reason": reason })));
        let _ = fs::remove_file(pc_file(&state, &session, "want.json"));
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

fn keep(state: &Path, listening: &mut HashMap<String, Listening>) {
    let _ = listen::write_atomic(&state.join(ALIVE), &json!({ "pid": std::process::id() }));
    let mut wants = wanted(state);
    wants.retain(|session, want| {
        let lives = alive(&want.owner);
        if !lives {
            for kind in ["want.json", "inbox", "taken"] {
                let _ = fs::remove_file(pc_file(state, session, kind));
            }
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

/// Apunta que esta sesión escucha «Mi PC». Un proceso de Claude Code tiene una
/// sesión cada vez: la que dejó atrás (`/clear`) deja de escuchar.
fn ask_to_listen(state: &Path, asked: &Asked, owner: Owner) -> Result<(), String> {
    for (session, want) in wanted(state) {
        if session != asked.session && want.owner == owner {
            let _ = fs::remove_file(pc_file(state, &session, "want.json"));
        }
    }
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
        return Err("the listener service is not running: install it with `cac-mcp listen install` (or leave `cac-mcp listen run` open)".into());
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
    let keep_waiting = || {
        !printed.get() && !(asked.pc && !pending(state, &asked.session).is_empty()) && owner.as_ref().map_or(true, alive)
    };
    let gone = |e: io::Error| if e.kind() == io::ErrorKind::BrokenPipe { Ok(()) } else { Err(e.to_string()) };
    if let Err(e) = listen::follow(events, state, &asked.consumer, &asked.filter, false, &mut out, Duration::from_millis(500), &keep_waiting) {
        return gone(e);
    }
    if asked.pc {
        for (id, line) in pending(state, &asked.session) {
            if let Err(e) = out.write_all(line.as_bytes()).and_then(|()| out.flush()) {
                return gone(e);
            }
            // Un aviso de que se dejó de escuchar se da una vez; un mensaje,
            // hasta que se toma.
            if id.starts_with("stopped-") {
                mark_taken(&asked.session, &id);
            }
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
