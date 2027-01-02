//! Typed links of a task to documentation pages and sections
//! (command-and-control-766): what each one is for, and what there is to say
//! about it. The screens only paint this.

use serde_json::json;

use super::sheet::said_at;
use super::{refused, SheetDocPage, TaskDetail, TaskDocLink, Tasks};
use crate::docs::{kind_segment, DocSection};
use crate::nav::NodeKind;
use crate::texts::{text, text_with, Locale};
use crate::ApiError;

/// What a task needs a page for. The order is the order it is shown in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum LinkRelation {
    Requirement,
    Plan,
    Result,
}

impl LinkRelation {
    pub const ALL: [LinkRelation; 3] = [LinkRelation::Requirement, LinkRelation::Plan, LinkRelation::Result];

    pub fn wire(self) -> &'static str {
        match self {
            LinkRelation::Requirement => "satisfies",
            LinkRelation::Plan => "planned_in",
            LinkRelation::Result => "documents",
        }
    }

    pub fn of(wire: &str) -> Option<LinkRelation> {
        Self::ALL.into_iter().find(|relation| relation.wire() == wire)
    }

    /// The catalog key of its name.
    pub fn label_key(self) -> &'static str {
        match self {
            LinkRelation::Requirement => "work:task.docLinks.requirement",
            LinkRelation::Plan => "work:task.docLinks.plan",
            LinkRelation::Result => "work:task.docLinks.result",
        }
    }
}

/// What a link points at when it is written: a page or one of its sections.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum DocLinkTarget {
    Page { id: String },
    Section { id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct SheetLink {
    pub id: String,
    pub relation: LinkRelation,
    /// The same destination, to change its relation. `None` when the link is
    /// not this task's to change (inherited) or its destination is gone.
    pub retarget: Option<DocLinkTarget>,
    pub title: String,
    pub heading: Option<String>,
    pub path: String,
    /// Empty when the destination no longer exists: nothing to open.
    pub url: String,
    /// «La sección cambió desde que se enlazó», until someone reviews it.
    pub changed: Option<String>,
    /// «Esta sección ya no existe».
    pub removed: Option<String>,
    /// «Del entregable proteus-12».
    pub inherited: Option<String>,
    /// «Revisado por Ana, 14/11/26, 14:17:40».
    pub reviewed: Option<String>,
    pub can_remove: bool,
    pub can_review: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct SheetLinkGroup {
    pub relation: LinkRelation,
    pub label: String,
    pub links: Vec<SheetLink>,
}

/// The pages of a task, by what each is for.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct SheetLinks {
    /// Only the ones with something, in `LinkRelation::ALL` order.
    pub groups: Vec<SheetLinkGroup>,
    /// Pages the task only mentions: no typed link points at them.
    pub mentioned: Vec<SheetDocPage>,
    /// «Este entregable no tiene requisito».
    pub missing_requirement: Option<String>,
    pub can_edit: bool,
}

impl SheetLinks {
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty() && self.mentioned.is_empty()
    }
}

/// A deliverable is a task that hangs from no other one.
fn is_deliverable(detail: &TaskDetail) -> bool {
    detail.task.parent_id.as_deref().map_or(true, str::is_empty)
}

fn sheet_link(link: &TaskDocLink, relation: LinkRelation, locale: Locale, can_edit: bool) -> SheetLink {
    let section = link.section_id.clone().filter(|id| !id.is_empty());
    let page = link.page_id.clone().filter(|id| !id.is_empty());
    let target = match (&section, page) {
        (Some(id), _) => Some(DocLinkTarget::Section { id: id.clone() }),
        (None, Some(id)) => Some(DocLinkTarget::Page { id }),
        (None, None) => None,
    };
    // A home tab is said by its own name, like everywhere else.
    let title = match link.tab.as_deref().filter(|tab| crate::docs::DOC_TABS.contains(tab)) {
        Some(tab) => text(locale, &format!("work:docs.{tab}")),
        None if link.title.trim().is_empty() => text(locale, "work:docs.untitled"),
        None => link.title.trim().to_string(),
    };
    let gone = if section.is_some() { "work:task.docLinks.sectionRemoved" } else { "work:task.docLinks.pageRemoved" };
    let changed = if section.is_some() { "work:task.docLinks.sectionChanged" } else { "work:task.docLinks.pageChanged" };
    let own = can_edit && !link.inherited;
    SheetLink {
        id: link.id.clone(),
        relation,
        retarget: target.filter(|_| own && !link.removed),
        title,
        heading: link.heading.clone().filter(|heading| !heading.trim().is_empty()),
        path: link.path.trim().to_string(),
        url: if link.removed { String::new() } else { link.url.trim().to_string() },
        changed: (link.changed && !link.removed).then(|| text(locale, changed)),
        removed: link.removed.then(|| text(locale, gone)),
        inherited: link.inherited.then(|| match link.from_task_ref.as_deref().filter(|r| !r.is_empty()) {
            Some(reference) => text_with(locale, "work:task.docLinks.inheritedFrom", &[("ref", reference)]),
            None => text(locale, "work:task.docLinks.inherited"),
        }),
        reviewed: link.reviewed_at.as_deref().filter(|_| !link.changed).map(|at| {
            text_with(
                locale,
                "work:task.docLinks.reviewedBy",
                &[("who", link.reviewed_by.as_deref().unwrap_or_default()), ("when", &said_at(locale, at))],
            )
        }),
        can_remove: own,
        // Reviewing an inherited one is allowed: it is the same link.
        can_review: can_edit && link.changed && !link.removed,
    }
}

