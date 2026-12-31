//! «Por atender» (what agents are waiting for from a person): what a phone needs
//! on top of the core's lists, which it takes as they are.

use std::collections::HashMap;

use cac_core::{elsewhere_label, request_outcome, AgentRequest, AnswerDraft, AnswerTyped, Locale, RequestScope, RequestStatus, RequestsState};

use crate::{CacCore, CacError};

/// What a card says that is not in the request as written.
#[derive(Debug, Clone, uniffi::Record)]
pub struct RequestLine {
    pub kind: String,
    /// «demo-12 · Title».
    pub task: String,
    /// In milliseconds, for the phone to say how long ago.
    pub created_at: Option<i64>,
    pub answered_at: Option<i64>,
    /// How a closed one ended. `None` while it is open.
    pub outcome: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct RequestsView {
    pub visit: u64,
    pub state: RequestsState,
    /// By the request's code.
    pub lines: HashMap<String, RequestLine>,
    /// «2 more requests in Studio», by organization id.
    pub elsewhere: HashMap<String, String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct RequestShot {
    pub url: String,
    pub file_name: String,
}

fn millis(iso: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(iso).ok().map(|at| at.timestamp_millis())
}

fn line(request: &AgentRequest, locale: Locale) -> RequestLine {
    RequestLine {
        kind: request.kind.label(locale),
        task: request.task_line(),
        created_at: millis(&request.created_at),
        answered_at: request.answered_at.as_deref().and_then(millis),
        outcome: (request.status != RequestStatus::Open).then(|| request_outcome(request, locale)),
    }
}

#[uniffi::export]
impl CacCore {
    pub fn requests_view(&self, locale: Locale) -> RequestsView {
        let (visit, mut view) = self.within(|core| {
            core.at_once(|core| {
                let state = core.requests().state();
                let lines = state.open.iter().chain(&state.closed).map(|request| (request.code.clone(), line(request, locale))).collect();
                let elsewhere = state.elsewhere.iter().map(|entry| (entry.org_id.clone(), elsewhere_label(entry, locale))).collect();
                RequestsView { visit: 0, state, lines, elsewhere }
            })
        });
        view.visit = visit;
        view
    }

    /// The screen is in front: what arrives refreshes it. `false` if the core
    /// holds the app where it is (a document with unsaved text).
    pub fn show_requests(&self) -> bool {
        // Whoever came for one request (a line of «Hoy», a notice) still gets it:
        // showing the screen is not choosing another.
        self.within(|core| core.requests().show(core.requests().state().highlight))
    }

    pub fn leave_requests(&self) {
        self.within(|core| core.requests().leave());
    }

    pub async fn load_requests(&self) {
        self.run(|core| async move { core.requests().load().await }).await
    }

    pub async fn load_more_requests(&self) {
        self.run(|core| async move { core.requests().load_more().await }).await
    }

    pub async fn set_request_scope(&self, scope: RequestScope) {
        self.run(move |core| async move { core.requests().set_scope(scope).await }).await
    }

    pub async fn set_requests_resolved_open(&self, open: bool) {
        self.run(move |core| async move { core.requests().set_resolved_open(open).await }).await
    }

    /// What whoever is in left half written for that request.
    pub fn request_typed(&self, code: String) -> AnswerTyped {
        self.within(|core| core.request_typed(&code))
    }

    /// `owner` is the `session.id` of who is writing.
    pub fn keep_request_typed(&self, owner: String, code: String, typed: AnswerTyped) {
        self.within(|core| core.keep_request_typed(&owner, &code, typed))
    }

    /// `version` is the one the person read. Fails without sending anything if
    /// the request is another one now (`request-changed`), or if what that kind
    /// asks for is missing.
    pub async fn answer_request(&self, code: String, version: i64, answer: AnswerDraft) -> Result<(), CacError> {
        self.run(move |core| async move {
            core.requests().answer_read(&code, version, answer).await?;
            Ok(())
        })
        .await
    }

    /// Uploads the screenshot of a test to its task, to send with the answer.
    pub async fn attach_request_screenshot(&self, task_id: String, file_name: String, bytes: Vec<u8>) -> Result<RequestShot, CacError> {
        self.run(move |core| async move {
            let shot = core.requests().attach_screenshot(&task_id, &file_name, bytes).await?;
            Ok(RequestShot { url: shot.url, file_name: shot.file_name })
        })
        .await
    }
}
