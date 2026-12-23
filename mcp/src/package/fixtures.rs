//! Lo de mentira de las pruebas de paquetes: un repo de git, un `python3` cuyo
//! venv deja un `ansible-playbook` que sólo apunta lo que le piden, y un cac.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::{collect, Packed, TEST_ROOT};
use crate::ansible::TEST_SEARCH_PATH;
use crate::server::Cfg;

pub const MANIFEST: &str = "version: 2\nexclude: [\"*_test.py\"]\nplaybooks:\n  - { id: site, name: Site, file: site.yml, risk: change, verify: check, rollback: manual }\n  - { id: check, name: Check, file: check.yml, risk: read }\n";

pub struct Fixture {
    base: PathBuf,
    pub repo: PathBuf,
    pub cache: PathBuf,
    bin: PathBuf,
    log: PathBuf,
    source: std::cell::Cell<&'static str>,
}

pub fn script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

pub fn git(repo: &Path, args: &[&str]) {
    let out = crate::host::command("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

impl Fixture {
    pub fn new(name: &str) -> Fixture {
        let base = std::env::temp_dir().join(format!("cac-package-{name}-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        let (repo, cache, bin) = (base.join("repo"), base.join("cache"), base.join("bin"));
        for d in [&repo, &cache, &bin] {
            std::fs::create_dir_all(d).unwrap();
        }
        let log = base.join("log");
        std::fs::write(&log, "").unwrap();
        let fx = Fixture { base, repo, cache: cache.canonicalize().unwrap(), bin, log, source: std::cell::Cell::new("app") };
        fx.write_python("");
        git(&fx.repo, &["init", "-q"]);
        std::fs::write(fx.repo.join("cac.playbooks.yml"), MANIFEST).unwrap();
        std::fs::write(fx.repo.join("site.yml"), "- hosts: all\n").unwrap();
        std::fs::write(fx.repo.join("check.yml"), "- hosts: all\n").unwrap();
        std::fs::write(fx.repo.join("requirements.txt"), "ansible-core==2.20.10\n").unwrap();
        std::fs::write(fx.repo.join("requirements.yml"), "collections:\n  - { name: a.b, version: \"1.0.0\" }\n").unwrap();
        git(&fx.repo, &["add", "-A"]);
        git(&fx.repo, &["commit", "-qm", "one"]);
        TEST_ROOT.with(|p| *p.borrow_mut() = Some(fx.cache.clone()));
        TEST_SEARCH_PATH.with(|p| *p.borrow_mut() = Some(vec![fx.bin.clone(), "/usr/bin".into(), "/bin".into()]));
        fx
    }

    /// `extra` corre dentro del `ansible-playbook` de mentira.
    pub fn write_python(&self, extra: &str) {
        let log = self.log.display();
        let playbook = format!(
            "#!/bin/sh\necho \"playbook $* cwd=$PWD config=$ANSIBLE_CONFIG\" >> {log}\n{extra}\necho 'PLAY RECAP ****'\necho 'box : ok=1 changed=0 unreachable=0 failed=0'\n"
        );
        let source = self.bin.join("playbook.src");
        std::fs::write(&source, playbook).unwrap();
        script(
            &self.bin.join("python3"),
            &format!(
                "echo \"python3 $*\" >> {log}\nmkdir -p .venv/bin\n\
                 printf '#!/bin/sh\\necho \"pip $*\" >> {log}\\ncp {src} .venv/bin/ansible-playbook\\nchmod +x .venv/bin/ansible-playbook\\n' > .venv/bin/pip\n\
                 printf '#!/bin/sh\\necho \"galaxy $*\" >> {log}\\n' > .venv/bin/ansible-galaxy\n\
                 chmod +x .venv/bin/pip .venv/bin/ansible-galaxy\n",
                src = source.display()
            ),
        );
    }

    pub fn make_playbook_edit_the_copy(&self) {
        self.write_python("echo changed >> check.yml");
    }

    /// Quién dice cac que publicó la versión.
    pub fn published_by(&self, source: &'static str) {
        self.source.set(source);
    }

    pub fn source(&self) -> &'static str {
        self.source.get()
    }

    pub fn bin(&self) -> &Path {
        &self.bin
    }

    pub fn commit(&self, name: &str, content: &str) {
        let path = self.repo.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
        git(&self.repo, &["add", "-f", "-A"]);
        git(&self.repo, &["commit", "-qm", name]);
    }

    pub fn packed(&self) -> Packed {
        collect(&self.repo).unwrap()
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

#[derive(Clone)]
pub struct Route {
    status: u16,
    kind: &'static str,
    body: Vec<u8>,
}

impl Route {
    pub fn json(data: Value) -> Route {
        Route { status: 200, kind: "application/json", body: json!({ "data": data }).to_string().into_bytes() }
    }
    pub fn error(status: u16, body: Value) -> Route {
        Route { status, kind: "application/json", body: body.to_string().into_bytes() }
    }
    pub fn bytes(body: Vec<u8>) -> Route {
        Route { status: 200, kind: "application/gzip", body }
    }
}

type Seen = Arc<Mutex<Vec<(String, String, Value)>>>;

pub fn fake_cac(answer: impl Fn(&str, &str) -> Route + Send + 'static) -> (Cfg, Seen) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen: Seen = Default::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut parts = line.split_whitespace();
            let (method, path) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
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
            let route = answer(&method, &path);
            log.lock().unwrap().push((method, path, serde_json::from_slice(&body).unwrap_or(Value::Null)));
            let head = format!(
                "HTTP/1.1 {} X\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                route.status,
                route.kind,
                route.body.len()
            );
            let _ = stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(&route.body));
        }
    });
    (Cfg::for_test(base), seen)
}

/// El mismo cac, pero la descarga del archivo contesta otra cosa.
pub fn tamper_archive(real: Cfg, bytes: Vec<u8>) -> (Cfg, Seen) {
    let upstream = real.base_url();
    fake_cac(move |method, path| {
        if path.ends_with("/archive") {
            return Route::bytes(bytes.clone());
        }
        let address = upstream.trim_start_matches("http://");
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        write!(stream, "{method} {path} HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\n\r\n").unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        let at = answer.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        Route { status: 200, kind: "application/json", body: answer[at..].to_vec() }
    })
}
