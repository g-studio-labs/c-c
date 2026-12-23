//! Filling the sign-in fields from 1Password with its official CLI, `op`,
//! through the integration with the 1Password app (which asks for the
//! fingerprint).
//!
//! The password only travels from `op`'s stdout to the field: never an
//! argument, a log line, an error message, a file or the clipboard. That is why
//! nothing that holds it derives `Debug`, and why no error carries what `op`
//! wrote.

use std::ffi::OsString;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use gpui_kit::Global;
use serde_json::Value;
use url::{Position, Url};

use crate::system::Os;

/// Long enough to notice the prompt and put a finger on the reader.
const TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpError {
    /// The person dismissed or failed the fingerprint prompt.
    Refused,
    /// The integration with the 1Password app is off, or the app does not answer.
    Unavailable,
    Locked,
    Offline,
    TimedOut,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// What `--account` takes. The user id, because two people of the same
    /// team share the sign-in address.
    pub id: String,
    pub email: String,
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginItem {
    pub id: String,
    pub vault: String,
    pub title: String,
    pub username: String,
}

/// What goes into the two fields. No `Debug` on purpose.
pub struct Credentials {
    pub username: String,
    pub password: String,
}

/// The `op` of this machine, and the only server it is asked about.
#[derive(Clone)]
pub struct OnePassword {
    program: PathBuf,
    site: Site,
    /// The server as it is said on screen: `host`, or `host:port` if unusual.
    label: String,
    timeout: Duration,
}

impl Global for OnePassword {}

impl OnePassword {
    /// `None` when `op` is not installed, or the server address has no host to
    /// look for: then the screen offers nothing.
    pub fn find(os: Os, path: Option<OsString>, server_url: &str) -> Option<Self> {
        let url = web_address(server_url)?;
        let site = site_of(&url)?;
        let label = url[Position::BeforeHost..Position::AfterPort].to_string();
        let program = find_program(os, path)?;
        Some(Self { program, site, label, timeout: TIMEOUT })
    }

    #[cfg(test)]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn server(&self) -> &str {
        &self.label
    }

    pub fn accounts(&self, cancelled: &AtomicBool) -> Result<Vec<Account>, OpError> {
        let listed = self.run(&["account", "list", "--format", "json"], cancelled)?;
        let accounts: Vec<Account> = listed.as_array().ok_or(OpError::Failed)?.iter().filter_map(account).collect();
        // With the integration off, `op` knows of no account and says so with
        // an empty list.
        if accounts.is_empty() {
            return Err(OpError::Unavailable);
        }
        Ok(accounts)
    }

    /// The logins of that account saved for exactly this server's host and port.
    pub fn logins(&self, account: &Account, cancelled: &AtomicBool) -> Result<Vec<LoginItem>, OpError> {
        let listed = self.run(&["item", "list", "--categories", "Login", "--format", "json", "--account", &account.id], cancelled)?;
        Ok(listed.as_array().ok_or(OpError::Failed)?.iter().filter(|item| saved_for(item, &self.site)).filter_map(login_item).collect())
    }

    /// Only the username and password fields of the chosen item.
    pub fn credentials(&self, account: &Account, item: &LoginItem, cancelled: &AtomicBool) -> Result<Credentials, OpError> {
        let got = self.run(
            &["item", "get", &item.id, "--vault", &item.vault, "--fields", "label=username,label=password", "--format", "json", "--reveal", "--account", &account.id],
            cancelled,
        )?;
        // With a single field `op` answers an object instead of a list.
        let fields = match &got {
            Value::Array(fields) => fields.as_slice(),
            one => std::slice::from_ref(one),
        };
        let value = |purpose: &str, label: &str| {
            fields
                .iter()
                .find(|field| field["purpose"] == purpose || field["label"] == label)
                .and_then(|field| field["value"].as_str())
                .unwrap_or_default()
                .to_string()
        };
        Ok(Credentials { username: value("USERNAME", "username"), password: value("PASSWORD", "password") })
    }

    fn run(&self, args: &[&str], cancelled: &AtomicBool) -> Result<Value, OpError> {
        let mut command = command(&self.program, std::env::vars_os().map(|(name, _)| name));
        command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|_| OpError::Failed)?;
        let stdout = drain(child.stdout.take());
        let stderr = drain(child.stderr.take());
        let deadline = Instant::now() + self.timeout;
        let status = loop {
            if let Some(status) = child.try_wait().map_err(|_| OpError::Failed)? {
                break status;
            }
            if cancelled.load(Ordering::Relaxed) || Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(OpError::TimedOut);
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        // Bounded: something `op` leaves running can keep the pipe open.
        let left = || deadline.saturating_duration_since(Instant::now()).max(Duration::from_secs(1));
        if !status.success() {
            return Err(failure(&stderr.recv_timeout(left()).unwrap_or_default()));
        }
        let out = stdout.recv_timeout(left()).map_err(|_| OpError::TimedOut)?;
        serde_json::from_slice(&out).map_err(|_| OpError::Failed)
    }
}

