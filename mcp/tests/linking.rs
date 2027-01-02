//! La liga de una carpeta no se presta a un repo que git no puede leer: el
//! binario de verdad contra un cac de mentira (command-and-control-760). Las
//! sondas de la revisión; los hooks tienen las suyas en `hooks_test.py`.
#![cfg(unix)]

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};

/// «Alfa» es el espacio de la carpeta; «Beta», el que cac ata a `beta/app`
/// cuando `bound`.
fn fake_cac(bound: Arc<Mutex<bool>>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let log = Arc::new(Mutex::new(Vec::new()));
    let seen = log.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
            let mut header = String::new();
            while reader.read_line(&mut header).unwrap_or(0) > 0 && !header.trim().is_empty() {
                header.clear();
            }
            seen.lock().unwrap().push(path.clone());
            let space = |id: &str, name: &str| json!({ "space": { "id": format!("s-{id}"), "name": name, "orgId": format!("o-{id}") }, "nodes": [] });
            let (status, data) = if path.starts_with("/api/v1/context?spaceId=s-alfa") {
                ("200 OK", space("alfa", "Alfa"))
            } else if path.starts_with("/api/v1/context?spaceId=s-beta") || (path.starts_with("/api/v1/context?repo=beta%2Fapp") && *bound.lock().unwrap()) {
                ("200 OK", space("beta", "Beta"))
            } else if path.starts_with("/api/v1/context?") {
                ("404 Not Found", Value::Null)
            } else if path.starts_with("/api/v1/organizations") {
                ("200 OK", json!([]))
            } else {
                ("200 OK", json!({ "tasks": [], "notes": [], "docs": [] }))
            };
            let body = json!({ "success": status.starts_with("200"), "data": data, "error": "context-repo-not-linked" }).to_string();
            let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    (url, log)
}

struct World {
    top: PathBuf,
    url: String,
    log: Arc<Mutex<Vec<String>>>,
    bound: Arc<Mutex<bool>>,
}

