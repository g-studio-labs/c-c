//! One core per person.
//!
//! When whoever is in leaves, their core is cut off from the phone and a new
//! one takes its place. An answer still travelling for the previous person
//! lands in a core nobody reads, and that holds for every piece of state the
//! core has or will have, with nothing to clear piece by piece.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, RwLock, Weak};

use cac_core::{ApiError, Config, ConnectionState, Core, MyWorkState, OrgsState, ServerEvent, Session, TreeState};

use crate::host::{CoreListener, SecureStorage};

pub(crate) struct Phone {
    config: Config,
    storage: Box<dyn SecureStorage>,
    listener: Box<dyn CoreListener>,
    /// `None` only while the first one is being built.
    current: RwLock<Option<Visit>>,
}

/// The core in use and how many came before it.
#[derive(Clone)]
pub(crate) struct Visit {
    pub number: u64,
    pub core: Core,
}

impl Phone {
    /// Inside a runtime: building a core may start tasks.
    pub fn new(config: Config, storage: Box<dyn SecureStorage>, listener: Box<dyn CoreListener>) -> Result<Arc<Self>, ApiError> {
        let phone = Arc::new(Self { config, storage, listener, current: RwLock::new(None) });
        phone.open(1)?;
        Ok(phone)
    }

    pub fn visit(&self) -> Visit {
        self.current.read().expect("visit lock").clone().expect("built with one")
    }

    fn open(self: &Arc<Self>, number: u64) -> Result<Visit, ApiError> {
        let link = Arc::new(Link { phone: Arc::downgrade(self), number, state: Mutex::default() });
        let core = Core::new(self.config.clone(), link.clone(), link.clone())?;
        link.state.lock().expect("link lock").person = core.session().map(|session| session.id);
        let visit = Visit { number, core };
        *self.current.write().expect("visit lock") = Some(visit.clone());
        Ok(visit)
    }
}

/// What ties one core to the phone, until it is cut.
struct Link {
    /// Weak: the phone owns the core, and the core owns this.
    phone: Weak<Phone>,
    number: u64,
    state: Mutex<LinkState>,
}

#[derive(Default)]
struct LinkState {
    person: Option<String>,
    cut: bool,
    removed: HashSet<String>,
}

impl Link {
    /// The phone, while this core is the one in use. A listener that fails
    /// loses that notice and nothing else.
    fn tell<E>(&self, notice: impl FnOnce(&dyn CoreListener) -> Result<(), E>) {
        if self.state.lock().expect("link lock").cut {
            return;
        }
        if let Some(phone) = self.phone.upgrade() {
            let _ = notice(phone.listener.as_ref());
        }
    }

    /// `true` if that was the end of someone's visit, and of this link.
    fn ends_with(&self, phone: &Phone, next: Option<&str>) -> bool {
        let mut state = self.state.lock().expect("link lock");
        let same = state.person.is_none() || state.person.as_deref() == next;
        if same {
            state.person = next.map(Into::into);
            return false;
        }
        state.cut = true;
        // A renewal that was travelling can store its tokens between the core
        // removing the session and saying so.
        for key in &state.removed {
            let _ = phone.storage.remove(key.clone());
        }
        true
    }
}

impl cac_core::Storage for Link {
    fn get(&self, key: &str) -> Option<String> {
        self.phone.upgrade()?.storage.get(key.into()).ok().flatten()
    }

    // Both write with the lock held: a write is either before the cut, and
    // undone there, or refused.
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        let state = self.state.lock().expect("link lock");
        match self.phone.upgrade() {
            Some(phone) if !state.cut => phone.storage.set(key.into(), value.into()).map_err(|error| error.to_string()),
            _ => Err("this person already left".into()),
        }
    }

    fn remove(&self, key: &str) {
        let mut state = self.state.lock().expect("link lock");
        if let Some(phone) = self.phone.upgrade().filter(|_| !state.cut) {
            let _ = phone.storage.remove(key.into());
            state.removed.insert(key.into());
        }
    }
}

impl cac_core::Listener for Link {
    fn session_changed(&self, session: Option<Session>) {
        let Some(phone) = self.phone.upgrade() else { return };
        if self.state.lock().expect("link lock").cut {
            return;
        }
        if !self.ends_with(&phone, session.as_ref().map(|session| session.id.as_str())) {
            return self.tell(|listener| listener.session_changed(session));
        }
        // It only fails if there is no way to build an HTTP client. Then there
        // is nothing to go on with, and the phone reads what the core cleared.
        if let Ok(Visit { core, .. }) = phone.open(self.number + 1) {
            let _ = phone.listener.orgs_changed(core.orgs().state());
            let _ = phone.listener.tree_changed(core.tree().state());
            let _ = phone.listener.my_work_changed(core.my_work().state());
            let _ = phone.listener.connection_changed(core.stream().state());
        }
        let _ = phone.listener.session_changed(phone.visit().core.session());
    }

    fn orgs_changed(&self, state: OrgsState) {
        self.tell(|listener| listener.orgs_changed(state));
    }
    fn tree_changed(&self, state: TreeState) {
        self.tell(|listener| listener.tree_changed(state));
    }
    fn my_work_changed(&self, state: MyWorkState) {
        self.tell(|listener| listener.my_work_changed(state));
    }
    fn connection_changed(&self, state: ConnectionState) {
        self.tell(|listener| listener.connection_changed(state));
    }
    fn server_event(&self, event: ServerEvent) {
        self.tell(|listener| listener.server_event(event));
    }
}
