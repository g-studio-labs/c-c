//! Linked documentation pages and outbound messages on task detail.

use super::sheet::{client_reads, said_at};
use super::{refused, DocPageHit, TaskDetail, TaskPatch, Tasks};
use crate::texts::{text, text_with, Locale};
use crate::ApiError;

/// Display model for a live documentation page linked on a task.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct SheetDocPage {
    pub page_id: String,
    pub title: String,
    pub path: String,
    pub url: String,
    /// True when a writer can remove this page link from the task description.
    pub removable: bool,
}

/// Read-only display model for an approved outbound message recorded on a task.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct SheetOutboundMessage {
    pub request_code: String,
    pub destination: String,
    /// Validated `http://`, `https://`, or `mailto:` destination URL, if safe.
    pub destination_url: Option<String>,
    pub final_text: String,
    pub approved_line: String,
    /// Validated `http://`, `https://`, or `mailto:` published URL, if safe.
    pub sent_url: Option<String>,
    pub sent_line: Option<String>,
}

/// Allows only `http://`, `https://` (with a host), or `mailto:` (with an address) URLs.
pub fn safe_external_url(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    let (scheme, rest) = trimmed.split_once(':')?;
    if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") {
        if !rest.starts_with("//") {
            return None;
        }
        let parsed = reqwest::Url::parse(trimmed).ok()?;
        let has_host = parsed.has_host() && !parsed.host_str().unwrap_or("").is_empty();
        return has_host.then(|| trimmed.to_string());
    }
    if scheme.eq_ignore_ascii_case("mailto") {
        if rest.starts_with("//") {
            return None;
        }
        let recipient = rest.split('?').next().unwrap_or("").trim();
        if recipient.is_empty() {
            return None;
        }
        let _ = reqwest::Url::parse(trimmed).ok()?;
        return Some(trimmed.to_string());
    }
    None
}

/// Whether `[[` doc page linking is permitted in this composer context.
pub fn doc_links_allowed(task_client_reads: bool, internal: bool) -> bool {
    !task_client_reads || internal
}

/// Org-scoped endpoint for searching non-deleted documentation pages.
pub fn doc_page_search_route(org_id: &str, query: &str) -> String {
    format!(
        "/api/v1/docs/pages?orgId={}&q={}",
        crate::chat::query_escaped(org_id.trim()),
        crate::chat::query_escaped(query.trim())
    )
}

/// Canonical app URL for a doc page (`/tasks?doc=<kind>:<ownerId>&page=<pageId>`).
pub fn canonical_doc_page_url(owner_kind: &str, owner_id: &str, page_id: &str, url: &str) -> String {
    let url = url.trim();
    if !url.is_empty() {
        return url.to_string();
    }
    let (kind, owner, page) = (owner_kind.trim(), owner_id.trim(), page_id.trim());
    if kind.is_empty() || owner.is_empty() || page.is_empty() {
        return String::new();
    }
    format!("/tasks?doc={kind}:{owner}&page={page}")
}

