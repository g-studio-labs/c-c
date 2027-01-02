//! The pages that hang from a document.

use serde_json::{json, Map, Value};

use super::document::Place;
use super::{rows, text_of, with_descendants, Library, LibraryData, LibraryDrop, LibraryMove, LibraryOwner, LibraryPages, Part};
use crate::doc_manage::drop_page_body;
use crate::doc_pages::DocPageItem;
use crate::ApiError;

/// The tree with a page already in its new place, to paint it before the
/// server answers. Its order is that of the list.
fn placed(tree: &[DocPageItem], id: &str, to: &LibraryMove) -> Vec<DocPageItem> {
    let mut rest = tree.to_vec();
    let Some(from) = rest.iter().position(|page| page.id == id) else { return rest };
    let mut page = rest.remove(from);
    page.parent_id = to.parent_id.clone();
    let place_of = |id: &String| rest.iter().position(|page| page.id == *id);
    let at = match (&to.before_id, &to.after_id) {
        (Some(before), _) => place_of(before),
        (None, Some(after)) => place_of(after).map(|at| at + 1),
        (None, None) => None,
    };
    // With no neighbour, the last of its new siblings.
    let last = || rest.iter().rposition(|page| page.parent_id == to.parent_id).map_or(rest.len(), |at| at + 1);
    rest.insert(at.unwrap_or_else(last), page);
    rest
}

impl LibraryData {
    fn owns_pages(&self, owner: &LibraryOwner) -> bool {
        self.pages.owner.as_ref() == Some(owner)
    }

    /// The tree of the open document, and its copy.
    fn show_pages(&mut self, tree: Vec<DocPageItem>) {
        if let Some(owner) = &self.pages.owner {
            self.pages.pages_by_owner.insert(owner.key(), tree.clone());
        }
        self.pages.tree = tree;
    }

    /// Goes to the pages of `owner`. The ones left behind are already in the
    /// copy, which is what paints their branch from now on.
    fn own_pages(&mut self, owner: &LibraryOwner) {
        self.page_tree_turn += 1;
        self.page_tree_shown = self.page_tree_turn;
        self.pages.owner = Some(owner.clone());
        self.pages.tree = Vec::new();
        self.pages.trash = Vec::new();
    }

    fn close_open_page(&mut self) {
        self.pages.active_page_id = None;
        self.pages.view = None;
        self.pages.loading_page = false;
    }

    /// What a save left, without reading the page again: it may be half
    /// written on the screen.
    fn adopt_page(&mut self, owner: &LibraryOwner, page_id: &str, page: &Value) {
        self.page_saves += 1;
        if !self.owns_pages(owner) {
            return;
        }
        if self.pages.active_page_id.as_deref() == Some(page_id) {
            if let Some(view) = self.pages.view.as_mut() {
                view["page"] = page.clone();
            }
        }
        let mut tree = self.pages.tree.clone();
        for item in tree.iter_mut().filter(|item| item.id == page_id) {
            item.title = text_of(page, "title").to_string();
        }
        self.show_pages(tree);
    }
}

fn pages_path(owner: &LibraryOwner) -> String {
    format!("{}/pages", owner.path())
}

impl Library {
    pub(super) async fn load_pages(&self, owner: &LibraryOwner) -> Result<Value, ApiError> {
        let turn = self.next_page_tree();
        let tree = rows(self.list(&pages_path(owner)).await?);
        self.show_pages(owner, turn, tree);
        Ok(Value::Null)
    }

    fn next_page_tree(&self) -> u64 {
        self.quietly(|data| {
            data.page_tree_turn += 1;
            data.page_tree_turn
        })
    }

    /// Unless they are of a document that was left, or older than the ones
    /// already there.
    fn show_pages(&self, owner: &LibraryOwner, turn: u64, tree: Vec<DocPageItem>) {
        self.change(Part::Pages, |data| {
            if data.pages.owner.is_none() {
                data.pages.owner = Some(owner.clone());
            }
            if data.owns_pages(owner) && turn > data.page_tree_shown {
                data.page_tree_shown = turn;
                data.show_pages(tree);
            }
        });
    }

