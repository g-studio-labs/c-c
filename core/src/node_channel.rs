//! El canal de un espacio o una lista, desde el árbol (`ChannelDialog.tsx`).
//!
//! Son dos cosas y no una: **de quién es** el nodo (atarlo a un cliente) y
//! **cómo se porta** el canal de ese cliente (su llave, su webhook, sus
//! límites). Y una tercera que es la que confunde: en qué lista **caen**
//! sus reportes, que vive en el canal y no en el nodo.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::ApiError;
use crate::org_admin::ReportProject;
use crate::nav::NodeKind;
use crate::tree::{find_list, node_path, SpaceTree, Tree, TreeEditError};

/// Lo que se edita de las reglas del canal, tal como está en las cajas.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct ChannelRules {
    pub name: String,
    pub per_hour: String,
    pub per_reporter: String,
    pub webhook_url: String,
    pub webhook_secret: String,
}

impl ChannelRules {
    /// Las cajas con lo que tiene el canal. El secreto no: el servidor no lo
    /// devuelve, y un marcador haría que «déjalo» pareciera «aquí está».
    pub fn of(channel: &ReportProject) -> Self {
        ChannelRules {
            name: channel.name.clone(),
            per_hour: channel.rate_limit_per_hour.to_string(),
            per_reporter: channel.rate_limit_per_reporter_per_hour.to_string(),
            webhook_url: channel.webhook_url.clone(),
            webhook_secret: String::new(),
        }
    }

    /// El cuerpo del PATCH. **Un secreto vacío no se manda**: el servidor
    /// lo reemplaza con lo que llegue, y un "" borraría el que hay; desde
    /// entonces cada webhook del cliente falla la firma sin nada que apunte
    /// a quien guardó sin tocar ese campo. Un límite que no es número no se
    /// manda (se queda el que hay).
    pub fn patch(&self) -> Value {
        let mut body = json!({ "name": self.name.trim(), "webhookUrl": self.webhook_url.trim() });
        if let Ok(per_hour) = self.per_hour.trim().parse::<i64>() {
            if per_hour > 0 {
                body["rateLimitPerHour"] = json!(per_hour);
            }
        }
        if let Ok(per_reporter) = self.per_reporter.trim().parse::<i64>() {
            body["rateLimitPerReporterPerHour"] = json!(per_reporter);
        }
        let secret = self.webhook_secret.trim();
        if !secret.is_empty() {
            body["webhookSecret"] = json!(secret);
        }
        body
    }
}

/// Las integraciones que entregan en esta lista.
pub fn delivering_into<'a>(projects: &'a [ReportProject], list_id: &str) -> Vec<&'a ReportProject> {
    projects.iter().filter(|project| project.list_id.as_deref() == Some(list_id)).collect()
}

/// Las que no entregan en ningún sitio: lo que le pasa a una recién creada.
/// «Libre» es eso, sin bandeja; no «sin usar».
pub fn free_projects(projects: &[ReportProject]) -> Vec<&ReportProject> {
    projects.iter().filter(|project| project.list_id.as_deref().is_none_or(str::is_empty)).collect()
}

/// El espacio del que hereda su canal una lista que no tiene uno propio,
/// para decir «heredado de Boaty». `None` si la lista tiene el suyo o si
/// su espacio no tiene ninguno: entonces «heredado» sería decorativo.
pub fn channel_inherited_from(spaces: &[SpaceTree], list_id: &str) -> Option<String> {
    let space = spaces.iter().find(|space| find_list(std::slice::from_ref(*space), list_id).is_some())?;
    let list = find_list(std::slice::from_ref(space), list_id)?;
    let own = list.project_id.as_deref().is_some_and(|id| !id.is_empty());
    let inherited = space.project_id.as_deref().is_some_and(|id| !id.is_empty());
    (!own && inherited).then(|| space.name.clone())
}

/// Un canal recién abierto y su llave, que el servidor da sólo esta vez.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct OpenedChannel {
    pub project: ReportProject,
    pub ingest_key: String,
}

impl Tree {
    /// El canal del nodo: el suyo o, en una lista, el que hereda del
    /// espacio. `None` si no hay.
    pub async fn channel(&self, kind: NodeKind, id: &str) -> Result<Option<ReportProject>, ApiError> {
        self.core.get_optional::<ReportProject>(&format!("{}/channel", node_path(kind, id))).await
    }

    /// Ata el nodo a un cliente (`project_id`) o lo deja interno (vacío).
    /// Lleva el nombre porque es el mismo PATCH que renombra: sin él lo
    /// dejaría en blanco.
    pub async fn bind_channel(&self, kind: NodeKind, id: &str, name: &str, project_id: &str) -> Result<(), TreeEditError> {
        let org_id = self.editable_org()?;
        self.core.call_ok("PATCH", &node_path(kind, id), Some(json!({ "name": name, "projectId": project_id }))).await?;
        self.reload_after_edit(&org_id).await;
        Ok(())
    }

