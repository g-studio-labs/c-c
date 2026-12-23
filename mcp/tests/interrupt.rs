//! Cortar una corrida, con el binario de verdad, un cac de mentira y un
//! `ansible-playbook` de mentira que no se entera de los TERM.
#![cfg(unix)]

use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

type Seen = Arc<Mutex<Vec<(String, String, Value)>>>;

fn fake_cac(marks: PathBuf) -> (String, Seen) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen: Seen = Default::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                continue;
            }
            let mut parts = line.split_whitespace();
            let method = parts.next().unwrap_or("").to_string();
            let path = parts.next().unwrap_or("").to_string();
            let mut len = 0;
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                if h.trim().is_empty() {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            let data = match (method.as_str(), path.split('?').next().unwrap()) {
                ("GET", "/api/v1/servers") => json!([{ "id": "s1", "name": "box", "orgId": "o1" }]),
                ("GET", "/api/v1/servers/s1/config/effective") => json!({
                    "configSeq": 7,
                    "connection": { "name": "box", "host": "192.0.2.1", "sshPort": 22, "sshUser": "root" },
                    "vars": {}, "opRefs": {},
                }),
                ("GET", "/api/v1/servers/s1/provisioning-requests/req-1") => json!({
                    "id": "req-1", "status": "approved", "playbook": "site", "risk": "change",
                    "verify": "check", "configSeq": 7,
                }),
                ("POST", "/api/v1/servers/s1/provisioning-requests") => json!({ "id": "req-1" }),
                ("POST", "/api/v1/servers/s1/provisioning-runs") => json!({ "id": "run-1" }),
                _ => Value::Null,
            };
            let mut sent: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            // Si al cerrar la corrida quedaba alguien de ella vivo.
            if method == "PATCH" {
                let member = std::fs::read_to_string(marks.join("child")).ok().and_then(|p| p.trim().parse().ok());
                sent["memberAlive"] = json!(member.is_some_and(alive));
            }
            log.lock().unwrap().push((method, path, sent));
            let answer = json!({ "data": data }).to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (base, seen)
}

struct World {
    own_session: bool,
    base: PathBuf,
    url: String,
    seen: Seen,
}

/// El Ansible de mentira: si su proceso principal ignora TERM, y cómo se lanza
/// su hijo.
struct Fake {
    stubborn_leader: bool,
    deaf_child: bool,
    own_session: bool,
}

/// Ni el líder ni su hijo hacen caso de TERM, y el hijo está en su propia
/// sesión, como los trabajadores de Ansible.
const STUBBORN: Fake = Fake { stubborn_leader: true, deaf_child: true, own_session: true };

impl World {
    fn new(name: &str) -> World {
        World::with(name, STUBBORN)
    }

