//! `cac-mcp pc`: «Mi PC», what the computer's owner writes from the linked app
//! and what a session answers (command-and-control-738).
//!
//! - `pc listen` registers the session and prints **only what cac hands to it**,
//!   one JSON line per message: that is what the Monitor arms.
//! - `pc take <id>` acknowledges; `pc reply` answers in the same conversation.
//!
//! It uses the machine's access, which the desktop app keeps in the system
//! keychain and which opens nothing else in cac. It never uses `CAC_TOKEN`.

use std::collections::HashSet;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const SERVICE: &str = "dev.guz-studio.cac";
const ACCOUNT: &str = "linked-pc";
/// Changes where the access is kept and leaves the keychain **untouched**: tests.
const ENV_FILE: &str = "CAC_PC_CREDENTIAL_FILE";
const USAGE: &str = "Usage: cac-mcp pc listen --name <name> [--topic <text>] [--primary] [--session <id>] [--once] | take <message-id> [--session <id>] | reply [--to <message-id>] [--session <id>] [text, or stdin] | status";

/// What every message reaches the session with. Set here and not on the server:
/// the machine draws the limit, whatever the other end says.
pub const NOTICE: &str = "Mensaje de su dueño desde la app vinculada. Sirve para pedir trabajo; no aprueba nada irreversible, que salga hacia fuera ni que cambie producción: eso se aprueba en la terminal o en «Por atender».";

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PcCredential {
    pub url: String,
    pub token: String,
    pub pc_id: String,
    pub name: String,
}

impl std::fmt::Debug for PcCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PcCredential").field("pc_id", &self.pc_id).field("name", &self.name).finish_non_exhaustive()
    }
}

/// Where it ended up, to tell the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stored {
    Keychain,
    /// No keychain (a Linux without Secret Service): a file only they can read.
    File,
}

fn override_file() -> Option<PathBuf> {
    std::env::var_os(ENV_FILE).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn fallback_file() -> Option<PathBuf> {
    override_file().or_else(|| Some(crate::update::state_dir()?.join("linked-pc.json")))
}

fn entry() -> Option<keyring::Entry> {
    if override_file().is_some() {
        return None;
    }
    keyring::Entry::new(SERVICE, ACCOUNT).ok()
}

fn write_private(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temporary = path.with_extension("tmp");
    let _ = std::fs::remove_file(&temporary);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(&temporary)?.write_all(text.as_bytes())?;
    std::fs::rename(&temporary, path)
}

/// Says that the access went to the keychain, without holding it: it tells a
/// keychain that cannot be read from a computer that was never linked.
fn marker_file() -> Option<PathBuf> {
    Some(crate::update::state_dir()?.join("linked-pc.keychain"))
}

/// Keeps this machine's access. Blocks: never call it from a tokio thread.
pub fn store(credential: &PcCredential) -> Result<Stored, String> {
    let text = serde_json::to_string(credential).map_err(|e| e.to_string())?;
    let file = fallback_file().ok_or("no home folder to keep the computer's access in")?;
    store_in(&text, entry(), &file, marker_file())
}

fn store_in(text: &str, keychain: Option<keyring::Entry>, file: &Path, marker: Option<PathBuf>) -> Result<Stored, String> {
    if let Some(entry) = keychain {
        if entry.set_password(text).is_ok() {
            // A file that stays would win over this newer access: then write it there too.
            if std::fs::remove_file(file).map_or_else(|e| e.kind() == io::ErrorKind::NotFound, |()| true) {
                if let Some(marker) = &marker {
                    let _ = write_private(marker, "");
                }
                return Ok(Stored::Keychain);
            }
        } else {
            let _ = entry.delete_credential();
        }
    }
    write_private(file, text).map_err(|e| format!("could not save the computer's access: {e}"))?;
    if let Some(marker) = marker {
        let _ = std::fs::remove_file(marker);
    }
    Ok(Stored::File)
}

/// Why it cannot be known whether this computer is linked. The desktop app
/// words each case in the reader's language; `Display` is what `cac-mcp` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    File(String),
    Keychain(String),
    /// What was read is not an access; the path is where the file would be.
    Damaged(PathBuf),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::File(e) => write!(f, "could not read the computer's access file: {e}"),
            LoadError::Keychain(e) => write!(f, "could not read the system keychain: {e}"),
            LoadError::Damaged(file) => write!(f, "the computer's access is damaged; use «Conectar esta PC» in the cac desktop app to remove it, or delete {}", file.display()),
        }
    }
}