    /// Abre el canal de un espacio, que queda atado a él.
    pub async fn open_channel(&self, space_id: &str) -> Result<OpenedChannel, TreeEditError> {
        let org_id = self.editable_org()?;
        let opened: OpenedChannel = self.core.call("POST", &format!("/api/v1/task-spaces/{space_id}/channel"), Some(json!({}))).await?;
        self.reload_after_edit(&org_id).await;
        Ok(opened)
    }

    pub async fn update_channel(&self, kind: NodeKind, id: &str, rules: &ChannelRules) -> Result<(), ApiError> {
        self.core.call_ok("PATCH", &format!("{}/channel", node_path(kind, id)), Some(rules.patch())).await
    }

    /// Una llave nueva: la anterior deja de valer en ese momento.
    pub async fn rotate_channel_key(&self, kind: NodeKind, id: &str) -> Result<String, ApiError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Rotated {
            ingest_key: String,
        }
        let rotated: Rotated = self.core.call("POST", &format!("{}/channel/rotate-key", node_path(kind, id)), Some(json!({}))).await?;
        Ok(rotated.ingest_key)
    }

    /// Que los reportes de esa integración caigan en esta lista. Los que ya
    /// están no se mueven.
    pub async fn deliver_into(&self, project_id: &str, list_id: &str) -> Result<(), ApiError> {
        self.core.call_ok("PATCH", &format!("/api/v1/report-projects/{project_id}"), Some(json!({ "listId": list_id }))).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(id: &str, list: Option<&str>) -> ReportProject {
        ReportProject { id: id.into(), name: id.into(), list_id: list.map(Into::into), ..Default::default() }
    }

    /// Rotura que atrapa: mandar el secreto vacío, que borra el que hay y
    /// rompe la firma de cada webhook del cliente desde ese momento.
    #[test]
    fn a_secret_nobody_typed_is_never_sent() {
        let rules = ChannelRules { name: " Boaty ".into(), per_hour: "500".into(), per_reporter: "7".into(), webhook_url: "https://b.app/h".into(), webhook_secret: "  ".into() };
        let body = rules.patch();
        assert_eq!(body, json!({ "name": "Boaty", "webhookUrl": "https://b.app/h", "rateLimitPerHour": 500, "rateLimitPerReporterPerHour": 7 }));
        let typed = ChannelRules { webhook_secret: " s3 ".into(), ..rules };
        assert_eq!(typed.patch()["webhookSecret"], json!("s3"));
    }

    #[test]
    fn a_limit_that_is_not_a_number_keeps_the_one_there_is() {
        let body = ChannelRules { per_hour: "".into(), per_reporter: "x".into(), ..Default::default() }.patch();
        assert!(body.get("rateLimitPerHour").is_none());
        assert!(body.get("rateLimitPerReporterPerHour").is_none());
        let zero = ChannelRules { per_hour: "0".into(), per_reporter: "0".into(), ..Default::default() }.patch();
        assert!(zero.get("rateLimitPerHour").is_none(), "cero por hora no es un límite, es el de siempre");
        assert_eq!(zero["rateLimitPerReporterPerHour"], json!(0), "cero por persona sí: sin tope por persona");
    }

    #[test]
    fn the_boxes_start_with_the_channel_but_never_its_secret() {
        let channel = ReportProject { name: "Boaty".into(), rate_limit_per_hour: 500, webhook_configured: true, ..Default::default() };
        let rules = ChannelRules::of(&channel);
        assert_eq!(rules.per_hour, "500");
        assert!(rules.webhook_secret.is_empty());
    }

    /// Rotura que atrapa: decir «heredado» de una lista con canal propio, o
    /// de un espacio que no tiene canal.
    #[test]
    fn a_list_inherits_only_what_its_space_has_and_it_lacks() {
        let spaces: Vec<SpaceTree> = serde_json::from_value(json!([
            { "id": "s1", "orgId": "o", "name": "Boaty", "projectId": "p1",
              "lists": [{ "id": "l-plain", "name": "Inbox" }, { "id": "l-own", "name": "Own", "projectId": "p2" }],
              "folders": [{ "id": "f", "name": "web", "lists": [{ "id": "l-deep", "name": "Tasks" }], "folders": [] }] },
            { "id": "s2", "orgId": "o", "name": "Internal", "lists": [{ "id": "l-int", "name": "Todo" }], "folders": [] },
        ]))
        .unwrap();
        assert_eq!(channel_inherited_from(&spaces, "l-plain").as_deref(), Some("Boaty"));
        assert_eq!(channel_inherited_from(&spaces, "l-deep").as_deref(), Some("Boaty"));
        assert_eq!(channel_inherited_from(&spaces, "l-own"), None);
        assert_eq!(channel_inherited_from(&spaces, "l-int"), None);
        assert_eq!(channel_inherited_from(&spaces, "gone"), None);
    }

    /// Rotura que atrapa: tomar por libre una que entrega en otra lista, o
    /// decir que entrega aquí la de otra.
    #[test]
    fn who_delivers_here_and_who_nowhere() {
        let projects = [project("a", Some("li-1")), project("b", Some("li-2")), project("c", None), project("d", Some(""))];
        assert_eq!(delivering_into(&projects, "li-1").iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["a"]);
        assert_eq!(free_projects(&projects).iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["c", "d"]);
    }
}
