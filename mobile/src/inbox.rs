//! The bell: what happened while one was not looking. Grouping, labels and what
//! each notice opens are the core's.

use std::collections::HashSet;

use cac_core::{inbox_panel, leads_nowhere, link_target, web_url, AppLink, Conversation, InboxPanel, InboxTab, InboxTarget, Locale};

use crate::{CacCore, CacError};

#[derive(Debug, Clone, uniffi::Record)]
pub struct InboxView {
    pub visit: u64,
    /// Unread notices, known without opening the bell. `None` until it is.
    pub unread: Option<i64>,
    pub panel: InboxPanel,
}

/// Where a phone goes after a notice. The core has already brought what is
/// there; [`Nowhere`](InboxDestination::Nowhere) is what this app cannot show.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum InboxDestination {
    Task { task_id: String },
    Chat { conversation: Conversation },
    Requests,
    Docs,
    Call,
    /// Not of this app: a Basecamp thread, or a page only the web has.
    Browser { url: String },
    /// The notice came without a link: reading it is all there is to do.
    NoLink,
    Nowhere,
}

#[uniffi::export]
impl CacCore {
    pub fn inbox_view(&self, locale: Locale, tab: InboxTab, expanded: Vec<String>) -> InboxView {
        let (visit, mut view) = self.within(|core| {
            core.at_once(|core| {
                let expanded: HashSet<String> = expanded.iter().cloned().collect();
                let panel = inbox_panel(&core.inbox().state(), tab, &expanded, locale, &chrono::Local::now());
                InboxView { visit: 0, unread: core.counters().state().notifications, panel }
            })
        });
        view.visit = visit;
        view
    }

    pub async fn load_inbox(&self) {
        self.run(|core| async move { core.inbox().load().await }).await
    }

    pub async fn mark_notices_read(&self, ids: Vec<String>) -> Result<(), CacError> {
        self.run(|core| async move { core.inbox().mark_read(ids).await }).await.map_err(CacError::from)
    }

    /// A whole conversation at once, by its key: the server knows how many there are.
    pub async fn mark_notice_group_read(&self, key: String) -> Result<(), CacError> {
        self.run(|core| async move { core.inbox().mark_group_read(key).await }).await.map_err(CacError::from)
    }

    pub async fn mark_all_notices_read(&self) -> Result<(), CacError> {
        self.run(|core| async move { core.inbox().mark_all_read().await }).await.map_err(CacError::from)
    }

    /// Goes where a notice says, changing organization if it is of another one.
    pub async fn open_notice(&self, link: String, org_id: String) -> InboxDestination {
        self.run(|core| async move {
            if leads_nowhere(&link, core.base_url()) {
                return InboxDestination::NoLink;
            }
            let target = link_target(&link);
            if matches!(target, InboxTarget::Post { .. } | InboxTarget::NotHere) {
                return match core.app_link(&link) {
                    AppLink::Browser { url } => InboxDestination::Browser { url },
                    AppLink::Unopenable => InboxDestination::Nowhere,
                    AppLink::Requests { code } => {
                        if !core.requests().show(code) {
                            return InboxDestination::Nowhere;
                        }
                        core.requests().load().await;
                        InboxDestination::Requests
                    }
                    _ => core.app_route(&link).map_or(InboxDestination::Nowhere, |route| InboxDestination::Browser { url: web_url(&route, core.base_url()) }),
                };
            }
            if !core.inbox().open(&link, &org_id).await {
                return InboxDestination::Nowhere;
            }
            match target {
                InboxTarget::Task { task_id } => InboxDestination::Task { task_id },
                InboxTarget::Conversation { conversation } => InboxDestination::Chat { conversation },
                InboxTarget::Request { .. } => InboxDestination::Requests,
                InboxTarget::Doc { .. } => InboxDestination::Docs,
                InboxTarget::Meeting { .. } => InboxDestination::Call,
                InboxTarget::Post { .. } | InboxTarget::NotHere => InboxDestination::Nowhere,
            }
        })
        .await
    }
}