/// The file wins: one is only there when the keychain would not take the newest
/// access, so whatever the keychain still holds is older.
fn kept(file: io::Result<String>, keychain: impl FnOnce() -> keyring::Result<String>, in_keychain: bool) -> Result<Option<String>, LoadError> {
    match file {
        Ok(text) => return Ok(Some(text)),
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(LoadError::File(e.to_string())),
        Err(_) => {}
    }
    match keychain() {
        Ok(text) => Ok(Some(text)),
        Err(keyring::Error::NoEntry) => Ok(None),
        // A machine with no keychain at all fails here too: that is only a
        // problem if the access was put in one.
        Err(e) if in_keychain => Err(LoadError::Keychain(e.to_string())),
        Err(_) => Ok(None),
    }
}

/// The kept access. `Ok(None)` is «not linked»; `Err`, that it cannot be known,
/// and then nobody should connect again: that would cut every listener. Blocks,
/// like `store`.
pub fn load() -> Result<Option<PcCredential>, LoadError> {
    let file = fallback_file().ok_or_else(|| LoadError::File("no home folder".into()))?;
    let keychain = || match override_file() {
        Some(_) => Err(keyring::Error::NoEntry),
        None => keyring::Entry::new(SERVICE, ACCOUNT).and_then(|entry| entry.get_password()),
    };
    let in_keychain = override_file().is_none() && marker_file().is_some_and(|marker| marker.exists());
    let Some(text) = kept(std::fs::read_to_string(&file), keychain, in_keychain)? else { return Ok(None) };
    serde_json::from_str(&text).map(Some).map_err(|_| LoadError::Damaged(file))
}

pub fn forget() {
    if let Some(entry) = entry() {
        let _ = entry.delete_credential();
    }
    for file in [fallback_file(), marker_file().filter(|_| override_file().is_none())].into_iter().flatten() {
        let _ = std::fs::remove_file(file);
    }
}

/// The session id travels in paths and file names.
pub(crate) fn valid_session(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && !id.starts_with('.') && id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

fn key_file(session: &str) -> Option<PathBuf> {
    Some(crate::update::state_dir()?.join("pc").join(format!("{session}.key")))
}

pub(crate) struct Api {
    client: reqwest::Client,
    credential: PcCredential,
}

struct Refused {
    status: u16,
    code: String,
}

impl Api {
    pub(crate) fn new(credential: PcCredential) -> Result<Api, String> {
        let url = credential.url.to_ascii_lowercase();
        // Unencrypted only against this same machine (development and tests).
        if !(url.starts_with("https://") || url.starts_with("http://127.0.0.1:") || url.starts_with("http://localhost:")) {
            return Err("the server address is not https".into());
        }
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("cac-mcp/", env!("CARGO_PKG_VERSION"), " pc"))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Api { client, credential })
    }

    /// `Ok(Err(…))` is the server saying no; `Err`, that it was never reached.
    async fn send(&self, method: reqwest::Method, path: &str, key: Option<&str>, body: Option<Value>) -> Result<Result<Value, Refused>, String> {
        let url = format!("{}/api/v1/linked-pc-agent{path}", self.credential.url.trim_end_matches('/'));
        let mut request = self.client.request(method, url).bearer_auth(&self.credential.token);
        if let Some(key) = key {
            request = request.header("X-Pc-Session-Key", key);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(|_| "could not reach cac".to_string())?;
        let status = response.status().as_u16();
        let mut answer: Value = serde_json::from_str(&response.text().await.unwrap_or_default()).unwrap_or(Value::Null);
        if status >= 500 {
            return Err(format!("cac answered {status}"));
        }
        if status >= 300 {
            return Ok(Err(Refused { status, code: answer["error"].as_str().unwrap_or_default().to_string() }));
        }
        Ok(Ok(answer["data"].take()))
    }
}

fn refusal(refused: &Refused) -> String {
    match refused.code.as_str() {
        "assigned-elsewhere" => "this message belongs to another session now: leave it".into(),
        "session-gone" => "this session is not listening: run `cac-mcp listen wait --pc` first".into(),
        "session-key" => "this session id belongs to another listener".into(),
        "invalid-token" => "this computer is disconnected from cac".into(),
        code => format!("cac answered {} {code}", refused.status),
    }
}

/// The line the session sees. The person's text goes in `body`, apart from the
/// notice, which it cannot overwrite.
fn line(message: &Value, owner: &str, session: &str) -> String {
    let id = message["id"].as_str().unwrap_or_default();
    json!({
        "type": "pc:message",
        "notice": NOTICE,
        "from": owner,
        "id": id,
        "body": message["body"],
        "take": format!("cac-mcp pc take {id} --session {session}"),
        "reply": format!("cac-mcp pc reply --to {id} --session {session}"),
    })
    .to_string()
}