    pub(super) async fn peek_pages(&self, owner: &LibraryOwner) -> Result<Value, ApiError> {
        let tree = rows(self.list(&pages_path(owner)).await?);
        self.change(Part::Pages, |data| data.pages.pages_by_owner.insert(owner.key(), tree));
        Ok(Value::Null)
    }

    /// The document of a node is opened. If it is another one the open page is
    /// closed; if it is the same it stays, because a link to a page asks for
    /// the page before the document is there.
    pub(super) async fn enter_pages(&self, owner: LibraryOwner, turn: u64) -> Result<Value, ApiError> {
        let fresh = self.change(Part::Pages, |data| {
            if turn < data.pages.turn {
                return false;
            }
            data.pages.turn = turn;
            if !data.owns_pages(&owner) {
                data.own_pages(&owner);
                data.close_open_page();
            }
            true
        });
        if fresh { self.load_pages(&owner).await } else { Ok(Value::Null) }
    }

    pub(super) fn leave_pages(&self, turn: u64) -> Value {
        self.change(Part::Pages, |data| {
            if turn >= data.pages.turn {
                data.pages = LibraryPages {
                    revision: data.pages.revision,
                    turn,
                    pages_by_owner: std::mem::take(&mut data.pages.pages_by_owner),
                    ..LibraryPages::default()
                };
            }
        });
        Value::Null
    }

    /// Without a `turn` it was not asked for by the screen, and is shown only
    /// if nothing else was meanwhile.
    pub(super) async fn open_page(&self, owner: LibraryOwner, page_id: String, turn: Option<u64>) -> Result<Value, ApiError> {
        let turn = turn.unwrap_or_else(|| self.read(|data| data.pages.turn));
        let opened = self.change(Part::Pages, |data| {
            if turn < data.pages.turn {
                return None;
            }
            data.pages.turn = turn;
            data.page_opens += 1;
            if !data.owns_pages(&owner) {
                data.own_pages(&owner);
            }
            data.pages.active_page_id = Some(page_id.clone());
            data.pages.view = None;
            data.pages.loading_page = true;
            Some(data.page_opens)
        });
        let Some(opened) = opened else { return Ok(Value::Null) };
        loop {
            let saves = self.read(|data| data.page_saves);
            let answer = self.fetch(&format!("{}/{page_id}", pages_path(&owner))).await;
            let settled = self.change(Part::Pages, |data| {
                // Not by `turn`: its document is entered while the page comes.
                if data.page_opens != opened || data.pages.active_page_id.as_ref() != Some(&page_id) {
                    return true;
                }
                // Saved meanwhile: this is the text from before.
                if answer.is_ok() && data.page_saves != saves {
                    return false;
                }
                if let Ok(view) = &answer {
                    data.pages.view = view.clone();
                }
                data.pages.loading_page = false;
                true
            });
            if settled {
                return answer.map(|_| Value::Null);
            }
        }
    }

    pub(super) fn close_page(&self, turn: u64) -> Value {
        self.change(Part::Pages, |data| {
            if turn >= data.pages.turn {
                data.pages.turn = turn;
                data.close_open_page();
            }
        });
        Value::Null
    }

    pub(super) async fn create_page(&self, owner: LibraryOwner, parent_id: Option<String>, title: &str) -> Result<Value, ApiError> {
        let turn = self.read(|data| data.pages.turn);
        let mut body = json!({ "title": title });
        if let Some(parent) = parent_id {
            body["parentId"] = json!(parent);
        }
        let page = self.send("POST", &pages_path(&owner), Some(body)).await?.unwrap_or_default();
        self.load_pages(&owner).await?;
        // Whoever went somewhere else meanwhile is not brought back.
        if let (Some(id), true) = (page["id"].as_str(), self.read(|data| data.pages.turn == turn)) {
            self.open_page(owner, id.to_string(), None).await?;
        }
        Ok(page)
    }

    /// Answers the version that was left, as in a tab.
    pub(super) async fn save_page(
        &self,
        owner: &LibraryOwner,
        page_id: &str,
        title: Option<String>,
        body: Option<String>,
        base_hash: Option<String>,
    ) -> Result<Value, ApiError> {
        let mut fields = Map::new();
        if let Some(title) = title {
            fields.insert("title".into(), json!(title));
        }
        if let Some(body) = body {
            fields.insert("body".into(), json!(body));
            if let Some(hash) = base_hash.filter(|hash| !hash.is_empty()) {
                fields.insert("baseHash".into(), json!(hash));
            }
        }
        let Some(page) = self.save_text(Place::Page(owner, page_id), fields).await? else { return Ok(Value::Null) };
        self.change(Part::Pages, |data| data.adopt_page(owner, page_id, &page));
        Ok(page["bodyHash"].clone())
    }