impl World {
    /// Una carpeta ligada a «Alfa» con un repo de «Beta» dentro y otra de
    /// worktrees sobre `.bare`.
    fn new(name: &str) -> World {
        let top = std::env::temp_dir().join(format!("cac-mcp-linking-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        std::fs::create_dir_all(top.join("home/work/notes")).unwrap();
        let top = top.canonicalize().unwrap();
        let bound = Arc::new(Mutex::new(false));
        let (url, log) = fake_cac(bound.clone());
        let world = World { top, url, log, bound };
        let repo = world.repo();
        std::fs::create_dir_all(&repo).unwrap();
        world.git(&repo, &["init", "-q"]);
        world.git(&repo, &["commit", "-q", "--allow-empty", "-m", "x"]);
        world.git(&repo, &["remote", "add", "origin", "git@github.com:beta/app.git"]);
        let bare = world.work().join("trees/.bare");
        world.git(&world.work(), &["clone", "-q", "--bare", repo.to_str().unwrap(), bare.to_str().unwrap()]);
        std::fs::write(world.work().join("trees/.git"), "gitdir: ./.bare\n").unwrap();
        world
    }

    fn work(&self) -> PathBuf {
        self.top.join("home/work")
    }

    fn repo(&self) -> PathBuf {
        self.work().join("beta")
    }

    fn git(&self, dir: &Path, args: &[&str]) {
        let done = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=x", "-c", "user.email=x@example.test", "-c", "commit.gpgsign=false"])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        assert!(done.status.success(), "{args:?}: {}", String::from_utf8_lossy(&done.stderr));
    }

    /// Un `git` que hace otra cosa, delante en el PATH.
    fn path_with(&self, script: &str) -> String {
        let dir = self.top.join("fake-bin");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("git"), format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(dir.join("git"), std::fs::Permissions::from_mode(0o755)).unwrap();
        format!("{}:{}", dir.display(), std::env::var("PATH").unwrap_or_default())
    }

    fn server(&self, cwd: &Path, env: &[(&str, &str)]) -> Server {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cac-mcp"));
        command
            .current_dir(cwd)
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("CAC_LINKS_FILE")
            .env_remove("CLAUDE_CONFIG_DIR")
            .env("HOME", self.top.join("home"))
            .env("CAC_URL", &self.url)
            .env("CAC_TOKEN", "cac_pat_linking")
            .env("CAC_MCP_NO_UPDATE_CHECK", "1")
            .env("CAC_MCP_STATE_DIR", self.top.join("state"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn().unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut server = Server { child, stdin, stdout, id: 0 };
        server.rpc("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } }));
        server
    }

    /// Llama y dice (fue error, texto, preguntó algo de «Alfa»).
    fn call(&self, server: &mut Server, tool: &str, args: Value) -> (bool, String, bool) {
        self.log.lock().unwrap().clear();
        let answer = server.rpc("tools/call", json!({ "name": tool, "arguments": args }));
        let result = answer.get("result").unwrap_or(&answer);
        let text = result["content"][0]["text"].as_str().map(str::to_string).unwrap_or_else(|| result.to_string());
        let asked_alfa = self.log.lock().unwrap().iter().any(|p| p.contains("s-alfa") || p.contains("o-alfa"));
        (result["isError"].as_bool().unwrap_or(false), text, asked_alfa)
    }

    fn link_work(&self) {
        let mut server = self.server(&self.work(), &[]);
        let (error, text, _) = self.call(&mut server, "link_space", json!({ "folder": self.work().to_str().unwrap(), "spaceId": "s-alfa" }));
        assert!(!error, "{text}");
    }

    fn nothing_of_the_folder(&self, label: &str, cwd: &Path, env: &[(&str, &str)]) {
        let mut server = self.server(cwd, env);
        for (tool, args) in [("get_context", json!({})), ("search", json!({ "query": "algo" }))] {
            let (error, text, asked_alfa) = self.call(&mut server, tool, args);
            assert!(!asked_alfa && error, "[{label}] {tool}: {text}");
        }
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.top);
    }
}

struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    id: u64,
}

impl Server {
    fn rpc(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        writeln!(self.stdin, "{}", json!({ "jsonrpc": "2.0", "id": self.id, "method": method, "params": params })).unwrap();
        loop {
            let mut line = String::new();
            assert!(self.stdout.read_line(&mut line).unwrap() > 0, "el servidor se cerró");
            let answer: Value = serde_json::from_str(&line).unwrap();
            if answer["id"] == self.id {
                return answer;
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Roturas que atrapa: que un repo que git no puede leer, o un `.bare`, o estar
/// dentro de `.git`, hereden la liga de la carpeta de arriba.
#[test]
fn a_repository_git_cannot_read_does_not_take_the_link_above() {
    let world = World::new("unclear");
    world.link_work();
    let repo = world.repo();

    let mut plain = world.server(&world.work(), &[]);
    let (error, text, _) = world.call(&mut plain, "get_context", json!({}));
    assert!(!error && text.contains("Alfa"), "la carpeta sin repo hereda: {text}");

    world.nothing_of_the_folder("repo ajeno", &repo, &[]);
    world.nothing_of_the_folder(".bare", &world.work().join("trees"), &[]);
    world.nothing_of_the_folder("dentro de .git", &repo.join(".git"), &[]);
    world.nothing_of_the_folder("otro dueño", &repo, &[("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1")]);
    world.nothing_of_the_folder("sin git", &repo, &[("PATH", "/nonexistent")]);
    let slow = world.path_with("exec /bin/sleep 7");
    world.nothing_of_the_folder("git lento", &repo, &[("PATH", &slow)]);
}

/// Roturas que atrapa: que confirmar no valga, o que sin git no se pueda, y que
/// desligar no se note en la misma sesión.
#[test]
fn confirming_the_repository_is_what_gives_it_a_space() {
    let world = World::new("confirm");
    world.link_work();
    let repo = world.repo();
    let mut server = world.server(&repo, &[]);
    let (_, text, _) = world.call(&mut server, "get_context", json!({}));
    assert!(text.contains(repo.to_str().unwrap()), "no dice qué confirmar: {text}");

    let (error, text, _) = world.call(&mut server, "link_space", json!({ "folder": repo.to_str().unwrap(), "spaceId": "s-beta" }));
    assert!(!error, "{text}");
    for (tool, args) in [("get_context", json!({})), ("search", json!({ "query": "algo" }))] {
        let (error, text, asked_alfa) = world.call(&mut server, tool, args);
        assert!(!error && !asked_alfa, "{tool}: {text}");
    }
    world.call(&mut server, "link_space", json!({ "folder": repo.to_str().unwrap(), "remove": true }));
    let (error, text, asked_alfa) = world.call(&mut server, "search", json!({ "query": "algo" }));
    assert!(error && !asked_alfa, "{text}");
}

/// Roturas que atrapa: que un fichero de ligas roto quite el contexto al repo
/// atado en cac, o que ligar lo pise.
#[test]
fn a_broken_links_file_leaves_a_bound_repository_working() {
    let world = World::new("broken");
    let file = world.top.join("home/.config/cac/links.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "{ no").unwrap();
    *world.bound.lock().unwrap() = true;
    let mut server = world.server(&world.repo(), &[]);
    for (tool, args) in [("get_context", json!({})), ("search", json!({ "query": "algo" }))] {
        let (error, text, _) = world.call(&mut server, tool, args);
        assert!(!error, "{tool}: {text}");
    }
    let (error, _, _) = world.call(&mut server, "link_space", json!({ "folder": world.work().to_str().unwrap(), "spaceId": "s-alfa" }));
    assert!(error);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ no");
}