fn escaped_markdown_title(title: &str) -> String {
    let title = title.trim();
    if title.is_empty() {
        return "Untitled".to_string();
    }
    let mut out = String::with_capacity(title.len());
    for ch in title.chars() {
        match ch {
            '[' | ']' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            '\n' | '\r' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

fn is_page_param_boundary(next: Option<char>) -> bool {
    matches!(next, None | Some('&' | '#' | ')' | '>' | '"' | '\'')) || next.is_some_and(char::is_whitespace)
}

fn url_targets_page(url: &str, page_id: &str) -> bool {
    if page_id.is_empty() {
        return false;
    }
    let query = match url.split_once('?') {
        Some((_, q)) => q.split('#').next().unwrap_or(""),
        None => return false,
    };
    query.split('&').any(|pair| pair.strip_prefix("page=").is_some_and(|val| val == page_id))
}

/// Returns true when `description` contains a doc link or token targeting `page_id`.
pub fn description_links_page(description: &str, page_id: &str) -> bool {
    let page_id = page_id.trim();
    if page_id.is_empty() {
        return false;
    }
    if description.contains(&format!("[[{page_id}]]")) {
        return true;
    }
    for prefix in ["?page=", "&page="] {
        let needle = format!("{prefix}{page_id}");
        let mut rest = description;
        while let Some(at) = rest.find(&needle) {
            let after = &rest[at + needle.len()..];
            if is_page_param_boundary(after.chars().next()) {
                return true;
            }
            rest = &rest[at + prefix.len()..];
        }
    }
    false
}

/// Appends `[Title](canonical_url)` to `description` if `page` is not already linked.
pub fn append_doc_page_link(description: &str, page: &DocPageHit) -> Option<String> {
    let page_id = page.id.trim();
    if page_id.is_empty() || description_links_page(description, page_id) {
        return None;
    }
    let url = canonical_doc_page_url(&page.owner_kind, &page.owner_id, page_id, &page.url);
    if url.is_empty() {
        return None;
    }
    let link = format!("[{}]({})", escaped_markdown_title(&page.title), url);
    if description.trim().is_empty() {
        Some(link)
    } else {
        Some(format!("{}\n\n{link}", description.trim_end()))
    }
}

/// Scans `[label](dest ...)` starting at index `start` (which points to `[`).
/// Returns `(end_exclusive, dest_url)` when valid.
fn scan_markdown_link(text: &str, start: usize) -> Option<(usize, &str)> {
    let bytes = text.as_bytes();
    if bytes.get(start) != Some(&b'[') {
        return None;
    }
    let mut i = start + 1;
    let mut bracket_depth = 1usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                i += 2;
                continue;
            }
            b'[' => bracket_depth += 1,
            b']' => {
                bracket_depth -= 1;
                if bracket_depth == 0 {
                    i += 1;
                    break;
                }
            }
            b'\n' | b'\r' => return None,
            _ => {}
        }
        i += 1;
    }
    if bracket_depth != 0 || bytes.get(i) != Some(&b'(') {
        return None;
    }
    let dest_start = i + 1;
    i = dest_start;
    let mut paren_depth = 1usize;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            i += 2;
            continue;
        }
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'(' => paren_depth += 1,
            b')' => {
                paren_depth -= 1;
                if paren_depth == 0 {
                    let inside = text[dest_start..i].trim();
                    let dest = inside.split_whitespace().next().unwrap_or("");
                    let dest = dest.strip_prefix('<').and_then(|s| s.strip_suffix('>')).unwrap_or(dest);
                    return Some((i + 1, dest));
                }
            }
            b'\n' | b'\r' => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

fn bare_doc_url_end(text: &str, start: usize) -> Option<usize> {
    let tail = &text[start..];
    let is_doc_start = tail.starts_with("http://")
        || tail.starts_with("https://")
        || tail.starts_with("/app/tasks?")
        || tail.starts_with("/tasks?")
        || tail.starts_with("/app/docs?")
        || tail.starts_with("/docs?");
    if !is_doc_start {
        return None;
    }
    let len = tail.find(|c: char| c.is_whitespace() || matches!(c, ')' | '>' | '"' | '\'')).unwrap_or(tail.len());
    Some(start + len)
}

fn strip_separator_and_splice_space(out: &mut String, rest: &str) -> usize {
    let mut skip = 0;
    if let Some(trimmed) = out.strip_suffix(" · ") {
        out.truncate(trimmed.len());
    } else if rest.starts_with(" · ") {
        skip += " · ".len();
    }
    let after = &rest[skip..];
    if out.ends_with(' ') && after.starts_with(' ') {
        skip += 1;
    } else if out.is_empty() && after.starts_with(' ') {
        skip += 1;
    }
    skip
}

