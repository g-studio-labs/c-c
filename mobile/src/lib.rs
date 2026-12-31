//! `cac-core` for Kotlin and Swift, through UniFFI.
//!
//! Nothing is decided here: a rule that is missing belongs in the core, where
//! every app gets it. What this crate owns is what a phone cannot give the
//! core: a tokio runtime, and callbacks that may throw.

mod calls;
mod comms;
mod account;
mod composer;
mod doc_edit;
mod doc_points;
mod docs;
mod error;
mod host;
mod linked_pc;
mod markdown;
mod mywork;
mod notes;
mod inbox;
mod org;
mod requests;
mod task;
mod text;

use std::future::Future;
use std::sync::Arc;

use cac_core::{Config, ConnectionState, Core, FilterOptions, Gate, Locale, MyWorkState, OrgMember, OrgsState, Reply, Session, TaskFilter, TreeState, WorkGroup, WorkLens, WorkScope};
use tokio::runtime::Runtime;

pub use calls::{Call, Callee, CallEngine, CallEngineError, CallRoom};
pub use comms::*;
pub use composer::*;
pub use account::*;
pub use doc_edit::*;
pub use doc_points::*;
pub use docs::*;
pub use error::CacError;
pub use host::{forget_stored_session, Changed, CoreListener, HostError, SecureStorage};
pub use linked_pc::*;
pub use markdown::*;
pub use mywork::*;
pub use notes::*;
pub use inbox::*;
pub use org::*;
pub use requests::*;
pub use task::*;
pub use text::*;

use host::Host;

uniffi::setup_scaffolding!();

#[derive(Debug, Clone, uniffi::Record)]
pub struct MobileConfig {
    pub base_url: String,
    /// Only for a development build talking to a server on the desk. The
    /// phone's own ban on plain http does not reach this code: it covers the
    /// system's HTTP stack, and requests here go out through the core's.
    pub allow_plain_http: bool,
}

/// What a phone paints, all of it of the same person and read at once.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Workspace {
    /// Changes every time someone leaves. What a screen keeps on its own (a
    /// scroll, a form, an open sheet) belongs to one visit: drop it with it.
    pub visit: u64,
    /// How far whoever opened the app gets: sign in, set a password, or in.
    pub gate: Gate,
    pub session: Option<Session>,
    pub orgs: OrgsState,
    /// Spaces, folders and lists: what «My work» can be scoped to.
    pub tree: TreeState,
    pub my_work: MyWorkState,
    pub connection: ConnectionState,
}

/// The core of the app. One per process.
#[derive(uniffi::Object)]
pub struct CacCore {
    core: Core,
    /// `None` only while dropping.
    runtime: Option<Runtime>,
}

impl CacCore {
    fn runtime(&self) -> &Runtime {
        self.runtime.as_ref().expect("the runtime lives as long as the core")
    }

    /// Calls the core from inside the runtime. Some of its plain methods start
    /// tasks (`stream().start()`), and outside a runtime that panics.
    fn within<T>(&self, work: impl FnOnce(&Core) -> T) -> T {
        let _inside = self.runtime().enter();
        work(&self.core)
    }

    /// Runs on our runtime and only waits from the caller's side. If the screen
    /// goes away and its coroutine is cancelled, the work finishes anyway: cut
    /// between rotating the refresh token and storing it, the next start would
    /// use a spent one and the server would sign the person out everywhere.
    async fn run<T, F, Fut>(&self, work: F) -> T
    where
        T: Send + 'static,
        F: FnOnce(Core) -> Fut,
        Fut: Future<Output = T> + Send + 'static,
    {
        match self.runtime().spawn(work(self.core.clone())).await {
            Ok(value) => value,
            // UniFFI hands it over as an exception.
            Err(error) => std::panic::resume_unwind(error.into_panic()),
        }
    }
}

