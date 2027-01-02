//! The `.md` of the repos tied to a space: read only, what is there now.

use serde_json::{json, Value};

use super::{escaped, number, Library, Part};
use crate::ApiError;

/// A segment of an address as it is written in the repo.
fn decoded(segment: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(segment.len());
    let mut rest = segment.as_bytes();
    while let Some((byte, after)) = rest.split_first() {
        rest = after;
        if *byte == b'%' {
            let hex = std::str::from_utf8(rest.get(..2)?).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            rest = &rest[2..];
        } else {
            bytes.push(*byte);
        }
    }
    String::from_utf8(bytes).ok()
}

/// The repo and the path of a `.md` on GitHub
/// (`github.com/<owner>/<repo>/blob/<branch>/<path>.md`). A branch with
/// slashes reads wrong: then it is not found, and the link stays a link to
/// GitHub.
fn repo_file(url: &str) -> Option<(String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let (host, path) = rest.split_once('/')?;
    if !scheme.eq_ignore_ascii_case("https") || !host.eq_ignore_ascii_case("github.com") {
        return None;
    }
    let path = path.split(['?', '#']).next()?;
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let [owner, repo, "blob", _, file @ ..] = parts.as_slice() else { return None };
    let file = file.iter().map(|part| decoded(part)).collect::<Option<Vec<_>>>()?.join("/");
    let name = file.to_ascii_lowercase();
    (name.ends_with(".md") || name.ends_with(".markdown")).then(|| (format!("{owner}/{repo}"), file))
}

fn is_of(doc: &Value, repo_id: i64) -> bool {
    number(&doc["repoId"]) == Some(repo_id)
}

impl Library {
    /// Once for each space; `force` is for after something changed.
    pub(super) async fn load_repo_docs(&self, space_id: &str, force: bool) -> Result<Value, ApiError> {
        let waiting = self.quietly(|data| data.space_turns.entry(space_id.to_string()).or_default().clone());
        // Whoever asks meanwhile waits for the same answer.
        let _one_at_a_time = waiting.lock().await;
        if !force && self.read(|data| data.repo.by_space.contains_key(space_id)) {
            self.change(Part::Repo, |_| ());
            return Ok(Value::Null);
        }
        let groups = self.list(&format!("/api/v1/repo-docs?spaceId={}", escaped(space_id))).await?;
        self.change(Part::Repo, |data| data.repo.by_space.insert(space_id.to_string(), groups));
        Ok(Value::Null)
    }

    pub(super) async fn open_repo_doc(&self, id: &str, turn: u64) -> Result<Value, ApiError> {
        self.change(Part::Repo, |data| data.repo.turn = turn.max(data.repo.turn));
        let doc = self.fetch(&format!("/api/v1/repo-docs/{}", escaped(id))).await?;
        let doc = doc.ok_or_else(|| ApiError::Server { status: 404, code: "not-found".into(), message: "not-found".into() })?;
        self.change(Part::Repo, |data| {
            if data.repo.turn == turn {
                data.repo.open = Some(doc.clone());
            }
        });
        Ok(doc)
    }

    pub(super) fn close_repo_doc(&self, turn: u64) -> Value {
        self.change(Part::Repo, |data| {
            if turn >= data.repo.turn {
                data.repo.turn = turn;
                data.repo.open = None;
            }
        });
        Value::Null
    }

    /// Kept by address, also the ones that are not there: a page with ten of
    /// them does not ask ten times whenever it is painted.
    pub(super) async fn find_repo_doc(&self, org_id: Option<String>, url: &str, again: bool) -> Value {
        let (Some((repo, path)), Some(org_id)) = (repo_file(url), org_id) else { return Value::Null };
        let of_another = self.read(|data| data.links_org.as_ref() != Some(&org_id));
        if of_another {
            self.change(Part::Repo, |data| {
                data.links_org = Some(org_id.clone());
                data.repo.by_url.clear();
            });
        }
        if let Some(known) = self.read(|data| data.repo.by_url.get(url).filter(|_| !again).cloned()) {
            return known.unwrap_or_default();
        }
        let query = format!("orgId={}&repo={}&path={}", escaped(&org_id), escaped(&repo), escaped(&path));
        let doc = self.fetch(&format!("/api/v1/repo-docs/lookup?{query}")).await.unwrap_or_default();
        self.change(Part::Repo, |data| {
            if data.links_org.as_ref() == Some(&org_id) {
                data.repo.by_url.insert(url.to_string(), doc.clone());
            }
        });
        doc.unwrap_or_default()
    }

    pub(super) fn forget_repo_links(&self) -> Value {
        self.change(Part::Repo, |data| data.repo.by_url.clear());
        Value::Null
    }

    /// The `.md` of a repo changed: only what shows them is asked for again,
    /// and what there was stays until it arrives.
    pub(super) async fn repo_docs_changed(&self, space_id: &str, repo_id: i64) -> Value {
        let (listed, open, org_id, links) = self.read(|data| {
            let open = data.repo.open.as_ref().filter(|doc| is_of(doc, repo_id)).and_then(|doc| doc["id"].as_str());
            let cited = data.repo.by_url.iter().filter(|(_, doc)| doc.as_ref().is_some_and(|doc| is_of(doc, repo_id)));
            (data.repo.by_space.contains_key(space_id), open.map(str::to_string), data.links_org.clone(), cited.map(|(url, _)| url.clone()).collect::<Vec<_>>())
        });
        if listed {
            let _ = self.load_repo_docs(space_id, true).await;
        }
        if let Some(id) = open {
            // Gone from the repo, what was being read stays: taking it away
            // from under whoever reads is worse than telling it next time.
            if let Ok(Some(doc)) = self.fetch(&format!("/api/v1/repo-docs/{}", escaped(&id))).await {
                self.change(Part::Repo, |data| {
                    if data.repo.open.as_ref().is_some_and(|open| open["id"] == json!(id)) {
                        data.repo.open = Some(doc);
                    }
                });
            }
        }
        for url in links {
            self.find_repo_doc(org_id.clone(), &url, true).await;
        }
        Value::Null
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Breakage it catches: an address of something else taken for a `.md`, or
    /// a path asked for still escaped, which the repo does not have.
    #[test]
    fn a_github_address_names_a_file_of_a_repo() {
        let file = |repo: &str, path: &str| Some((repo.to_string(), path.to_string()));
        assert_eq!(repo_file("https://github.com/acme/web/blob/main/docs/gu%C3%ADa%20uno.md#pasos"), file("acme/web", "docs/guía uno.md"));
        assert_eq!(repo_file("https://GitHub.com/acme/web/blob/main/README.MD?plain=1"), file("acme/web", "README.MD"));
        assert_eq!(repo_file("https://github.com/acme/web/blob/main/a.markdown"), file("acme/web", "a.markdown"));
        for other in [
            "http://github.com/acme/web/blob/main/a.md",
            "https://github.com.evil.test/acme/web/blob/main/a.md",
            "https://github.com/acme/web/tree/main/a.md",
            "https://github.com/acme/web/blob/main/a.rs",
            "https://github.com/acme/web/blob/a.md",
            "https://github.com/acme/web/blob/main/%E0%A4%A.md",
            "docs/a.md",
        ] {
            assert_eq!(repo_file(other), None, "{other}");
        }
    }
}
