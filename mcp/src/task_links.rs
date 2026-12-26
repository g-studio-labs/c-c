//! Typed links from a task to a page or a section (command-and-control-764):
//! the `links`, `unlink` and `reviewLinks` arguments, what `get_task` says
//! about them, and the warning for a deliverable without a requirement.

use serde_json::{json, Value};

use crate::server::{api_delete, api_get, api_post, api_put, urlencode, Cfg};

const RELATIONS: [&str; 3] = ["satisfies", "planned_in", "documents"];

pub(crate) fn links_schema() -> Value {
    json!({
        "type": "array",
        "description": "Typed links to documentation. `satisfies`: the requirement the client or the team asked for, which the task has to meet (link the SECTION: get_task then carries its text and says when it changes). `planned_in`: the plan it comes from. `documents`: what the task left written. A target already linked changes its type.",
        "items": {
            "type": "object",
            "properties": {
                "rel": { "type": "string", "enum": RELATIONS },
                "pageId": { "type": "string", "description": "The doc page. Needed unless `section` is a sectionId." },
                "section": { "type": "string", "description": "A heading's text in that page, or a sectionId (get_doc, get_doc_page). Without it the whole page is linked." }
            },
            "required": ["rel"]
        }
    })
}

/// The link arguments of one call, checked before anything is written.
#[derive(Default)]
pub(crate) struct Changes {
    set: Vec<Value>,
    unlink: Vec<String>,
    review: Vec<String>,
}

impl Changes {
    pub(crate) fn is_empty(&self) -> bool {
        self.set.is_empty() && self.unlink.is_empty() && self.review.is_empty()
    }

    /// `org_id` is only asked for when a section is named by its heading.
    pub(crate) fn read(cfg: &Cfg, args: &Value, org_id: impl FnOnce() -> Result<String, String>) -> Result<Self, String> {
        let ids = |key: &str| -> Result<Vec<String>, String> {
            match args.get(key) {
                None | Some(Value::Null) => Ok(vec![]),
                Some(v) => v
                    .as_array()
                    .and_then(|a| a.iter().map(|x| x.as_str().map(str::to_string)).collect())
                    .ok_or_else(|| format!("{key} must be an array of link ids (get_task: links[].id)")),
            }
        };
        let mut out = Changes { set: vec![], unlink: ids("unlink")?, review: ids("reviewLinks")? };
        let wanted = match args.get("links") {
            None | Some(Value::Null) => return Ok(out),
            Some(v) => v.as_array().ok_or("links must be an array of {rel, pageId, section}")?,
        };
        let mut org = Some(org_id);
        let mut org_id = String::new();
        for link in wanted {
            let text = |k: &str| link.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
            let rel = text("rel").filter(|r| RELATIONS.contains(r)).ok_or("links[].rel must be satisfies, planned_in or documents")?;
            let body = match (text("section"), text("pageId")) {
                (Some(section), _) if looks_like_id(section) => json!({ "rel": rel, "sectionId": section }),
                (Some(heading), Some(page)) => {
                    if let Some(ask) = org.take() {
                        org_id = ask()?;
                    }
                    json!({ "rel": rel, "sectionId": section_id(cfg, &org_id, page, heading)? })
                }
                (Some(_), None) => return Err("links[].section by heading needs pageId".into()),
                (None, Some(page)) => json!({ "rel": rel, "pageId": page }),
                (None, None) => return Err("each link needs pageId or section".into()),
            };
            out.set.push(body);
        }
        Ok(out)
    }

    pub(crate) fn apply(&self, cfg: &Cfg, task_id: &str) -> Result<(), String> {
        let base = format!("/api/v1/tasks/{}/links", urlencode(task_id));
        for body in &self.set {
            api_put(cfg, &base, body.clone())?;
        }
        for id in &self.review {
            api_post(cfg, &format!("{base}/{}/review", urlencode(id)), json!({}))?;
        }
        for id in &self.unlink {
            api_delete(cfg, &format!("{base}/{}", urlencode(id)))?;
        }
        Ok(())
    }
}

/// The doc pages a text cites, as `[[id]]` or as a cac link with `page=id`.
fn cited(text: &str) -> impl Iterator<Item = &str> {
    let bracketed = text.split("[[").skip(1).filter_map(|rest| rest.split_once("]]").map(|(id, _)| id.trim()));
    let linked = text.split("page=").skip(1).filter_map(|rest| rest.get(..36));
    bracketed.chain(linked).filter(|id| looks_like_id(id))
}