fn strip_links_in_line(line: &str, page_id: &str, token: &str) -> Option<String> {
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    let mut modified = false;
    while i < line.len() {
        if line[i..].starts_with(token) {
            i += token.len();
            i += strip_separator_and_splice_space(&mut out, &line[i..]);
            modified = true;
            continue;
        }
        if line.as_bytes()[i] == b'[' {
            if let Some((end, dest)) = scan_markdown_link(line, i) {
                if url_targets_page(dest, page_id) {
                    i = end;
                    i += strip_separator_and_splice_space(&mut out, &line[i..]);
                    modified = true;
                    continue;
                }
            }
        }
        if let Some(end) = bare_doc_url_end(line, i) {
            if url_targets_page(&line[i..end], page_id) {
                i = end;
                i += strip_separator_and_splice_space(&mut out, &line[i..]);
                modified = true;
                continue;
            }
        }
        let ch = line[i..].chars().next()?;
        out.push(ch);
        i += ch.len_utf8();
    }
    if !modified {
        return None;
    }
    Some(out.trim_end_matches(|c: char| c == ' ' || c == '\t').to_string())
}

/// Removes markdown links, bare doc URLs, and `[[pageId]]` tokens pointing to `page_id`
/// while preserving all untouched lines byte-for-byte.
/// Returns `None` if `description` did not change.
pub fn remove_doc_page_link(description: &str, page_id: &str) -> Option<String> {
    let page_id = page_id.trim();
    if page_id.is_empty() || !description_links_page(description, page_id) {
        return None;
    }
    let token = format!("[[{page_id}]]");
    let mut kept: Vec<(String, bool)> = Vec::new();
    let mut pending_drop_gap = false;

    for raw_line in description.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let cr = if raw_line.ends_with('\r') { "\r" } else { "" };
        match strip_links_in_line(line, page_id, &token) {
            Some(cleaned) => {
                if cleaned.trim().is_empty() {
                    for (prev, from_drop) in kept.iter_mut().rev() {
                        if prev.trim().is_empty() {
                            *from_drop = true;
                        } else {
                            break;
                        }
                    }
                    pending_drop_gap = true;
                } else {
                    kept.push((format!("{cleaned}{cr}"), false));
                    pending_drop_gap = false;
                }
            }
            None => {
                let is_blank = raw_line.trim().is_empty();
                if is_blank && pending_drop_gap {
                    // Collapse blank lines made redundant by an immediately preceding dropped line.
                    if kept.is_empty() || kept.last().is_some_and(|(prev, _)| prev.trim().is_empty()) {
                        continue;
                    }
                }
                if !is_blank {
                    pending_drop_gap = false;
                }
                kept.push((raw_line.to_string(), pending_drop_gap && is_blank));
            }
        }
    }

    // Remove trailing blank lines only when they were adjacent to a dropped line.
    while kept.last().is_some_and(|(line, from_drop)| *from_drop && line.trim().is_empty()) {
        kept.pop();
    }

    let cleaned: String = kept.into_iter().map(|(line, _)| line).collect::<Vec<_>>().join("\n");
    (cleaned != description).then_some(cleaned)
}

/// Formats `detail.pages` for display in the task sheet.
pub fn sheet_doc_pages(detail: &TaskDetail, locale: Locale, can_edit: bool) -> Vec<SheetDocPage> {
    let untitled = text(locale, "work:docs.untitled");
    detail
        .pages
        .iter()
        .filter(|page| !page.page_id.trim().is_empty())
        .map(|page| {
            let title = if page.title.trim().is_empty() { untitled.clone() } else { page.title.trim().to_string() };
            let url = canonical_doc_page_url(&page.owner_kind, &page.owner_id, &page.page_id, &page.url);
            let removable = can_edit && description_links_page(&detail.task.description, &page.page_id);
            SheetDocPage { page_id: page.page_id.clone(), title, path: page.path.trim().to_string(), url, removable }
        })
        .collect()
}