/// `pages` are the ones `sheet_doc_pages` built for the same task.
pub fn sheet_links(detail: &TaskDetail, pages: &[SheetDocPage], locale: Locale, can_edit: bool) -> SheetLinks {
    let groups: Vec<SheetLinkGroup> = LinkRelation::ALL
        .into_iter()
        .filter_map(|relation| {
            let links: Vec<SheetLink> = detail
                .links
                .iter()
                .filter(|link| link.rel == relation.wire())
                .map(|link| sheet_link(link, relation, locale, can_edit))
                .collect();
            (!links.is_empty()).then(|| SheetLinkGroup { relation, label: text(locale, relation.label_key()), links })
        })
        .collect();
    let mentioned = pages
        .iter()
        .filter(|page| !detail.links.iter().any(|link| link.page_id.as_deref() == Some(page.page_id.as_str())))
        .cloned()
        .collect();
    let has_requirement = detail.links.iter().any(|link| link.rel == LinkRelation::Requirement.wire() && !link.removed);
    SheetLinks {
        groups,
        mentioned,
        missing_requirement: (is_deliverable(detail) && !has_requirement).then(|| text(locale, "work:task.docLinks.missing")),
        can_edit,
    }
}

impl Tasks {
    fn links_path(&self) -> Result<String, ApiError> {
        let detail = self.open_detail()?;
        if !self.can_edit_open() {
            return Err(refused("viewer-read-only", "Read-only viewers cannot edit tasks"));
        }
        Ok(format!("/api/v1/tasks/{}/links", detail.task.id))
    }

    /// Links the open task to a page or section. A destination already linked
    /// changes its relation and keeps the version it recorded.
    pub async fn set_link(&self, target: &DocLinkTarget, relation: LinkRelation) -> Result<(), ApiError> {
        let path = self.links_path()?;
        let body = match target {
            DocLinkTarget::Page { id } => json!({ "rel": relation.wire(), "pageId": id }),
            DocLinkTarget::Section { id } => json!({ "rel": relation.wire(), "sectionId": id }),
        };
        self.core.call_ok("PUT", &path, Some(body)).await?;
        self.refresh().await;
        Ok(())
    }

    pub async fn remove_link(&self, link_id: &str) -> Result<(), ApiError> {
        let path = self.links_path()?;
        self.core.call_ok("DELETE", &format!("{path}/{link_id}"), None).await?;
        self.refresh().await;
        Ok(())
    }

    /// «Ya vi lo que cambió»: the link takes the current version.
    pub async fn review_link(&self, link_id: &str) -> Result<(), ApiError> {
        let path = self.links_path()?;
        self.core.call_ok("POST", &format!("{path}/{link_id}/review"), None).await?;
        self.refresh().await;
        Ok(())
    }

    /// The headings of a page, to link one of them instead of all of it.
    pub async fn page_sections(&self, owner_kind: &str, owner_id: &str, page_id: &str) -> Result<Vec<DocSection>, ApiError> {
        let kind = match owner_kind {
            "space" => NodeKind::Space,
            "folder" => NodeKind::Folder,
            "list" => NodeKind::List,
            _ => return Ok(Vec::new()),
        };
        let path = format!("/api/v1/docs/{}/{owner_id}/pages/{page_id}", kind_segment(kind));
        let view: crate::doc_pages::DocPageView = self.core.get(&path).await?;
        Ok(view.page.sections)
    }
}