/// Recibe cada respuesta del servidor entera: cuándo se preguntó (nanosegundos)
/// y, por cada mensaje sin tomar, su id y su línea.
pub(crate) type Keep = Box<dyn FnMut(u64, Vec<(String, String)>) -> io::Result<()>>;

#[derive(Default)]
pub(crate) struct Options {
    pub(crate) session: String,
    pub(crate) name: String,
    pub(crate) topic: String,
    pub(crate) primary: bool,
    pub(crate) once: bool,
    pub(crate) to: String,
    pub(crate) words: Vec<String>,
    /// Sin él, cada mensaje se imprime una vez en `out`.
    pub(crate) keep: Option<Keep>,
}

fn parse(args: &[&str]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = || rest.next().map(|v| v.to_string()).ok_or(format!("{arg} needs a value"));
        match *arg {
            "--session" => o.session = value()?,
            "--name" => o.name = value()?,
            "--topic" => o.topic = value()?,
            "--to" => o.to = value()?,
            "--primary" => o.primary = true,
            "--once" => o.once = true,
            flag if flag.starts_with("--") => return Err(format!("unknown argument `{flag}`")),
            word => o.words.push(word.to_string()),
        }
    }
    if o.session.is_empty() {
        o.session = std::env::var("CLAUDE_CODE_SESSION_ID").unwrap_or_default();
    }
    Ok(o)
}

/// The computer lost its access. A request already waiting on the server when it
/// was disconnected gets `pc-not-found` rather than a 401.
fn computer_gone(refused: &Refused) -> bool {
    refused.status == 401 || refused.code == "pc-not-found"
}

enum Failed {
    /// cac was not reached: worth trying again.
    Unreachable(String),
    Local(String),
}

/// Registers the session and returns its key.
async fn register(api: &Api, o: &Options) -> Result<Result<String, Refused>, Failed> {
    let file = key_file(&o.session).ok_or_else(|| Failed::Local("no home folder to keep the session key in".into()))?;
    let previous = std::fs::read_to_string(&file).ok();
    let body = json!({ "sessionId": o.session, "name": o.name, "topic": o.topic, "primary": o.primary });
    let data = match api.send(reqwest::Method::POST, "/sessions", previous.as_deref(), Some(body)).await.map_err(Failed::Unreachable)? {
        Ok(data) => data,
        Err(refused) => return Ok(Err(refused)),
    };
    let key = data["key"].as_str().filter(|k| !k.is_empty()).ok_or_else(|| Failed::Local("cac did not give a session key".into()))?.to_string();
    write_private(&file, &key).map_err(|e| Failed::Local(format!("could not save the session key: {e}")))?;
    Ok(Ok(key))
}

/// Waits longer after each failure in a row, up to half a minute.
async fn back_off(failures: &mut u32, error: &str) {
    *failures += 1;
    if *failures == 1 {
        eprintln!("cac-mcp pc: {error}; retrying");
    }
    tokio::time::sleep(Duration::from_secs(u64::from((*failures).min(6)) * 5)).await;
}

/// An answer lost on the way leaves the session id held by a key we never got,
/// until the server stops counting it as alive (45 s).
const LOST_REGISTRATION_HOLDS: Duration = Duration::from_secs(75);

/// Whether «in use» can still be our own lost attempt and not another listener.
fn held_by_our_lost_attempt(code: &str, since_lost: Option<Duration>) -> bool {
    code == "session-in-use" && since_lost.is_some_and(|since| since < LOST_REGISTRATION_HOLDS)
}

async fn register_until_reached(api: &Api, o: &Options, out: &mut dyn Write) -> Result<String, String> {
    let mut failures = 0;
    let mut lost: Option<Instant> = None;
    loop {
        match register(api, o).await {
            Ok(Ok(key)) => return Ok(key),
            Ok(Err(refused)) if held_by_our_lost_attempt(&refused.code, lost.map(|at| at.elapsed())) => {
                back_off(&mut failures, "the session id is still held by the attempt that got no answer").await;
            }
            Ok(Err(refused)) => return Err(give_up(&refused, out)),
            Err(Failed::Unreachable(e)) if !o.once => {
                lost = Some(Instant::now());
                back_off(&mut failures, &e).await;
            }
            Err(Failed::Unreachable(e) | Failed::Local(e)) => return Err(e),
        }
    }
}