/// Formats `detail.outbound_messages` for read-only display, strictly validating external URLs.
pub fn sheet_outbound_messages(detail: &TaskDetail, locale: Locale) -> Vec<SheetOutboundMessage> {
    detail
        .outbound_messages
        .iter()
        .map(|message| {
            let when_approved = message
                .approved_at
                .as_deref()
                .map(|at| said_at(locale, at))
                .filter(|formatted| !formatted.is_empty());
            let mut approved_line = match when_approved {
                Some(when) => text_with(locale, "work:task.outbound.approvedByAt", &[("name", &message.approved_by), ("when", &when)]),
                None => text_with(locale, "work:task.outbound.approvedBy", &[("name", &message.approved_by)]),
            };
            if message.edited {
                approved_line = format!("{approved_line} · {}", text(locale, "work:task.outbound.edited"));
            }
            let sent_url = safe_external_url(message.sent_url.as_deref());
            let sent_line = sent_url
                .as_ref()
                .and(message.sent_at.as_deref())
                .map(|at| said_at(locale, at))
                .filter(|formatted| !formatted.is_empty())
                .map(|when| text_with(locale, "work:task.outbound.sentAt", &[("when", &when)]));

            SheetOutboundMessage {
                request_code: message.request_code.clone(),
                destination: message.destination.clone(),
                destination_url: safe_external_url(message.destination_url.as_deref()),
                final_text: message.final_text.clone(),
                approved_line,
                sent_url,
                sent_line,
            }
        })
        .collect()
}

impl Tasks {
    /// Whether the signed-in user can edit tasks in the open task's organization.
    pub fn can_edit_open(&self) -> bool {
        let superadmin = self.core.session().is_some_and(|session| session.superadmin);
        let orgs = self.core.orgs().state();
        let org_id = self
            .state()
            .detail
            .as_ref()
            .map(|detail| detail.task.org_id.clone())
            .filter(|id| !id.is_empty());
        let role = match org_id.as_deref() {
            Some(id) => orgs.orgs.iter().find(|org| org.id == id),
            None => orgs.current(),
        }
        .map(|org| org.role.as_str())
        .unwrap_or_default();
        crate::tree::can_edit_tree(role, superadmin)
    }

    /// Whether `[[` doc page autocomplete is allowed in the open task's editor.
    pub fn doc_links_allowed(&self, internal: bool) -> bool {
        self.can_edit_open()
            && self
                .state()
                .detail
                .as_ref()
                .is_some_and(|detail| doc_links_allowed(client_reads(detail), internal))
    }

    /// Searches non-deleted documentation pages scoped to `org_id`.
    pub async fn search_doc_pages(&self, org_id: &str, query: &str) -> Result<Vec<DocPageHit>, ApiError> {
        if org_id.trim().is_empty() {
            return Ok(Vec::new());
        }
        self.core.get(&doc_page_search_route(org_id, query)).await
    }

    /// Links a same-organization doc page to the open task's description.
    pub async fn link_doc_page(&self, page: &DocPageHit) -> Result<(), ApiError> {
        let detail = self.open_detail()?;
        if !self.can_edit_open() {
            return Err(refused("viewer-read-only", "Read-only viewers cannot edit tasks"));
        }
        if client_reads(&detail) {
            return Err(refused(
                "client-visible-task",
                "Cannot link internal doc pages on a client-visible task description",
            ));
        }
        let Some(next) = append_doc_page_link(&detail.task.description, page) else {
            return Ok(());
        };
        self.update(TaskPatch { description: Some(next), ..TaskPatch::default() }).await
    }

