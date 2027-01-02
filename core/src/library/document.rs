//! The document that is open, read and written a tab at a time.

use serde_json::{json, Map, Value};

use super::{escaped, text_of, Library, LibraryOwner, Part};
use crate::ApiError;

/// Where a text of a document goes.
pub(super) enum Place<'a> {
    Tab(&'a LibraryOwner, &'a str),
    Page(&'a LibraryOwner, &'a str),
}

impl Place<'_> {
    fn path(&self) -> String {
        match self {
            Place::Tab(owner, tab) => format!("{}/tabs/{tab}", owner.path()),
            Place::Page(owner, id) => format!("{}/pages/{id}", owner.path()),
        }
    }

    /// Where it is read: a tab comes with its document.
    fn source(&self) -> String {
        match self {
            Place::Tab(owner, _) => owner.path(),
            Place::Page(..) => self.path(),
        }
    }

    fn text<'v>(&self, read: &'v Value) -> Option<&'v Value> {
        match self {
            Place::Tab(_, tab) => tab_of(read, tab),
            Place::Page(..) => read.get("page"),
        }
    }

    fn is_conflict(&self, error: &ApiError) -> bool {
        let code = match self {
            Place::Tab(..) => "doc-conflict",
            Place::Page(..) => "doc-page-conflict",
        };
        matches!(error, ApiError::Server { code: told, .. } if told == code)
    }
}

fn tab_of<'v>(doc: &'v Value, tab: &str) -> Option<&'v Value> {
    doc["tabs"].as_array()?.iter().find(|section| section["key"] == tab)
}

impl Library {
    /// Saves a text over the version it came out of.
    ///
    /// A save with no answer may have arrived. The next one would then clash
    /// with it, and whoever writes would be told that somebody else changed
    /// what only they did: if what is there is exactly what was sent, it goes
    /// on from it.
    pub(super) async fn save_text(&self, place: Place<'_>, mut fields: Map<String, Value>) -> Result<Option<Value>, ApiError> {
        let path = place.path();
        let first = self.send("PUT", &path, Some(Value::Object(fields.clone()))).await;
        let saved = match first {
            Err(error) if place.is_conflict(&error) => {
                // Forgotten only once it is known: this reading may fail too.
                let sent = self.read(|data| data.doubtful.get(&path).cloned()).unwrap_or_default();
                if sent.is_empty() {
                    return Err(error);
                }
                let read = self.fetch(&place.source()).await?.unwrap_or_default();
                let Some(there) = place.text(&read).filter(|there| sent.iter().any(|body| *body == text_of(there, "body"))) else {
                    self.quietly(|data| data.doubtful.remove(&path));
                    return Err(error);
                };
                fields.insert("baseHash".into(), there["bodyHash"].clone());
                self.send("PUT", &path, Some(Value::Object(fields.clone()))).await
            }
            other => other,
        };
        self.quietly(|data| match &saved {
            Ok(_) => drop(data.doubtful.remove(&path)),
            Err(error) if error.in_doubt() => {
                if let Some(body) = fields.get("body").and_then(Value::as_str) {
                    data.doubtful.entry(path).or_default().push(body.to_string());
                }
            }
            Err(_) => {}
        });
        saved
    }

    /// The document comes whole with every change: it is taken from there
    /// instead of being asked for again, which would blink under whoever reads.
    fn adopt_doc(&self, owner: &LibraryOwner, doc: Option<Value>) {
        self.change(Part::Document, |data| {
            data.doc_saves += 1;
            if data.document.owner.as_ref() == Some(owner) && doc.is_some() {
                data.document.doc = doc;
            }
        });
    }

    pub(super) async fn load_marks(&self, org_id: &str) -> Value {
        let turn = self.quietly(|data| {
            data.marks_turn += 1;
            if data.marks.org_id.as_deref() != Some(org_id) {
                data.marks.org_id = Some(org_id.to_string());
                data.marks.marks.clear();
            }
            data.marks_turn
        });
        // The marks are decoration: without them the navigator still works.
        if let Ok(marks) = self.fetch(&format!("/api/v1/docs/?orgId={}", escaped(org_id))).await {
            let marks = marks.and_then(|marks| serde_json::from_value(marks).ok()).unwrap_or_default();
            self.change(Part::Marks, |data| {
                if data.marks_turn == turn {
                    data.marks.marks = marks;
                }
            });
        }
        Value::Null
    }

    /// The node may have just got its first text, or lost the last one.
    async fn reload_marks(&self) {
        if let Some(org_id) = self.read(|data| data.marks.org_id.clone()) {
            self.load_marks(&org_id).await;
        }
    }

    pub(super) async fn open_doc(&self, owner: LibraryOwner, turn: u64) -> Result<Value, ApiError> {
        let fresh = self.change(Part::Document, |data| {
            if turn < data.document.turn {
                return false;
            }
            data.document.turn = turn;
            data.document.owner = Some(owner.clone());
            data.document.doc = None;
            data.document.loading = true;
            true
        });
        if fresh { self.read_doc(&owner, turn).await } else { Ok(Value::Null) }
    }