/// The relation a page's title hints at. A requirement is only proposed when
/// the title says so: a wrong one is worse than none.
fn guess_relation(title: &str, written_about: bool) -> &'static str {
    let title = title.to_lowercase();
    let has = |words: &[&str]| title.split(|c: char| !c.is_alphanumeric()).any(|t| words.iter().any(|w| t.starts_with(w)));
    if has(&["requerimiento", "requisito", "requirement", "especificaci", "specification"]) {
        "satisfies"
    } else if has(&["plan", "propuesta", "proposal", "diseño", "design"]) || !written_about {
        "planned_in"
    } else {
        "documents"
    }
}

/// Links ready to accept for the pages a write cited without `links`. Nothing
/// is saved, and failing to look a page up never fails the write.
pub(crate) fn suggest(cfg: &Cfg, args: &Value, detail: &Value) -> Option<Value> {
    if args.get("links").is_some_and(|l| !l.is_null()) {
        return None;
    }
    let mut found: Vec<(&str, bool)> = vec![];
    let explicit = args.get("pages").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    let described = args.get("description").and_then(Value::as_str).into_iter().flat_map(cited).chain(explicit);
    let written = ["handoff", "comment"].into_iter().filter_map(|k| args.get(k).and_then(Value::as_str)).flat_map(cited);
    for (id, after_the_fact) in described.map(|id| (id, false)).chain(written.map(|id| (id, true))) {
        if !found.iter().any(|(seen, _)| *seen == id) {
            found.push((id, after_the_fact));
        }
    }
    let linked = detail.get("links").and_then(Value::as_array);
    found.retain(|(id, _)| !linked.is_some_and(|l| l.iter().any(|x| x["pageId"] == *id)));
    let org = detail.pointer("/task/orgId").and_then(Value::as_str)?;
    if found.is_empty() {
        return None;
    }
    let ids = found.iter().map(|(id, _)| *id).collect::<Vec<_>>().join(",");
    let pages = api_get(cfg, &format!("/api/v1/docs/pages?orgId={}&ids={}", urlencode(org), urlencode(&ids))).ok()?;
    let links: Vec<Value> = found
        .iter()
        .filter_map(|(id, after_the_fact)| {
            let page = pages.as_array()?.iter().find(|p| p["id"] == *id)?;
            let title = page["title"].as_str().unwrap_or_default();
            Some(json!({ "rel": guess_relation(title, *after_the_fact), "pageId": id, "title": title }))
        })
        .collect();
    (!links.is_empty()).then(|| {
        json!({
            "note": "Cited but not linked, and nothing was saved. Check each rel (satisfies = what the task has to meet, planned_in = the plan, documents = what it left written), add `section` when only part of a page applies, and send them: update_task {id, links}.",
            "links": links,
        })
    })
}