/// Reads a pipe on its own thread, so a long answer does not block the child.
fn drain(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<Vec<u8>> {
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        let _ = send.send(bytes);
    });
    receive
}

/// Variables that make `op` act as something other than the person at the
/// desktop app: a service account, a Connect server or an old manual session.
fn overrides_the_person(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    name == "OP_SERVICE_ACCOUNT_TOKEN" || name.starts_with("OP_CONNECT_") || name.starts_with("OP_SESSION")
}

/// `op` itself, without a shell and without those variables.
fn command(program: &PathBuf, environment: impl Iterator<Item = OsString>) -> Command {
    let mut command = cac_mcp::host::command(program);
    for name in environment {
        if name.to_str().is_some_and(overrides_the_person) {
            command.env_remove(name);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// What `op` said, sorted into what the person can do about it. The text itself
/// goes nowhere.
fn failure(stderr: &[u8]) -> OpError {
    let said = String::from_utf8_lossy(stderr).to_lowercase();
    let says = |marks: &[&str]| marks.iter().any(|mark| said.contains(mark));
    // The order matters: `op` wraps the cause in «connecting to desktop app»,
    // and says «timed out» for an integration that is off.
    if says(&["dismissed", "authorization denied", "authorization prompt denied", "rejected"]) {
        OpError::Refused
    } else if says(&["authorization timeout"]) {
        OpError::TimedOut
    } else if says(&["app is locked"]) {
        OpError::Locked
    } else if says(&["connecting to desktop app", "connect to 1password app", "cli integration", "desktop app integration", "no accounts configured", "not signed in", "not currently signed in"]) {
        OpError::Unavailable
    } else if says(&["no such host", "dial tcp", "network is unreachable"]) {
        OpError::Offline
    } else if says(&["timed out"]) {
        OpError::TimedOut
    } else {
        OpError::Failed
    }
}

/// The first `op` on the `PATH`. Relative entries are skipped: a file called
/// `op` in whatever folder the app was opened from is not 1Password's.
fn find_program(os: Os, path: Option<OsString>) -> Option<PathBuf> {
    let name = if os == Os::Windows { "op.exe" } else { "op" };
    let mut folders: Vec<PathBuf> = path.map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
    // An app opened from the Finder does not inherit the terminal's `PATH`.
    if os == Os::MacOs {
        folders.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    folders.into_iter().filter(|folder| folder.is_absolute()).map(|folder| folder.join(name)).find(|file| is_program(file))
}

fn is_program(file: &std::path::Path) -> bool {
    let Ok(found) = std::fs::metadata(file) else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        found.is_file() && found.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    found.is_file()
}

/// A web address as the URL parser reads it. Addresses saved without a scheme
/// are `https`; other schemes do not count.
fn web_address(address: &str) -> Option<Url> {
    let address = address.trim();
    let url = if address.contains("://") { Url::parse(address) } else { Url::parse(&format!("https://{address}")) }.ok()?;
    matches!(url.scheme(), "http" | "https").then_some(url)
}

/// Host and port, the latter filled in from the scheme.
type Site = (String, u16);

fn site_of(url: &Url) -> Option<Site> {
    Some((url.host_str()?.to_string(), url.port_or_known_default()?))
}

fn saved_for(item: &Value, site: &Site) -> bool {
    item["urls"].as_array().is_some_and(|urls| {
        urls.iter().filter_map(|url| url["href"].as_str()).any(|href| web_address(href).as_ref().and_then(site_of).as_ref() == Some(site))
    })
}

fn account(listed: &Value) -> Option<Account> {
    let text = |key: &str| listed[key].as_str().filter(|value| !value.is_empty()).map(str::to_string);
    Some(Account {
        id: text("user_uuid").or_else(|| text("account_uuid")).or_else(|| text("url")).filter(|id| !id.starts_with('-'))?,
        email: text("email").unwrap_or_default(),
        address: text("url").unwrap_or_default(),
    })
}

fn login_item(item: &Value) -> Option<LoginItem> {
    // An id that starts with a dash would be read by `op` as an option.
    let id = |value: &Value| value.as_str().filter(|id| !id.is_empty() && !id.starts_with('-')).map(str::to_string);
    Some(LoginItem {
        id: id(&item["id"])?,
        vault: id(&item["vault"]["id"])?,
        title: item["title"].as_str().unwrap_or_default().to_string(),
        // For a login, what `op item list` shows next to the title.
        username: item["additional_information"].as_str().unwrap_or_default().to_string(),
    })
}

/// A fake `op`: the script in `tests/fixtures/fake-op`, linked into a folder of
/// its own, answering with the files the test leaves next to it. Linked, not
/// written: running a file that was just written fails now and then with
/// «text file busy».
#[cfg(all(test, unix))]
pub(crate) mod fake {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    use serde_json::{json, Value};

    pub(crate) struct FakeOp {
        pub(crate) folder: PathBuf,
    }

    impl FakeOp {
        pub(crate) fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let folder = std::env::temp_dir().join(format!("cac-fake-op-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-op/op");
            std::os::unix::fs::symlink(script, folder.join("op")).unwrap();
            Self { folder }
        }

        pub(crate) fn file(&self, name: &str, content: impl AsRef<str>) -> &Self {
            std::fs::write(self.folder.join(name), content.as_ref()).unwrap();
            self
        }

        pub(crate) fn accounts(&self, emails: &[&str]) -> &Self {
            let accounts: Vec<Value> = emails
                .iter()
                .map(|email| json!({ "email": email, "url": "team.example.com", "user_uuid": format!("U-{email}") }))
                .collect();
            self.file("accounts.json", json!(accounts).to_string())
        }

        /// Items as `op item list` gives them: id, username and saved address.
        pub(crate) fn items(&self, items: &[(&str, &str, &str)]) -> &Self {
            let listed: Vec<Value> = items
                .iter()
                .map(|(id, user, href)| {
                    json!({ "id": id, "title": format!("Item {id}"), "vault": { "id": "V1" }, "additional_information": user, "urls": [{ "primary": true, "href": href }] })
                })
                .collect();
            self.file("list.json", json!(listed).to_string())
        }

        pub(crate) fn secret(&self, id: &str, user: &str, password: &str) -> &Self {
            self.file(
                &format!("get-{id}.json"),
                json!([
                    { "id": "username", "purpose": "USERNAME", "label": "username", "value": user },
                    { "id": "password", "purpose": "PASSWORD", "label": "password", "value": password },
                ])
                .to_string(),
            )
        }

        /// The process of the call that was told to sleep, once it is running.
        pub(crate) fn sleeping(&self) -> Option<u32> {
            std::fs::read_to_string(self.folder.join("pid")).ok()?.trim().parse().ok()
        }

        /// The arguments of every call, one line each.
        pub(crate) fn calls(&self) -> Vec<String> {
            std::fs::read_to_string(self.folder.join("calls")).unwrap_or_default().lines().map(str::to_string).collect()
        }
    }

    impl Drop for FakeOp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::ffi::{OsStr, OsString};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use super::fake::FakeOp;
    use super::{command, failure, find_program, web_address, OnePassword, OpError};
    use crate::system::{Os, DEFAULT_SERVER};

    fn client(fake: &FakeOp) -> OnePassword {
        OnePassword::find(Os::Linux, Some(fake.folder.clone().into_os_string()), DEFAULT_SERVER).expect("the fake op is on the PATH")
    }

    fn matched(addresses: &[&str]) -> Vec<String> {
        let fake = FakeOp::new();
        let items: Vec<(String, &str)> = addresses.iter().enumerate().map(|(n, href)| (format!("i{n}"), *href)).collect();
        fake.accounts(&["ana@example.com"]).items(&items.iter().map(|(id, href)| (id.as_str(), "ana", *href)).collect::<Vec<_>>());
        let client = client(&fake);
        let never = AtomicBool::new(false);
        let account = client.accounts(&never).unwrap().remove(0);
        client.logins(&account, &never).unwrap().into_iter().map(|item| item.id).collect()
    }

    /// Catches: offering the password of cac to a look-alike site's item, or
    /// filling cac with the password saved for another site.
    #[test]
    fn only_the_exact_host_and_port_match() {
        assert_eq!(
            matched(&[
                "https://cac.guz-studio.dev.evil.com/login",
                "https://evilcac.guz-studio.dev",
                "https://guz-studio.dev",
                "https://app.cac.guz-studio.dev",
                "https://evil.com/?next=https://cac.guz-studio.dev",
                "https://cac.guz-studio.dev@evil.com",
                "android://cac.guz-studio.dev",
                "https://cac.guz-studio.dev:8443",
                "http://cac.guz-studio.dev",
                "",
            ]),
            Vec::<String>::new()
        );
        assert_eq!(
            matched(&["https://cac.guz-studio.dev/app/login", "cac.guz-studio.dev", "HTTPS://CAC.GUZ-STUDIO.DEV:443/x"]),
            ["i0", "i1", "i2"]
        );
    }

    /// Catches: showing the button where there is nothing to run, or running
    /// an `op` planted in a relative folder.
    #[test]
    fn without_op_there_is_nothing_to_offer() {
        let fake = FakeOp::new();
        let empty = fake.folder.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(OnePassword::find(Os::Linux, Some(empty.into_os_string()), DEFAULT_SERVER).is_none());
        assert!(OnePassword::find(Os::Linux, None, DEFAULT_SERVER).is_none());
        // The fake `op` is right there, seen from the crate's folder.
        assert!(std::path::Path::new("tests/fixtures/fake-op/op").is_file());
        assert_eq!(find_program(Os::Linux, Some(OsString::from("tests/fixtures/fake-op"))), None);
        std::os::unix::fs::symlink("op", fake.folder.join("op.exe")).unwrap();
        // A file that cannot be run is not `op`.
        std::fs::write(fake.folder.join("empty").join("op"), "").unwrap();
        assert_eq!(find_program(Os::Linux, Some(fake.folder.join("empty").into_os_string())), None);
        assert_eq!(find_program(Os::Windows, Some(fake.folder.clone().into_os_string())), Some(fake.folder.join("op.exe")));
        assert_eq!(find_program(Os::Linux, Some(fake.folder.clone().into_os_string())), Some(fake.folder.join("op")));
        assert_eq!(web_address("not a url at all"), None);
    }

    /// Catches: `op` answering as a service account, a Connect server or a
    /// stale session instead of the person's own.
    #[test]
    fn op_runs_without_the_variables_that_replace_the_person() {
        let names = ["OP_SERVICE_ACCOUNT_TOKEN", "OP_CONNECT_HOST", "OP_CONNECT_TOKEN", "OP_SESSION_abc", "OP_SESSION", "HOME", "OP_ACCOUNT"];
        let built = command(&"/usr/bin/op".into(), names.iter().map(OsString::from));
        let removed: Vec<&OsStr> = built.get_envs().filter(|(_, value)| value.is_none()).map(|(name, _)| name).collect();
        for name in &names[..5] {
            assert!(removed.contains(&OsStr::new(name)), "{name} reaches op");
        }
        for name in &names[5..] {
            assert!(!removed.contains(&OsStr::new(name)), "{name} was taken away");
        }
        assert_eq!(built.get_program(), "/usr/bin/op", "something sits between cac and op");
    }

    /// Catches: asking for the whole item, a secret in the arguments, or a
    /// call that lands on the default account instead of the chosen one.
    #[test]
    fn only_the_two_fields_of_the_chosen_item_are_asked_for() {
        let fake = FakeOp::new();
        fake.accounts(&["ana@example.com"]).items(&[("i1", "ana", DEFAULT_SERVER)]).secret("i1", "ana", "s3cret-of-ana");
        let client = client(&fake);
        let never = AtomicBool::new(false);
        let account = client.accounts(&never).unwrap().remove(0);
        let item = client.logins(&account, &never).unwrap().remove(0);
        let got = client.credentials(&account, &item, &never).unwrap();

        assert_eq!((got.username.as_str(), got.password.as_str()), ("ana", "s3cret-of-ana"));
        assert_eq!(
            fake.calls(),
            [
                "account list --format json",
                "item list --categories Login --format json --account U-ana@example.com",
                "item get i1 --vault V1 --fields label=username,label=password --format json --reveal --account U-ana@example.com",
            ]
        );
    }

    /// Catches: telling someone who dismissed the prompt to go change
    /// settings, or the other way around.
    #[test]
    fn what_op_says_is_sorted_by_what_the_person_can_do() {
        let cases = [
            ("[ERROR] authorization prompt dismissed, please try again", OpError::Refused),
            ("[ERROR] authorization denied", OpError::Refused),
            ("[ERROR] authorization timeout", OpError::TimedOut),
            ("[ERROR] connecting to desktop app: authorization timeout", OpError::TimedOut),
            // As the installed `op` (2.41) words them.
            ("[ERROR] connecting to desktop app timed out, make sure it is installed, running and CLI integration is enabled", OpError::Unavailable),
            ("[ERROR] 1Password app is locked. Please open 1Password, unlock it with your password, and then try again", OpError::Locked),
            ("[ERROR] no accounts configured in 1Password app", OpError::Unavailable),
            ("[ERROR] account is not signed in", OpError::Unavailable),
            ("[ERROR] Get \"https://team.example.com\": dial tcp: lookup team.example.com: no such host", OpError::Offline),
            ("[ERROR] dial tcp 192.0.2.1:443: connect: network is unreachable", OpError::Offline),
            ("[ERROR] No accounts configured for use with 1Password CLI.", OpError::Unavailable),
            ("[ERROR] connecting to desktop app: cannot connect to 1Password app", OpError::Unavailable),
            ("[ERROR] account is not currently signed in", OpError::Unavailable),
            ("[ERROR] \"i1\" isn't an item", OpError::Failed),
        ];
        for (said, expected) in cases {
            assert_eq!(failure(said.as_bytes()), expected, "{said}");
        }
    }

    /// Catches: waiting for ever on a prompt nobody answers.
    #[test]
    fn a_silent_op_is_cut_off() {
        let fake = FakeOp::new();
        fake.accounts(&["ana@example.com"]).file("accounts.sleep", "600");
        let never = AtomicBool::new(false);
        assert_eq!(client(&fake).with_timeout(Duration::from_millis(300)).accounts(&never), Err(OpError::TimedOut));
    }

    /// Catches: cancelling without looking, or without ending `op`, which
    /// would leave 1Password's prompt open behind a screen that moved on.
    #[cfg(target_os = "linux")]
    #[test]
    fn cancelling_ends_op_itself() {
        let fake = FakeOp::new();
        fake.accounts(&["ana@example.com"]).file("accounts.sleep", "600");
        let client = client(&fake).with_timeout(Duration::from_secs(600));
        let cancelled = Arc::new(AtomicBool::new(false));
        let (send, done) = std::sync::mpsc::channel();
        let flag = cancelled.clone();
        std::thread::spawn(move || send.send(client.accounts(&flag)));
        while fake.sleeping().is_none() {
            std::thread::yield_now();
        }
        let process = std::path::PathBuf::from(format!("/proc/{}", fake.sleeping().unwrap()));
        assert!(process.exists());

        cancelled.store(true, Ordering::Relaxed);
        // Only reached by a broken cancel: `op` would answer in ten minutes.
        done.recv_timeout(Duration::from_secs(20)).expect("cancelling did not end the wait").unwrap_err();
        assert!(!process.exists(), "op is still running");
    }

    /// Catches: treating the integration being off as «there is no login».
    #[test]
    fn no_account_at_all_means_the_integration_is_off() {
        let fake = FakeOp::new();
        fake.accounts(&[]);
        assert_eq!(client(&fake).accounts(&AtomicBool::new(false)), Err(OpError::Unavailable));
    }
}