impl Drop for CacCore {
    // Dropping a runtime waits for its threads, and panics when it happens on
    // one of them, which is where a callback can release the last reference.
    fn drop(&mut self) {
        self.within(|core| core.stream().stop());
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

#[uniffi::export]
impl CacCore {
    /// Starts with whatever session was stored. It reads `storage`, so not on
    /// the main thread. `CacError::Storage`: that session could not be read;
    /// nothing was touched, so say so and construct again.
    #[uniffi::constructor]
    pub fn new(config: MobileConfig, storage: Box<dyn SecureStorage>, listener: Box<dyn CoreListener>) -> Result<Arc<Self>, CacError> {
        if !config.base_url.starts_with("https://") && !config.allow_plain_http {
            return Err(CacError::InsecureUrl);
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("cac-core")
            .enable_all()
            .build()
            .map_err(|error| CacError::Storage { reason: error.to_string() })?;
        let mut core_config = Config::new(config.base_url);
        // The backend only knows `web` and `desktop`, and `web` is the one that
        // cannot reach servers or mint tokens, which phones do not offer.
        core_config.client = Some("web".into());
        let host = Arc::new(Host { storage, listener, unreadable: Default::default() });
        let core = {
            let _inside = runtime.enter();
            Core::new(core_config, host.clone(), host.clone())?
        };
        if let Some(reason) = host.unreadable.get() {
            return Err(CacError::Storage { reason: reason.clone() });
        }
        Ok(Arc::new(Self { core, runtime: Some(runtime) }))
    }

    /// Everything to paint. The single methods below are for asking one thing;
    /// putting two of them together can mix two people.
    pub fn workspace(&self) -> Workspace {
        let (visit, now) = self.within(|core| {
            core.at_once(|core| Workspace {
                visit: 0,
                gate: cac_core::gate(core.session().as_ref()),
                session: core.session(),
                orgs: core.orgs().state(),
                tree: core.tree().state(),
                my_work: core.my_work().state(),
                connection: core.stream().state(),
            })
        });
        Workspace { visit, ..now }
    }

    // Session

    pub fn session(&self) -> Option<Session> {
        self.within(|core| core.session())
    }

    /// How far whoever opened the app gets: sign in, set a password, or in.
    pub fn gate(&self) -> Gate {
        self.within(|core| cac_core::gate(core.session().as_ref()))
    }

    pub async fn login(&self, username: String, password: String) -> Result<Session, CacError> {
        self.run(|core| async move { Ok(core.login(&username, &password).await?) }).await
    }

    /// Signs out on the server too; without network, only here.
    pub async fn logout(&self) {
        self.run(|core| async move { core.logout().await }).await
    }

    /// Asks the server again who is signed in.
    pub async fn me(&self) -> Result<Session, CacError> {
        self.run(|core| async move { Ok(core.me().await?) }).await
    }

    // Workspace

    /// After signing in, when starting with a session, when coming back from
    /// the background, and on «reconnect»: opens the stream and reloads.
    pub async fn open_workspace(&self) {
        self.run(|core| async move { core.open_workspace().await }).await
    }

    pub fn orgs(&self) -> OrgsState {
        self.within(|core| core.orgs().state())
    }

    /// `false` if it is not one of this person's organizations.
    pub async fn switch_org(&self, org_id: String) -> bool {
        self.run(|core| async move { core.switch_org(&org_id).await }).await
    }

    /// Spaces, folders and lists: what «My work» can be scoped to.
    pub fn tree(&self) -> TreeState {
        self.within(|core| core.tree().state())
    }

    // My work

    pub fn my_work(&self) -> MyWorkState {
        self.within(|core| core.my_work().state())
    }

    /// The rows to paint, grouped by space, with every due date already said.
    pub fn my_work_groups(&self, filter: TaskFilter, locale: Locale) -> Vec<WorkGroup> {
        self.within(|core| core.my_work().groups(&filter, locale))
    }

    /// The team of the organization in view, for the filter by who has it.
    pub async fn work_members(&self) -> Vec<OrgMember> {
        self.run(|core| async move {
            let Some(org_id) = core.orgs().state().current_org_id else { return Vec::new() };
            core.orgs().members(&org_id).await.unwrap_or_default()
        })
        .await
    }

    /// What the filters offer over what is in view, before filtering. An empty
    /// list means that filter is not worth offering.
    pub fn my_work_filter_options(&self, members: Vec<OrgMember>, filter: TaskFilter) -> FilterOptions {
        self.within(|core| core.my_work().filter_options(&members, &filter))
    }

    /// The same rows by when they are due. `today` is the phone's day, as
    /// `YYYY-MM-DD`.
    pub fn my_work_agenda(&self, filter: TaskFilter, locale: Locale, today: String) -> Vec<WorkGroup> {
        let Ok(today) = today.parse() else { return Vec::new() };
        self.within(|core| core.my_work().agenda(&filter, locale, today))
    }

    /// Whether My work is grouped by date on this device.
    pub fn work_by_date(&self) -> bool {
        self.within(|core| core.work_by_date())
    }

    pub fn set_work_by_date(&self, by_date: bool) {
        // Not being able to remember it only means choosing again.
        let _ = self.within(|core| core.set_work_by_date(by_date));
    }

    /// Catalog key that explains a list without rows.
    pub fn my_work_empty_reason(&self) -> String {
        self.within(|core| core.my_work().empty_reason().into())
    }

    /// For whoever is not in the organization's time zone.
    pub fn my_work_zone_hint(&self, locale: Locale) -> Option<String> {
        self.within(|core| core.my_work().zone_hint(locale))
    }

    pub async fn show_lens(&self, lens: WorkLens) {
        self.run(move |core| async move { core.show_lens(lens).await }).await
    }

    /// Finished work too, or only what is open.
    pub async fn show_closed(&self, on: bool) {
        self.run(move |core| async move { core.show_closed(on).await }).await
    }

    pub async fn show_scope(&self, scope: Option<WorkScope>) {
        self.run(|core| async move { core.show_scope(scope).await }).await
    }

    /// Pull to refresh.
    pub async fn reload_my_work(&self) {
        self.run(|core| async move { core.reload_my_work().await }).await
    }

    // Stream

    pub fn start_stream(&self) {
        self.within(|core| core.stream().start())
    }

    /// When the app goes to the background.
    pub fn stop_stream(&self) {
        self.within(|core| core.stream().stop())
    }

    pub fn connection(&self) -> ConnectionState {
        self.within(|core| core.stream().state())
    }

    // Escape hatch

    /// A call this crate does not cover yet, with the session on and renewed
    /// if needed. An error status is a reply, not an error.
    pub async fn request(&self, method: String, path: String, body: Option<String>, auth: bool) -> Result<Reply, CacError> {
        self.run(move |core| async move { Ok(core.request(&method, &path, body, auth).await?) }).await
    }
}

/// The value of `TaskFilter.assignee` that asks for what nobody has.
#[uniffi::export]
pub fn unassigned_filter() -> String {
    cac_core::NOBODY.into()
}