fn looks_like_id(s: &str) -> bool {
    s.len() == 36 && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

fn section_id(cfg: &Cfg, org_id: &str, page: &str, heading: &str) -> Result<String, String> {
    let hits = api_get(cfg, &format!("/api/v1/docs/pages?orgId={}&ids={}", urlencode(org_id), urlencode(page)))?;
    let hit = hits.as_array().and_then(|a| a.first()).ok_or_else(|| format!("Doc page {page} not found in this organization"))?;
    let field = |k: &str| hit.get(k).and_then(Value::as_str).unwrap_or("");
    let view = api_get(cfg, &format!("/api/v1/docs/{}/{}/pages/{}", field("ownerKind"), urlencode(field("ownerId")), urlencode(page)))?;
    let sections = view.pointer("/page/sections").and_then(Value::as_array).cloned().unwrap_or_default();
    let plain = |s: &str| s.trim().trim_start_matches('#').trim().to_lowercase();
    let title = |s: &Value| s.get("heading").and_then(Value::as_str).unwrap_or("").to_string();
    let found: Vec<&Value> = sections.iter().filter(|s| plain(&title(s)) == plain(heading)).collect();
    match found.as_slice() {
        [one] => Ok(one.get("id").and_then(Value::as_str).unwrap_or("").to_string()),
        [] => Err(format!(
            "No section \"{heading}\" in that page. Its headings: {}",
            sections.iter().map(title).collect::<Vec<_>>().join(" | ")
        )),
        _ => Err(format!("Several sections are titled \"{heading}\": pass the sectionId")),
    }
}

/// Puts what the task has to meet ahead of everything else in `get_task`,
/// changed requirements first, so it is not one more link among the comments.
pub(crate) fn surface_requirements(d: &mut Value) {
    let Some(links) = d.get_mut("links").and_then(Value::as_array_mut) else {
        return;
    };
    let mut items = vec![];
    let mut whole_page = false;
    let mut without_text = 0;
    for link in links.iter_mut().filter(|l| l["rel"] == "satisfies") {
        let mut item = link.clone();
        let Some(fields) = item.as_object_mut() else { continue };
        for noise in ["rel", "linkedHash", "linkedAt", "ownerKind", "ownerId", "path"] {
            fields.shift_remove(noise);
        }
        // Over the total cap: counted, and left in `links`, so that hundreds
        // of links are not said twice.
        if link["textTruncated"] == true && link.get("text").is_none() && link["changed"] != true {
            without_text += 1;
            continue;
        }
        if link.get("sectionId").is_none() {
            whole_page = true;
        } else if link["textTruncated"] == true {
            item["readTheRest"] = json!({
                "tool": if link.get("pageId").is_some() { "get_doc_page" } else { "get_doc" },
                "kind": link["ownerKind"], "ownerId": link["ownerId"],
                "pageId": link.get("pageId"), "tab": link.get("tab"), "section": link["sectionId"],
            });
        }
        items.push(item);
        // Said once, above.
        if let Some(l) = link.as_object_mut() {
            l.shift_remove("text");
            l.shift_remove("textTruncated");
        }
    }
    if items.is_empty() && without_text == 0 {
        return;
    }
    items.sort_by_key(|i| i["changed"] != true);
    let mut block = serde_json::Map::new();
    block.insert("note".into(), json!("What this task has to meet."));
    if items.iter().any(|i| i["changed"] == true) {
        block.insert("changed".into(), json!("A requirement changed since it was linked: read it again before going on, then pass its id in update_task reviewLinks."));
    }
    block.insert("items".into(), Value::Array(items));
    if without_text > 0 {
        block.insert("withoutText".into(), json!(format!("{without_text} more requirements did not fit here: they are in links[] with textTruncated; read each section with get_doc_page or get_doc.")));
    }
    if whole_page {
        block.insert("hint".into(), json!("A whole page is linked, so its text does not come here: link the section (links[].section)."));
    }
    let Some(detail) = d.as_object_mut() else { return };
    detail.shift_remove("requirementsWithoutText");
    let rest = std::mem::take(detail);
    detail.insert("requirements".into(), Value::Object(block));
    detail.extend(rest);
}

/// The warning for starting or closing a deliverable (a task without a
/// parent) that links no requirement. It warns; nothing is blocked.
pub(crate) fn missing_requirement(detail: &Value) -> Option<&'static str> {
    let parent = detail.pointer("/task/parentId").and_then(Value::as_str).unwrap_or("");
    let has = detail.get("links").and_then(Value::as_array).is_some_and(|l| l.iter().any(|x| x["rel"] == "satisfies" && x["removed"] != true));
    (parent.is_empty() && !has).then_some(
        "This deliverable links no requirement. Link the section it has to meet: update_task links [{rel: \"satisfies\", pageId, section}].",
    )
}

/// Which tasks cover each section of a page, for `get_doc_page`. Nothing when
/// no task is linked, or when the server does not know about it.
pub(crate) fn attach_coverage(cfg: &Cfg, kind: &str, owner: &str, page: &str, out: &mut Value) {
    let Ok(c) = api_get(cfg, &format!("/api/v1/docs/{kind}/{owner}/pages/{page}/coverage")) else {
        return;
    };
    let tasks = |v: &Value| -> Vec<String> {
        v.as_array()
            .into_iter()
            .flatten()
            .map(|t| {
                let name = t["ref"].as_str().filter(|r| !r.is_empty()).or(t["taskId"].as_str()).unwrap_or("");
                let changed = if t["changed"] == true { ", changed since linked" } else { "" };
                format!("{name} ({} {}{changed})", t["rel"].as_str().unwrap_or(""), t["status"].as_str().unwrap_or(""))
            })
            .collect()
    };
    let sections: Vec<Value> = c["sections"].as_array().cloned().unwrap_or_default();
    let covered: Vec<Value> = sections
        .iter()
        .filter(|s| !tasks(&s["tasks"]).is_empty())
        .map(|s| json!({ "section": s["heading"], "tasks": tasks(&s["tasks"]) }))
        .collect();
    let whole = tasks(&c["tasks"]);
    if covered.is_empty() && whole.is_empty() {
        return;
    }
    let without: Vec<&Value> = sections.iter().filter(|s| tasks(&s["tasks"]).is_empty()).map(|s| &s["heading"]).collect();
    out["linkedTasks"] = json!({ "wholePage": whole, "sections": covered, "sectionsWithNone": without });
}