    fn with(name: &str, fake: Fake) -> World {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!("cac-interrupt-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        for d in ["home", "cache", "tmp", "marks", "project/.venv/bin"] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        let project = base.join("project");
        std::fs::write(
            project.join("cac.playbooks.yml"),
            "version: 2\nvenv: .venv\nplaybooks:\n  - { id: site, name: Site, file: site.yml, risk: change, verify: check, rollback: manual }\n  - { id: check, name: Check, file: check.yml, risk: read }\n",
        )
        .unwrap();
        std::fs::write(project.join("site.yml"), "- hosts: all\n").unwrap();
        std::fs::write(project.join("check.yml"), "- hosts: all\n").unwrap();
        // El hijo no hereda las tuberías: cac no puede notar por ellas que
        // sigue vivo, como con los trabajadores de Ansible.
        let marks = base.join("marks");
        let playbook = project.join(".venv/bin/ansible-playbook");
        std::fs::write(
            &playbook,
            format!(
                "#!/bin/sh\n{trap}\nfor a in \"$@\"; do case \"$a\" in @*) echo \"${{a#@}}\" > {m}/vars;; esac; done\n\
                 {deafen}\n{session}sleep 300 >/dev/null 2>&1 & echo $! > {m}/child\n{restore}\necho $$ > {m}/leader\nwait\n",
                m = marks.display(),
                trap = if fake.stubborn_leader { "trap '' TERM INT HUP" } else { "" },
                // Una señal ignorada se hereda: el hijo nace ya sordo, sin
                // carrera con la prueba.
                deafen = if fake.deaf_child { "trap '' TERM" } else { "" },
                restore = if fake.deaf_child && !fake.stubborn_leader { "trap - TERM" } else { "" },
                session = if fake.own_session { "$(command -v setsid) " } else { "" }
            ),
        )
        .unwrap();
        std::fs::set_permissions(&playbook, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (url, seen) = fake_cac(base.join("marks"));
        World { own_session: fake.own_session, base, url, seen }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_cac-mcp"));
        c.arg("provision")
            .args(args)
            .args(["--server", "box", "--folder"])
            .arg(self.base.join("project"))
            .env("HOME", self.base.join("home"))
            .env("XDG_CACHE_HOME", self.base.join("cache"))
            .env("TMPDIR", self.base.join("tmp"))
            .env("CAC_URL", &self.url)
            .env("CAC_TOKEN", "invented")
            .env("CAC_MCP_NO_UPDATE_CHECK", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        c
    }

    fn start(&self, args: &[&str]) -> Running {
        let log = self.base.join("output");
        let out = std::fs::File::create(&log).unwrap();
        let mut child = self.command(args).stdout(out.try_clone().unwrap()).stderr(out).spawn().unwrap();
        wait_for("ansible to start", || {
            let exited = child.try_wait().unwrap();
            assert!(exited.is_none(), "cac-mcp exited {exited:?}: {}", std::fs::read_to_string(&log).unwrap_or_default());
            self.mark("leader").is_some()
        });
        if self.own_session {
            let (leader, member) = (self.mark("leader").unwrap(), self.mark("child").unwrap());
            wait_for("the child to have its own session", || group_of(member) != group_of(leader));
        }
        Running {
            child,
            leader: self.mark("leader").unwrap(),
            member: self.mark("child").unwrap(),
            vars: PathBuf::from(std::fs::read_to_string(self.base.join("marks/vars")).unwrap().trim()),
        }
    }

    fn mark(&self, name: &str) -> Option<u32> {
        std::fs::read_to_string(self.base.join("marks").join(name)).ok()?.trim().parse().ok()
    }

    fn plan(&self) {
        assert!(self.command(&["plan", "--playbook", "site"]).status().unwrap().success(), "plan failed");
    }

    fn sent(&self, method: &str, ends: &str) -> Vec<Value> {
        let seen = self.seen.lock().unwrap();
        seen.iter().filter(|(m, p, _)| m == method && p.ends_with(ends)).map(|(_, _, b)| b.clone()).collect()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

struct Running {
    child: Child,
    leader: u32,
    member: u32,
    vars: PathBuf,
}

impl Drop for Running {
    // Que una prueba roja no deje a nadie vivo.
    fn drop(&mut self) {
        signal("-KILL", &format!("-{}", self.leader));
        signal("-KILL", &self.member.to_string());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn signal(sig: &str, target: &str) -> bool {
    Command::new("kill").args([sig, "--", target]).stderr(Stdio::null()).status().unwrap().success()
}

fn group_of(pid: u32) -> String {
    let out = Command::new("ps").args(["-o", "pgid=", "-p", &pid.to_string()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Vivo y no zombi.
fn alive(pid: u32) -> bool {
    let out = Command::new("ps").args(["-o", "stat=", "-p", &pid.to_string()]).output().unwrap();
    let stat = String::from_utf8_lossy(&out.stdout);
    !stat.trim().is_empty() && !stat.trim().starts_with('Z')
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn cut(run: &mut Running, sig: &str) -> Option<i32> {
    assert!(signal(sig, &run.child.id().to_string()));
    let mut status = None;
    wait_for("cac-mcp to exit", || {
        status = run.child.try_wait().unwrap();
        status.is_some()
    });
    status.unwrap().code()
}

// Ctrl-C, SIGTERM y cerrar la terminal: no queda Ansible, ni el fichero con las
// variables, y cac sabe que se cortó. Roturas que atrapa: no atender la señal,
// quedarse en TERM, dejar los ficheros o no avisar.
#[test]
fn a_cut_run_leaves_nothing_behind_and_says_so() {
    for (name, sig, number) in [("int", "-INT", 2), ("term", "-TERM", 15), ("hup", "-HUP", 1)] {
        let w = World::new(name);
        let mut run = w.start(&["run", "--grant", "req-1"]);
        assert!(run.vars.is_file(), "no vars file at {}", run.vars.display());

        assert_eq!(cut(&mut run, sig), Some(128 + number), "{sig}");
        assert!(!alive(run.leader) && !alive(run.member), "{sig}: ansible is still alive");
        assert!(!run.vars.exists(), "{sig}: the vars file is still there");
        let closed = w.sent("PATCH", "/provisioning-runs/run-1");
        assert_eq!(closed.len(), 1, "{sig}: {closed:?}");
        assert_eq!(closed[0]["status"], "cancelled", "{sig}");
        // La verificación no arranca después del corte.
        assert_eq!(w.sent("POST", "/provisioning-runs").len(), 1, "{sig}");
    }
}

// Lo normal en Ansible: el proceso principal muere con el primer TERM. Lo suyo
// que no lo haga no puede quedar vivo cuando cac sale. Roturas que atrapa: salir
// sin esperar al KILL, o buscar el árbol cuando el líder ya no existe.
#[test]
fn a_leader_that_dies_at_once_does_not_leave_its_children() {
    for (name, deaf_child, own_session) in [("deaf", true, false), ("session", false, true), ("both", true, true)] {
        let fake = || Fake { stubborn_leader: false, deaf_child, own_session };
        for (sig, number) in [("-INT", 2), ("-TERM", 15)] {
            let w = World::with(&format!("{name}{number}"), fake());
            let mut run = w.start(&["run", "--grant", "req-1"]);
            // Una segunda corrida a la que no se le toca nada.
            let other = World::with(&format!("other-{name}{number}"), fake());
            let other_run = other.start(&["run", "--grant", "req-1"]);

            assert_eq!(cut(&mut run, sig), Some(128 + number), "{name} {sig}");
            assert!(!alive(run.leader) && !alive(run.member), "{name} {sig}: something is still alive");
            assert!(!run.vars.exists(), "{name} {sig}: the vars file is still there");
            let closed = &w.sent("PATCH", "/provisioning-runs/run-1")[0];
            assert_eq!(closed["status"], "cancelled");
            assert_eq!(closed["memberAlive"], false, "{name} {sig}: said cancelled with something alive");
            assert!(alive(other_run.leader) && alive(other_run.member), "{name} {sig}: cut the other run");
            assert!(other_run.vars.is_file());
        }
    }
}

// Cortada durante el ensayo, la petición se descarta.
#[test]
fn a_cut_rehearsal_discards_its_request() {
    let w = World::new("rehearsal");
    let mut run = w.start(&["request", "--playbook", "site"]);
    assert_eq!(cut(&mut run, "-INT"), Some(130));
    assert!(!alive(run.leader) && !alive(run.member));
    assert!(!run.vars.exists());
    assert_eq!(w.sent("POST", "/req-1/discard").len(), 1);
}

// Con KILL nadie atiende nada: la limpieza siguiente respeta los ficheros
// mientras Ansible viva y los borra después.
#[test]
fn after_a_kill_the_next_command_waits_for_ansible_before_cleaning() {
    let w = World::new("kill");
    let mut run = w.start(&["run", "--grant", "req-1"]);
    run.child.kill().unwrap();
    run.child.wait().unwrap();

    w.plan();
    assert!(alive(run.leader), "the fake ansible should have survived");
    assert!(run.vars.is_file(), "the vars file of a live ansible was removed");

    signal("-KILL", &format!("-{}", run.leader));
    signal("-KILL", &run.member.to_string());
    wait_for("the group to die", || !alive(run.leader) && !alive(run.member));
    w.plan();
    assert!(!run.vars.exists(), "the vars file of a dead run is still there");
}

// Un `plan` mientras otra corrida sigue no le quita nada.
#[test]
fn a_plan_while_another_runs_touches_nothing() {
    let w = World::new("plan");
    let run = w.start(&["run", "--grant", "req-1"]);
    w.plan();
    assert!(alive(run.leader));
    assert!(run.vars.is_file());
}