    async fn read_doc(&self, owner: &LibraryOwner, turn: u64) -> Result<Value, ApiError> {
        loop {
            let saves = self.read(|data| data.doc_saves);
            let answer = self.fetch(&owner.path()).await;
            let settled = self.change(Part::Document, |data| {
                if data.document.turn != turn || data.document.owner.as_ref() != Some(owner) {
                    return true;
                }
                if answer.is_ok() && data.doc_saves != saves {
                    return false;
                }
                if let Ok(doc) = &answer {
                    data.document.doc = doc.clone();
                }
                data.document.loading = false;
                true
            });
            if settled {
                return answer.map(|_| Value::Null);
            }
        }
    }

    /// The open document changed in a way its answer does not tell.
    async fn read_open_doc_again(&self, of: Option<&LibraryOwner>) -> Result<(), ApiError> {
        let open = self.read(|data| data.document.owner.clone().map(|owner| (owner, data.document.turn)));
        match open {
            Some((owner, turn)) if of.is_none_or(|of| *of == owner) => self.read_doc(&owner, turn).await.map(drop),
            _ => Ok(()),
        }
    }

    pub(super) fn close_doc(&self, turn: u64) -> Value {
        self.change(Part::Document, |data| {
            if turn >= data.document.turn {
                data.document.turn = turn;
                data.document.owner = None;
                data.document.doc = None;
                data.document.loading = false;
            }
        });
        Value::Null
    }

    pub(super) async fn patch_doc(&self, owner: &LibraryOwner, fields: Value) -> Result<Value, ApiError> {
        let row = self.send("PATCH", &owner.path(), Some(fields)).await?;
        self.change(Part::Document, |data| {
            data.doc_saves += 1;
            let (Some(row), true) = (row, data.document.owner.as_ref() == Some(owner)) else { return };
            match data.document.doc.as_mut() {
                // Only the row: the text being read stays still.
                Some(doc) => doc["doc"] = row,
                None => data.document.doc = Some(json!({ "doc": row, "tabs": [], "decisions": [], "attachments": [] })),
            }
        });
        self.reload_marks().await;
        Ok(Value::Null)
    }

    /// Answers the version that was left. Whoever writes takes it from here:
    /// they do not read the document again while writing, and without it the
    /// second save would clash with the first.
    pub(super) async fn save_tab(&self, owner: &LibraryOwner, tab: &str, body: String, base_hash: Option<String>) -> Result<Value, ApiError> {
        let mut fields = Map::from_iter([("body".to_string(), json!(body))]);
        if let Some(hash) = base_hash.filter(|hash| !hash.is_empty()) {
            fields.insert("baseHash".into(), json!(hash));
        }
        let doc = self.save_text(Place::Tab(owner, tab), fields).await?;
        let hash = doc.as_ref().and_then(|doc| tab_of(doc, tab)).map(|section| section["bodyHash"].clone());
        self.adopt_doc(owner, doc);
        self.reload_marks().await;
        Ok(hash.unwrap_or_default())
    }

    pub(super) async fn append_to_tab(&self, owner: &LibraryOwner, tab: &str, text: &str) -> Result<Value, ApiError> {
        self.send("POST", &format!("{}/tabs/{tab}/append", owner.path()), Some(json!({ "body": text }))).await?;
        self.reload_marks().await;
        self.read_open_doc_again(Some(owner)).await?;
        Ok(Value::Null)
    }

    pub(super) async fn add_decision(&self, owner: &LibraryOwner, decision: Value) -> Result<Value, ApiError> {
        let doc = self.send("POST", &format!("{}/decisions", owner.path()), Some(decision)).await?;
        self.adopt_doc(owner, doc);
        self.reload_marks().await;
        Ok(Value::Null)
    }

    pub(super) async fn link_decision(&self, decision_id: &str, task_ids: &[String], section_ids: &[String]) -> Result<Value, ApiError> {
        let links = json!({ "taskIds": task_ids, "sectionIds": section_ids });
        self.send("POST", &format!("/api/v1/docs/decisions/{decision_id}/links"), Some(links)).await?;
        self.read_open_doc_again(None).await?;
        Ok(Value::Null)
    }

    pub(super) async fn unlink_decision(&self, decision_id: &str, link_id: &str) -> Result<Value, ApiError> {
        self.send("DELETE", &format!("/api/v1/docs/decisions/{decision_id}/links/{link_id}"), None).await?;
        self.read_open_doc_again(None).await?;
        Ok(Value::Null)
    }

    pub(super) async fn restore_tab(&self, owner: &LibraryOwner, version_id: &str) -> Result<Value, ApiError> {
        let doc = self.send("POST", &format!("{}/versions/{version_id}/restore", owner.path()), Some(json!({}))).await?;
        self.adopt_doc(owner, doc);
        self.reload_marks().await;
        Ok(Value::Null)
    }

    pub(super) async fn find_docs(&self, org_id: Option<&str>, query: &str) -> Result<Value, ApiError> {
        let org = org_id.map(|org_id| format!("orgId={}&", escaped(org_id))).unwrap_or_default();
        let found = self.fetch(&format!("/api/v1/search/?{org}q={}", escaped(query))).await?.unwrap_or_default();
        Ok(Some(found["docs"].clone()).filter(Value::is_array).unwrap_or_else(|| json!([])))
    }
}
