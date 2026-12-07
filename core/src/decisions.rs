//! Registrar una decisión (`DecisionForm.tsx`): el mismo formulario desde el
//! documento, desde una tarea y desde un mensaje.
//!
//! Lo escrito es lo mismo en los tres sitios; lo que cambia es la procedencia,
//! y ésa no la escribe nadie: la pone quien llama (`origin`). El registro sólo
//! crece, así que lo único que se valida aquí es que haya un título.

use serde::Deserialize;
use serde_json::{json, Value};

use crate::chat::query_escaped;
use crate::docs::{kind_segment, Docs};
use crate::error::ApiError;
use crate::search::{search_ready, SearchResults};
use crate::texts::{text, Locale};
use crate::Core;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DecisionDraft {
    pub title: String,
    pub body: String,
    pub tag: String,
    /// A qué se aplica, además de de dónde sale (`DecisionLink`).
    pub links: Vec<LinkChoice>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    Task,
    Section,
}

/// Una tarea o una sección elegida para enlazar a la decisión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkChoice {
    pub kind: LinkKind,
    pub id: String,
    pub label: String,
}

/// Una sección tal como la manda `GET /api/v1/docs/sections`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocSectionHit {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub heading: String,
    #[serde(default)]
    pub tab: Option<String>,
    #[serde(default)]
    pub page_title: Option<String>,
    #[serde(default)]
    pub owner_name: String,
}

/// Dónde vive una sección, en palabras: «Proyecto › Runbook › Desplegar».
pub fn section_label(hit: &DocSectionHit, locale: Locale) -> String {
    let tab = hit.tab.as_deref().and_then(|tab| match tab {
        "overview" => Some("work:docs.overview"),
        "runbook" => Some("work:docs.runbook"),
        "decisions" => Some("work:docs.decisions"),
        "links" => Some("work:docs.links"),
        _ => None,
    });
    let place = hit.page_title.clone().filter(|title| !title.is_empty()).or_else(|| tab.map(|key| text(locale, key))).unwrap_or_default();
    [hit.owner_name.as_str(), place.as_str(), hit.heading.as_str()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" › ")
}

/// Lo elegido tras pulsar una fila: la que ya estaba se quita, la otra se añade.
pub fn toggle_link(chosen: &mut Vec<LinkChoice>, link: LinkChoice) {
    match chosen.iter().position(|c| c.kind == link.kind && c.id == link.id) {
        Some(at) => {
            chosen.remove(at);
        }
        None => chosen.push(link),
    }
}

impl DecisionDraft {
    /// Si ya se puede registrar: un título, y nada más.
    pub fn is_ready(&self) -> bool {
        !self.title.trim().is_empty()
    }

    /// Lo que viaja, recortado. 
    pub fn payload(&self) -> Result<Value, ApiError> {
        if !self.is_ready() {
            return Err(ApiError::Server { status: 0, code: "empty-title".into(), message: "A decision needs a title".into() });
        }
        let mut payload = json!({ "title": self.title.trim(), "body": self.body.trim(), "tag": self.tag.trim() });
        if !self.links.is_empty() {
            let links = link_payload(&self.links);
            payload["taskIds"] = links["taskIds"].clone();
            payload["sectionIds"] = links["sectionIds"].clone();
        }
        Ok(payload)
    }

    /// Con su procedencia: `doc`, o `message` con el mensaje y el canal.
    pub fn payload_from(&self, origin: &str, message: Option<(&str, &str)>) -> Result<Value, ApiError> {
        let mut payload = self.payload()?;
        payload["origin"] = json!(origin);
        if let Some((message_id, channel_id)) = message {
            payload["originMessageId"] = json!(message_id);
            payload["originChannelId"] = json!(channel_id);
        }
        Ok(payload)
    }
}

impl Docs {
    /// La decisión, escrita en el documento abierto («se decidió aquí»).
    pub async fn record_decision(&self, draft: &DecisionDraft) -> Result<(), ApiError> {
        let target = self.state().target.ok_or_else(|| ApiError::Server { status: 0, code: "no-doc".into(), message: "No document is open".into() })?;
        let payload = draft.payload_from("doc", None)?;
        let path = format!("/api/v1/docs/{}/{}/decisions", kind_segment(target.kind), target.id);
        self.core.call_ok("POST", &path, Some(payload)).await?;
        self.refresh().await;
        Ok(())
    }
}

/// Lo que viaja a `POST /docs/decisions/{id}/links`: lo elegido, partido por tipo.
pub fn link_payload(links: &[LinkChoice]) -> Value {
    let ids = |kind| links.iter().filter(|link| link.kind == kind).map(|link| link.id.clone()).collect::<Vec<_>>();
    json!({ "taskIds": ids(LinkKind::Task), "sectionIds": ids(LinkKind::Section) })
}

pub fn links_path(decision_id: &str) -> String {
    format!("/api/v1/docs/decisions/{}/links", query_escaped(decision_id))
}

pub fn unlink_path(decision_id: &str, link_id: &str) -> String {
    format!("{}/{}", links_path(decision_id), query_escaped(link_id))
}

impl Docs {
    /// Enlaza tareas y secciones a una decisión ya registrada.
    pub async fn link_decision(&self, decision_id: &str, links: &[LinkChoice]) -> Result<(), ApiError> {
        if links.is_empty() {
            return Ok(());
        }
        self.core.call_ok("POST", &links_path(decision_id), Some(link_payload(links))).await?;
        self.refresh().await;
        Ok(())
    }