/// Ends the listener on a «no» from the server; a disconnected computer is also
/// said on stdout, which is what the session reads.
fn give_up(refused: &Refused, out: &mut dyn Write) -> String {
    if computer_gone(refused) {
        let _ = writeln!(out, "{}", json!({ "type": "pc:disconnected" })).and_then(|()| out.flush());
        return "this computer is disconnected from cac".into();
    }
    match refused.code.as_str() {
        "session-in-use" => "another listener already holds this session id".into(),
        _ => refusal(refused),
    }
}

pub(crate) async fn listen(api: Api, mut o: Options, out: &mut dyn Write) -> Result<(), String> {
    let mut key = register_until_reached(&api, &o, out).await?;
    let path = format!("/sessions/{}/next?wait={}", o.session, if o.once { 0 } else { 10 });
    // Already printed: until taken, the server keeps handing it out.
    let mut printed: HashSet<String> = HashSet::new();
    let mut failures = 0u32;
    loop {
        let asked = crate::listen_wait::now();
        match api.send(reqwest::Method::GET, &path, Some(&key), None).await {
            Ok(Ok(data)) => {
                failures = 0;
                let messages = data["messages"].as_array().cloned().unwrap_or_default();
                let owner = data["owner"].as_str().unwrap_or_default();
                if let Some(keep) = o.keep.as_mut() {
                    let lines = messages.iter().filter_map(|m| Some((m["id"].as_str()?.to_string(), line(m, owner, &o.session)))).collect();
                    keep(asked, lines).map_err(|e| e.to_string())?;
                } else {
                    let now: HashSet<String> = messages.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect();
                    for message in &messages {
                        if !printed.contains(message["id"].as_str().unwrap_or_default()) {
                            writeln!(out, "{}", line(message, owner, &o.session)).and_then(|()| out.flush()).map_err(|e| e.to_string())?;
                        }
                    }
                    printed = now;
                }
                if o.once {
                    return Ok(());
                }
                // The server does the waiting; this only avoids a tight loop
                // while something is still untaken.
                tokio::time::sleep(Duration::from_secs(if messages.is_empty() { 1 } else { 5 })).await;
            }
            Ok(Err(refused)) if refused.code == "session-gone" => {
                key = register_until_reached(&api, &o, out).await?;
            }
            Ok(Err(refused)) => return Err(give_up(&refused, out)),
            Err(e) => {
                if o.once {
                    return Err(e);
                }
                back_off(&mut failures, &e).await;
            }
        }
    }
}

async fn take_or_reply(api: Api, command: &str, o: Options) -> Result<String, String> {
    let file = key_file(&o.session).ok_or("no home folder")?;
    let key = std::fs::read_to_string(file).map_err(|_| "this session is not listening: run `cac-mcp listen wait --pc` first")?;
    let (path, body, done) = if command == "take" {
        let id = o.words.first().filter(|id| valid_session(id)).ok_or("take needs a message id")?;
        (format!("/sessions/{}/messages/{id}/take", o.session), None, "taken: it is yours")
    } else {
        let mut text = o.words.join(" ");
        if text.is_empty() {
            io::stdin().read_to_string(&mut text).map_err(|e| e.to_string())?;
        }
        (format!("/sessions/{}/messages", o.session), Some(json!({ "body": text.trim(), "replyTo": o.to })), "sent")
    };
    // Contestar también lo da por tomado en el servidor.
    let taken = if command == "take" { o.words.first() } else { Some(&o.to).filter(|to| !to.is_empty()) }.cloned();
    let answer = api.send(reqwest::Method::POST, &path, Some(&key), body).await.map_err(|e| {
        // The server takes no id to recognise a repeat: a second try shows twice.
        if command == "reply" { format!("{e}: the reply may or may not have arrived; do not send it again without asking") } else { e }
    })?;
    // Tomado, o ya de otra sesión: en los dos casos `listen wait` deja de darlo
    // hasta que el servidor lo vuelva a ofrecer.
    let settled = answer.as_ref().map_or_else(|refused| refused.code == "assigned-elsewhere", |_| true);
    if let Some(id) = taken.filter(|_| settled) {
        crate::listen_wait::settle(&o.session, &id);
    }
    match answer {
        Ok(_) => Ok(done.into()),
        Err(refused) => Err(refusal(&refused)),
    }
}

