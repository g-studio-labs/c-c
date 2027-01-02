//! Lo que ya mordió en un nodo (`IncidentList.tsx`): los incidentes bajo el
//! resumen de su documento, y uno abierto entero con sus commits y la
//! prueba que lo guarda.
//!
//! Es un extra del documento: un fallo al pedirlos deja la sección sin
//! pintar, no tumba nada.

use serde::{Deserialize, Serialize};

use crate::chat::query_escaped;
use crate::docs::Docs;
use crate::texts::{text_with, Locale};
use crate::{ApiError, Core};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct IncidentServerRef {
    pub id: String,
    pub name: String,
}

/// Lo que ya mordió en un servidor, sin cuerpo.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct IncidentSummary {
    pub id: String,
    pub title: String,
    /// `open` o `fixed`.
    pub status: String,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub servers: Vec<IncidentServerRef>,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub areas: Vec<String>,
    pub recorded_at: String,
    #[serde(default)]
    pub fixed_at: Option<String>,
}

impl IncidentSummary {
    pub fn is_open(&self) -> bool {
        self.status == "open"
    }

    /// El día que cuenta: el del arreglo si lo hay.
    pub fn when(&self) -> &str {
        self.fixed_at.as_deref().unwrap_or(&self.recorded_at)
    }
}

/// Un commit que arregla (o causó) un incidente.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct IncidentCommit {
    pub sha: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

impl IncidentCommit {
    /// Los siete primeros de su sha, que bastan para `git show`.
    pub fn short(&self) -> &str {
        self.sha.get(..7).unwrap_or(&self.sha)
    }
}

/// Un incidente entero, tal como lo manda `GET /api/v1/incidents/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct IncidentDetail {
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub commits: Vec<IncidentCommit>,
    /// La prueba que lo guarda, como se busca en el repo.
    #[serde(default)]
    pub guards: Vec<String>,
    #[serde(default)]
    pub via: Option<String>,
    #[serde(default)]
    pub author_name: Option<String>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub origin_ref: Option<String>,
}

impl IncidentDetail {
    /// «Lo apuntó X el día · en <ref>», con «?» si no se sabe quién.
    pub fn recorded_line(&self, locale: Locale) -> String {
        let who = self.author_name.as_deref().filter(|name| !name.is_empty()).unwrap_or("?");
        let day = self.created_at.get(..10).unwrap_or_default();
        let line = text_with(locale, "work:incidents.recordedBy", &[("who", who), ("when", day)]);
        match self.origin_ref.as_deref().filter(|origin| !origin.is_empty()) {
            Some(origin) => format!("{line} · {}", text_with(locale, "work:incidents.fromTask", &[("ref", origin)])),
            None => line,
        }
    }

    pub fn by_agent(&self) -> bool {
        self.via.as_deref() == Some("mcp")
    }
}

/// Lo abierto va primero —es lo que todavía puede morder—, y dentro de cada
/// grupo se respeta el orden del servidor.
pub fn open_first(mut incidents: Vec<IncidentSummary>) -> Vec<IncidentSummary> {
    incidents.sort_by_key(|incident| !incident.is_open());
    incidents
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct Page {
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    incidents: Vec<IncidentSummary>,
}

impl Core {
    async fn incidents_at(&self, path: &str) -> Result<Vec<IncidentSummary>, ApiError> {
        Ok(open_first(self.get::<Page>(path).await?.incidents))
    }

    pub async fn node_incidents(&self, node: &str) -> Result<Vec<IncidentSummary>, ApiError> {
        self.incidents_at(&format!("/api/v1/incidents/?node={}", query_escaped(node))).await
    }

    pub async fn server_incidents(&self, server_id: &str) -> Result<Vec<IncidentSummary>, ApiError> {
        self.incidents_at(&format!("/api/v1/servers/{}/incidents", query_escaped(server_id))).await
    }

    pub async fn incident(&self, id: &str) -> Result<IncidentDetail, ApiError> {
        self.get(&format!("/api/v1/incidents/{}", query_escaped(id))).await
    }
}

impl Docs {
    /// Trae los incidentes del nodo abierto. Un fallo los deja vacíos.
    pub(crate) async fn load_incidents(&self) {
        let Some(target) = self.state().target else { return };
        let found = self.core.node_incidents(&target.id).await.unwrap_or_default();
        if self.state().target.as_ref().map(|now| now.id.as_str()) != Some(target.id.as_str()) {
            return;
        }
        self.update(|state| state.incidents = found);
    }

    /// Abre o cierra un incidente; al abrirlo por primera vez trae su cuerpo.
    pub async fn toggle_incident(&self, id: &str) {
        let open = !self.state().incident_open.get(id).copied().unwrap_or(false);
        self.update(|state| {
            state.incident_open.insert(id.to_string(), open);
        });
        if !open || self.state().incident_details.contains_key(id) {
            return;
        }
        if let Ok(detail) = self.core.incident(id).await {
            self.update(|state| {
                state.incident_details.insert(id.to_string(), detail);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn incident(id: &str, status: &str) -> IncidentSummary {
        IncidentSummary { id: id.into(), status: status.into(), ..IncidentSummary::default() }
    }

    /// Lo abierto va primero y lo demás no se reordena.
    ///
    /// Roturas que atrapa: dejar el orden del servidor (lo arreglado tapa lo
    /// que todavía puede morder); ordenar de forma inestable los del mismo grupo.
    #[test]
    fn what_is_open_goes_first_and_the_rest_keeps_its_order() {
        let sorted = open_first(vec![incident("a", "fixed"), incident("b", "open"), incident("c", "fixed"), incident("d", "open")]);
        assert_eq!(sorted.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["b", "d", "a", "c"]);
    }

    /// La línea de quién lo apuntó, con la tarea si la hay.
    ///
    /// Roturas que atrapa: perder la tarea de origen; un autor vacío que deja
    /// «Lo apuntó  el …»; una fecha con la hora pegada.
    #[test]
    fn the_recorded_line_says_who_when_and_from_which_task() {
        let detail = IncidentDetail { author_name: Some("Ana".into()), created_at: "2026-11-28T10:00:00Z".into(), origin_ref: Some("cac-1".into()), ..IncidentDetail::default() };
        assert_eq!(detail.recorded_line(Locale::Es), "Lo apuntó Ana el 2026-11-28 · en cac-1");
        let bare = IncidentDetail { created_at: "2026-11-28T10:00:00Z".into(), ..IncidentDetail::default() };
        assert_eq!(bare.recorded_line(Locale::En), "Recorded by ? on 2026-11-28");
    }

    /// El servidor manda el detalle tal cual y el sha se acorta a siete.
    #[test]
    fn a_detail_reads_what_the_server_sends() {
        let detail: IncidentDetail = serde_json::from_str(r#"{"body":"x","commits":[{"sha":"0123456789abcdef","url":"https://g/c/1","title":"fix"},{"sha":"abc"}],"guards":["t::a"],"via":"mcp"}"#).unwrap();
        assert_eq!(detail.commits[0].short(), "0123456");
        assert_eq!(detail.commits[1].short(), "abc");
        assert!(detail.by_agent());
        assert_eq!(detail.guards, ["t::a"]);
    }
}