    /// Removes links to `page_id` from the open task's description.
    pub async fn unlink_doc_page(&self, page_id: &str) -> Result<(), ApiError> {
        let detail = self.open_detail()?;
        if !self.can_edit_open() {
            return Err(refused("viewer-read-only", "Read-only viewers cannot edit tasks"));
        }
        let Some(next) = remove_doc_page_link(&detail.task.description, page_id) else {
            return Ok(());
        };
        self.update(TaskPatch { description: Some(next), ..TaskPatch::default() }).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::{OutboundMessage, Task, TaskDocPage};

    fn hit(id: &str, title: &str) -> DocPageHit {
        DocPageHit {
            id: id.into(),
            title: title.into(),
            owner_kind: "space".into(),
            owner_id: "sp1".into(),
            owner_name: "Platform".into(),
            path: "Platform › Guides".into(),
            url: format!("/tasks?doc=space:sp1&page={id}"),
        }
    }

    #[test]
    fn safe_external_url_allows_only_http_https_and_mailto() {
        assert_eq!(
            safe_external_url(Some(" https://example.com/a?x=1#b ")).as_deref(),
            Some("https://example.com/a?x=1#b")
        );
        assert_eq!(safe_external_url(Some("http://localhost:8080/ok")).as_deref(), Some("http://localhost:8080/ok"));
        assert_eq!(safe_external_url(Some("mailto:team@example.com")).as_deref(), Some("mailto:team@example.com"));
        assert_eq!(
            safe_external_url(Some("MAILTO:team@example.com?subject=Hi")).as_deref(),
            Some("MAILTO:team@example.com?subject=Hi")
        );

        for unsafe_url in [
            "",
            "   ",
            "javascript:alert(1)",
            "JAVASCRIPT:alert(1)",
            "data:text/html,<script>alert(1)</script>",
            "vbscript:msgbox(1)",
            "file:///etc/passwd",
            "ftp://example.com/a",
            "http:no-slashes",
            "https://",
            "mailto:",
            "mailto://host/path",
            "mailto:?subject=empty",
            "/tasks?task=1",
            "https://example.com/\nnewline",
        ] {
            assert_eq!(safe_external_url(Some(unsafe_url)), None, "expected rejection for {unsafe_url:?}");
        }
        assert_eq!(safe_external_url(None), None);
    }

    #[test]
    fn append_and_remove_doc_page_link_preserve_other_content() {
        let p1 = hit("pg-1", "Deploy [Prod] Runbook");
        let p2 = hit("pg-2", "Incident Playbook");

        let added = append_doc_page_link("Initial body", &p1).unwrap();
        assert_eq!(added, "Initial body\n\n[Deploy \\[Prod\\] Runbook](/tasks?doc=space:sp1&page=pg-1)");
        assert_eq!(append_doc_page_link(&added, &p1), None);

        let both = append_doc_page_link(&added, &p2).unwrap();
        let after_remove_p1 = remove_doc_page_link(&both, "pg-1").unwrap();
        assert_eq!(
            after_remove_p1,
            "Initial body\n\n[Incident Playbook](/tasks?doc=space:sp1&page=pg-2)"
        );

        let after_remove_p2 = remove_doc_page_link(&after_remove_p1, "pg-2").unwrap();
        assert_eq!(after_remove_p2, "Initial body");

        // Bare URL and MCP separator cleanup.
        let bare = "See https://cac.example.com/tasks?doc=space:sp1&page=pg-1 and [A](/tasks?doc=space:sp1&page=pg-1) · [B](/tasks?doc=space:sp1&page=pg-2)";
        assert_eq!(
            remove_doc_page_link(bare, "pg-1").as_deref(),
            Some("See and [B](/tasks?doc=space:sp1&page=pg-2)")
        );

        // Unrelated page prefix does not match.
        assert!(!description_links_page("[X](/tasks?doc=space:sp1&page=pg-10)", "pg-1"));
        assert_eq!(remove_doc_page_link("[X](/tasks?doc=space:sp1&page=pg-10)", "pg-1"), None);
    }

    #[test]
    fn remove_doc_page_link_preserves_untouched_markdown_byte_for_byte() {
        let untouched_body = "\
- Parent item
  - Nested sub-item  
    - Deep item

```rust
    let spaced = \"two  spaces\";

    // blank line above preserved
    call_fn();
```

| Col A | Col B |
| ----- | ----- |
| a     | b     |";
        let with_link = format!("{untouched_body}\n\n[Runbook](/tasks?doc=space:sp1&page=pg-1)");
        let cleaned = remove_doc_page_link(&with_link, "pg-1").unwrap();
        assert_eq!(cleaned, untouched_body);

        // Removing a link at the top also preserves the fenced block and double blank lines below.
        let top_link = format!("[Runbook](/tasks?doc=space:sp1&page=pg-1)\n\n{untouched_body}");
        assert_eq!(remove_doc_page_link(&top_link, "pg-1").unwrap(), untouched_body);
    }

    #[test]
    fn sheet_outbound_messages_validates_urls_and_formats_locales() {
        let mut detail = TaskDetail {
            task: Task { id: "t1".into(), org_id: "o1".into(), ..Task::default() },
            outbound_messages: vec![
                OutboundMessage {
                    request_code: "req-1".into(),
                    destination: "Basecamp".into(),
                    destination_url: Some("https://3.basecamp.com/1/messages/2".into()),
                    final_text: "  Exact\napproved text  ".into(),
                    edited: true,
                    approved_by: "Ana".into(),
                    approved_at: Some("2026-11-14T20:17:40Z".into()),
                    sent_url: Some("https://3.basecamp.com/1/messages/2#r9".into()),
                    sent_at: Some("2026-11-14T20:20:00Z".into()),
                    ..OutboundMessage::default()
                },
                OutboundMessage {
                    request_code: "req-2".into(),
                    destination: "Unsafe".into(),
                    destination_url: Some("javascript:alert(1)".into()),
                    final_text: "Pending send".into(),
                    edited: false,
                    approved_by: "Bea".into(),
                    sent_url: Some("data:text/html,xss".into()),
                    sent_at: Some("2026-11-14T20:20:00Z".into()),
                    ..OutboundMessage::default()
                },
            ],
            ..TaskDetail::default()
        };

        let en = sheet_outbound_messages(&detail, Locale::En);
        assert_eq!(en[0].destination_url.as_deref(), Some("https://3.basecamp.com/1/messages/2"));
        assert_eq!(en[0].final_text, "  Exact\napproved text  ");
        assert!(en[0].approved_line.contains("Approved by Ana") && en[0].approved_line.contains("edited"));
        assert_eq!(en[0].sent_url.as_deref(), Some("https://3.basecamp.com/1/messages/2#r9"));
        assert!(en[0].sent_line.as_deref().is_some_and(|s| s.starts_with("Sent ")));

        assert_eq!(en[1].destination_url, None);
        assert_eq!(en[1].sent_url, None);
        assert_eq!(en[1].sent_line, None);
        assert_eq!(en[1].approved_line, "Approved by Bea");

        let es = sheet_outbound_messages(&detail, Locale::Es);
        assert!(es[0].approved_line.contains("Aprobado por Ana") && es[0].approved_line.contains("editado"));
        assert!(es[0].sent_line.as_deref().is_some_and(|s| s.starts_with("Enviado ")));

        detail.pages = vec![TaskDocPage {
            page_id: "pg-1".into(),
            title: "".into(),
            owner_kind: "space".into(),
            owner_id: "sp1".into(),
            path: "Platform".into(),
            url: "".into(),
        }];
        detail.task.description = "See [x](/tasks?doc=space:sp1&page=pg-1)".into();
        let pages_en = sheet_doc_pages(&detail, Locale::En, true);
        assert_eq!(pages_en[0].title, "Untitled");
        assert_eq!(pages_en[0].url, "/tasks?doc=space:sp1&page=pg-1");
        assert!(pages_en[0].removable);
        assert!(!sheet_doc_pages(&detail, Locale::En, false)[0].removable);
    }
}