    pub(super) async fn move_page(&self, owner: &LibraryOwner, page_id: &str, to: LibraryMove) -> Result<Value, ApiError> {
        let turn = self.next_page_tree();
        let before = self.change(Part::Pages, |data| {
            if !data.owns_pages(owner) {
                return None;
            }
            data.page_tree_shown = turn;
            let before = data.pages.tree.clone();
            data.show_pages(placed(&before, page_id, &to));
            Some(before)
        });
        let answer = self.send("POST", &format!("{}/{page_id}/move", pages_path(owner)), Some(json!(to))).await;
        self.change(Part::Pages, |data| {
            // Something moved after this: what comes next tells it all.
            let Some(before) = before.filter(|_| data.owns_pages(owner) && data.page_tree_shown == turn) else { return };
            match &answer {
                Ok(Some(tree)) if tree.is_array() => data.show_pages(rows(tree.clone())),
                _ => data.show_pages(before),
            }
        });
        answer.map(|_| Value::Null)
    }

    pub(super) async fn drop_page(&self, owner: &LibraryOwner, page_id: &str, target: &str, at: LibraryDrop) -> Result<Value, ApiError> {
        let to = self.read(|data| data.owns_pages(owner).then(|| drop_page_body(&data.pages.tree, page_id, target, at.into())).flatten());
        match to.and_then(|to| serde_json::from_value(to).ok()) {
            Some(to) => self.move_page(owner, page_id, to).await,
            None => Ok(Value::Null),
        }
    }

    pub(super) async fn trash_page(&self, owner: &LibraryOwner, page_id: &str) -> Result<Value, ApiError> {
        let answer = self.send("DELETE", &format!("{}/{page_id}", pages_path(owner)), None).await?.unwrap_or_default();
        let turn = self.next_page_tree();
        let gone = self.change(Part::Pages, |data| {
            let gone = with_descendants(data.pages.tree.iter().map(|page| (page.id.as_str(), page.parent_id.as_deref())), page_id);
            if data.owns_pages(owner) {
                data.page_tree_shown = turn;
                let left = data.pages.tree.iter().filter(|page| !gone.contains(&page.id)).cloned().collect();
                data.show_pages(left);
                if data.pages.active_page_id.as_ref().is_some_and(|open| gone.contains(open)) {
                    data.close_open_page();
                }
            }
            gone.len()
        });
        Ok(Some(answer["pages"].clone()).filter(Value::is_number).unwrap_or_else(|| json!(gone)))
    }

    pub(super) async fn load_page_trash(&self, owner: &LibraryOwner) -> Result<Value, ApiError> {
        self.change(Part::Pages, |data| data.pages.loading_trash = true);
        let answer = self.list(&format!("{}?trashed=1", pages_path(owner))).await;
        self.change(Part::Pages, |data| {
            data.pages.loading_trash = false;
            if let Ok(list) = &answer {
                if data.pages.owner.as_ref().is_none_or(|open| open == owner) {
                    data.pages.trash = rows(list.clone());
                }
            }
        });
        answer.map(|_| Value::Null)
    }

    pub(super) async fn restore_page(&self, owner: &LibraryOwner, page_id: &str) -> Result<Value, ApiError> {
        self.send("POST", &format!("{}/{page_id}/restore", pages_path(owner)), Some(json!({}))).await?;
        self.change(Part::Pages, |data| data.pages.trash.retain(|page| page.id != page_id));
        self.load_pages(owner).await
    }

    pub(super) async fn restore_page_version(&self, owner: &LibraryOwner, page_id: &str, version_id: &str) -> Result<Value, ApiError> {
        let page = self.send("POST", &format!("{}/{page_id}/versions/{version_id}/restore", pages_path(owner)), Some(json!({}))).await?;
        if let Some(page) = page {
            self.change(Part::Pages, |data| data.adopt_page(owner, page_id, &page));
        }
        Ok(Value::Null)
    }
}