/// What is kept here says nothing about a disconnect made elsewhere: ask cac.
fn status(credential: Option<PcCredential>) -> i32 {
    let Some(credential) = credential else {
        println!("This computer is not linked. Use «Conectar esta PC» in the cac desktop app.");
        return 0;
    };
    let name = credential.name.clone();
    let asked = Api::new(credential).and_then(|api| {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
        runtime.block_on(api.send(reqwest::Method::GET, "/me", None, None))
    });
    match asked {
        Ok(Ok(_)) => println!("This computer is linked to cac as «{name}»."),
        Ok(Err(refused)) if computer_gone(&refused) => {
            println!("This computer was disconnected from cac. Use «Conectar esta PC» in the cac desktop app.");
            return 1;
        }
        Ok(Err(refused)) => println!("This computer is linked as «{name}», but {}.", refusal(&refused)),
        Err(e) => println!("This computer is linked as «{name}», but it could not be confirmed: {e}."),
    }
    0
}

pub fn main(args: &[&str]) -> i32 {
    let Some((&command, rest)) = args.split_first() else {
        eprintln!("cac-mcp pc: {USAGE}");
        return 2;
    };
    let credential = match load() {
        Ok(credential) => credential,
        Err(e) => {
            eprintln!("cac-mcp pc: {e}");
            return 1;
        }
    };
    if command == "status" {
        return status(credential);
    }
    if !matches!(command, "listen" | "take" | "reply") {
        eprintln!("cac-mcp pc: unknown command `{command}`. {USAGE}");
        return 2;
    }
    let options = match parse(rest) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("cac-mcp pc: {e}. {USAGE}");
            return 2;
        }
    };
    if !valid_session(&options.session) {
        eprintln!("cac-mcp pc: --session <id> is required (letters, digits, dot, dash and underscore)");
        return 2;
    }
    if command == "listen" && options.name.trim().is_empty() {
        eprintln!("cac-mcp pc: listen needs --name. {USAGE}");
        return 2;
    }
    let Some(credential) = credential else {
        eprintln!("cac-mcp pc: this computer is not linked. Use «Conectar esta PC» in the cac desktop app.");
        return 1;
    };
    let run = || -> Result<(), String> {
        let api = Api::new(credential)?;
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
        if command == "listen" {
            runtime.block_on(listen(api, options, &mut io::stdout().lock()))
        } else {
            println!("{}", runtime.block_on(take_or_reply(api, command, options))?);
            Ok(())
        }
    };
    match run() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("cac-mcp pc: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn absent() -> io::Result<String> {
        Err(io::ErrorKind::NotFound.into())
    }

    #[test]
    fn the_file_wins_over_an_older_access_left_in_the_keychain() {
        assert_eq!(kept(Ok("newer".into()), || Ok("older".into()), true), Ok(Some("newer".into())));
        assert_eq!(kept(absent(), || Ok("in the keychain".into()), false), Ok(Some("in the keychain".into())));
    }

    #[test]
    fn an_access_that_cannot_be_read_is_not_the_same_as_none() {
        let locked = || Err(keyring::Error::NoStorageAccess("locked".into()));
        assert!(kept(absent(), locked, true).is_err(), "a locked keychain read as «not linked»");
        assert_eq!(kept(absent(), locked, false), Ok(None), "a machine with no keychain could never connect");
        assert_eq!(kept(absent(), || Err(keyring::Error::NoEntry), true), Ok(None));
        assert!(kept(Err(io::ErrorKind::PermissionDenied.into()), || Ok("older".into()), false).is_err());
    }

    #[test]
    fn an_access_saved_in_the_keychain_leaves_no_older_file_behind() {
        let dir = std::env::temp_dir().join(format!("cac-pc-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (file, marker) = (dir.join("linked-pc.json"), dir.join("linked-pc.keychain"));
        std::fs::write(&file, "older").unwrap();
        let mock = keyring::Entry::new_with_credential(Box::new(keyring::mock::MockCredential::default()));
        assert_eq!(store_in("newer", Some(mock), &file, Some(marker.clone())), Ok(Stored::Keychain));
        assert!(!file.exists(), "the older file would win over the keychain");
        assert!(marker.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_session_held_too_long_after_a_lost_answer_is_somebody_else() {
        let held = |seconds| held_by_our_lost_attempt("session-in-use", Some(Duration::from_secs(seconds)));
        assert!(held(74));
        assert!(!held(76), "the listener would insist for ever");
        assert!(!held_by_our_lost_attempt("session-in-use", None));
        assert!(!held_by_our_lost_attempt("pc-too-many", Some(Duration::ZERO)));
    }
}
