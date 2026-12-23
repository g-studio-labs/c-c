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
use std::time::Duration;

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

/// Keeps this machine's access. Blocks: never call it from a tokio thread.
pub fn store(credential: &PcCredential) -> Result<Stored, String> {
    let text = serde_json::to_string(credential).map_err(|e| e.to_string())?;
    let file = fallback_file().ok_or("no home folder to keep the computer's access in")?;
    if let Some(entry) = entry() {
        if entry.set_password(&text).is_ok() {
            let _ = std::fs::remove_file(&file);
            return Ok(Stored::Keychain);
        }
        // `load` reads the keychain first: an older access left there would win.
        let _ = entry.delete_credential();
    }
    write_private(&file, &text).map_err(|e| format!("could not save the computer's access: {e}"))?;
    Ok(Stored::File)
}

/// The kept access, if any. Blocks, like `store`.
pub fn load() -> Option<PcCredential> {
    let text = entry()
        .and_then(|entry| entry.get_password().ok())
        .or_else(|| std::fs::read_to_string(fallback_file()?).ok())?;
    serde_json::from_str(&text).ok()
}

pub fn forget() {
    if let Some(entry) = entry() {
        let _ = entry.delete_credential();
    }
    if let Some(file) = fallback_file() {
        let _ = std::fs::remove_file(file);
    }
}

/// The session id travels in paths and file names.
fn valid_session(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && !id.starts_with('.') && id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

fn key_file(session: &str) -> Option<PathBuf> {
    Some(crate::update::state_dir()?.join("pc").join(format!("{session}.key")))
}

struct Api {
    client: reqwest::Client,
    credential: PcCredential,
}

struct Refused {
    status: u16,
    code: String,
}

impl Api {
    fn new(credential: PcCredential) -> Result<Api, String> {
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
        "session-gone" => "this session is not listening: run `cac-mcp pc listen` first".into(),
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

#[derive(Default)]
struct Options {
    session: String,
    name: String,
    topic: String,
    primary: bool,
    once: bool,
    to: String,
    words: Vec<String>,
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

/// Registers the session and returns its key.
async fn register(api: &Api, o: &Options) -> Result<Result<String, Refused>, String> {
    let file = key_file(&o.session).ok_or("no home folder to keep the session key in")?;
    let previous = std::fs::read_to_string(&file).ok();
    let body = json!({ "sessionId": o.session, "name": o.name, "topic": o.topic, "primary": o.primary });
    let data = match api.send(reqwest::Method::POST, "/sessions", previous.as_deref(), Some(body)).await? {
        Ok(data) => data,
        Err(refused) => return Ok(Err(refused)),
    };
    let key = data["key"].as_str().filter(|k| !k.is_empty()).ok_or("cac did not give a session key")?.to_string();
    write_private(&file, &key).map_err(|e| format!("could not save the session key: {e}"))?;
    Ok(Ok(key))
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

async fn listen(api: Api, o: Options, out: &mut dyn Write) -> Result<(), String> {
    let mut key = register(&api, &o).await?.map_err(|refused| give_up(&refused, out))?;
    let path = format!("/sessions/{}/next?wait={}", o.session, if o.once { 0 } else { 10 });
    // Already printed: until taken, the server keeps handing it out.
    let mut printed: HashSet<String> = HashSet::new();
    let mut failures = 0u32;
    loop {
        match api.send(reqwest::Method::GET, &path, Some(&key), None).await {
            Ok(Ok(data)) => {
                failures = 0;
                let messages = data["messages"].as_array().cloned().unwrap_or_default();
                let owner = data["owner"].as_str().unwrap_or_default();
                let now: HashSet<String> = messages.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect();
                for message in &messages {
                    if !printed.contains(message["id"].as_str().unwrap_or_default()) {
                        writeln!(out, "{}", line(message, owner, &o.session)).and_then(|()| out.flush()).map_err(|e| e.to_string())?;
                    }
                }
                printed = now;
                if o.once {
                    return Ok(());
                }
                // The server does the waiting; this only avoids a tight loop
                // while something is still untaken.
                tokio::time::sleep(Duration::from_secs(if messages.is_empty() { 1 } else { 5 })).await;
            }
            Ok(Err(refused)) if refused.code == "session-gone" => {
                key = register(&api, &o).await?.map_err(|refused| give_up(&refused, out))?;
            }
            Ok(Err(refused)) => return Err(give_up(&refused, out)),
            Err(e) => {
                if o.once {
                    return Err(e);
                }
                failures += 1;
                if failures == 1 {
                    eprintln!("cac-mcp pc: {e}; retrying");
                }
                tokio::time::sleep(Duration::from_secs(u64::from(failures.min(6)) * 5)).await;
            }
        }
    }
}

async fn take_or_reply(api: Api, command: &str, o: Options) -> Result<String, String> {
    let file = key_file(&o.session).ok_or("no home folder")?;
    let key = std::fs::read_to_string(file).map_err(|_| "this session is not listening: run `cac-mcp pc listen` first")?;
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
    match api.send(reqwest::Method::POST, &path, Some(&key), body).await? {
        Ok(_) => Ok(done.into()),
        Err(refused) => Err(refusal(&refused)),
    }
}

pub fn main(args: &[&str]) -> i32 {
    let Some((&command, rest)) = args.split_first() else {
        eprintln!("cac-mcp pc: {USAGE}");
        return 2;
    };
    let credential = load();
    if command == "status" {
        match credential {
            Some(c) => println!("This computer is linked to cac as «{}».", c.name),
            None => println!("This computer is not linked. Use «Conectar esta PC» in the cac desktop app."),
        }
        return 0;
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