    /// Quita un enlace de una decisión ya registrada.
    pub async fn unlink_decision(&self, decision_id: &str, link_id: &str) -> Result<(), ApiError> {
        self.core.call_ok("DELETE", &unlink_path(decision_id, link_id), None).await?;
        self.refresh().await;
        Ok(())
    }
}

impl Core {
    /// Lo que se puede enlazar a una decisión buscando `query`: secciones de
    /// documentos de la org y, desde dos letras, tareas (como el selector de web).
    pub async fn decision_link_candidates(&self, query: &str, locale: Locale) -> Result<Vec<LinkChoice>, ApiError> {
        let Some(org_id) = self.orgs().state().current_org_id else { return Ok(Vec::new()) };
        let query = query.trim();
        let sections_path = format!("/api/v1/docs/sections?orgId={}&q={}", query_escaped(&org_id), query_escaped(query));
        let sections: Vec<DocSectionHit> = self.call("GET", &sections_path, None).await?;
        let found: SearchResults = if search_ready(query) { self.search(query).await? } else { SearchResults::default() };
        let tasks = found.tasks.into_iter().map(|hit| LinkChoice { kind: LinkKind::Task, id: hit.id, label: hit.title });
        let sections = sections.iter().map(|hit| LinkChoice { kind: LinkKind::Section, id: hit.id.clone(), label: section_label(hit, locale) });
        Ok(tasks.chain(sections).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(title: &str, body: &str, tag: &str) -> DecisionDraft {
        DecisionDraft { title: title.into(), body: body.into(), tag: tag.into(), links: Vec::new() }
    }

    fn link(kind: LinkKind, id: &str) -> LinkChoice {
        LinkChoice { kind, id: id.into(), label: id.into() }
    }

    #[test]
    fn links_travel_split_by_kind_and_only_when_there_are_some() {
        assert!(draft("a", "", "").payload().unwrap().get("taskIds").is_none());
        let mut with = draft("a", "", "");
        with.links = vec![link(LinkKind::Task, "t1"), link(LinkKind::Section, "s1"), link(LinkKind::Task, "t2")];
        let payload = with.payload().unwrap();
        assert_eq!(payload["taskIds"], json!(["t1", "t2"]));
        assert_eq!(payload["sectionIds"], json!(["s1"]));
    }

    #[test]
    fn linking_an_existing_decision_posts_both_lists_to_its_links_route() {
        let payload = link_payload(&[link(LinkKind::Section, "s1"), link(LinkKind::Task, "t1")]);
        assert_eq!(payload, json!({ "taskIds": ["t1"], "sectionIds": ["s1"] }));
        assert_eq!(links_path("d 1"), "/api/v1/docs/decisions/d%201/links");
        assert_eq!(unlink_path("d1", "l1"), "/api/v1/docs/decisions/d1/links/l1");
    }

    #[test]
    fn choosing_a_row_twice_unchooses_it_and_a_task_and_a_section_may_share_an_id() {
        let mut chosen = Vec::new();
        toggle_link(&mut chosen, link(LinkKind::Task, "x"));
        toggle_link(&mut chosen, link(LinkKind::Section, "x"));
        assert_eq!(chosen.len(), 2);
        toggle_link(&mut chosen, link(LinkKind::Task, "x"));
        assert_eq!(chosen, vec![link(LinkKind::Section, "x")]);
    }

    #[test]
    fn a_section_reads_as_where_it_lives() {
        let hit = DocSectionHit { id: "s".into(), heading: "Desplegar".into(), tab: Some("runbook".into()), page_title: None, owner_name: "Proyecto".into() };
        assert_eq!(section_label(&hit, Locale::Es), "Proyecto › Runbook › Desplegar");
        let paged = DocSectionHit { page_title: Some("Guía".into()), ..hit.clone() };
        assert_eq!(section_label(&paged, Locale::Es), "Proyecto › Guía › Desplegar");
        assert_eq!(section_label(&DocSectionHit { heading: "Solo".into(), ..DocSectionHit::default() }, Locale::Es), "Solo");
    }

    #[test]
    fn a_decision_needs_a_title_and_nothing_else() {
        assert!(!draft("  ", "porque sí", "x").is_ready());
        assert!(draft("Sin colas", "", "").is_ready());
        assert!(draft("  ", "", "").payload().is_err());
    }

    #[test]
    fn the_payload_is_trimmed() {
        let payload = draft("  Sin colas ", " por simple\n", " arquitectura ").payload().unwrap();
        assert_eq!(payload["title"], "Sin colas");
        assert_eq!(payload["body"], "por simple");
        assert_eq!(payload["tag"], "arquitectura");
    }

    #[test]
    fn the_origin_is_set_by_the_caller_and_a_message_carries_where_from() {
        let from_doc = draft("a", "", "").payload_from("doc", None).unwrap();
        assert_eq!(from_doc["origin"], "doc");
        assert!(from_doc.get("originMessageId").is_none());
        let from_message = draft("a", "", "").payload_from("message", Some(("m1", "s1"))).unwrap();
        assert_eq!(from_message["origin"], "message");
        assert_eq!(from_message["originMessageId"], "m1");
        assert_eq!(from_message["originChannelId"], "s1");
        // Lo escrito no puede pisar la procedencia.
        assert!(draft("", "", "").payload_from("doc", None).is_err());
    }
}
