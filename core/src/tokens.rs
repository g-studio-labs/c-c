//! Los tokens personales: qué permisos puede llevar uno y crearlo.
//!
//! La lista de permisos es la de `app/src/components/mcp-scopes.tsx`, en el
//! mismo orden, y cada `id` tiene que ser una constante de
//! `backend/internal/core/domain/token.go`: `ValidScope` tira en silencio lo
//! que no reconoce, y un permiso con una errata daría un token que no puede
//! lo que dice. Lo guarda `tokens::every_scope_is_one_the_server_knows`.
//!
//! El valor del token sólo existe en la respuesta de crearlo: el servidor no
//! lo guarda. Aquí va envuelto en [`TokenValue`], que no se deja imprimir.

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::Core;

/// Un permiso que se le puede dar a un token, con sus claves del catálogo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenScope {
    pub id: &'static str,
    pub label_key: &'static str,
    pub detail_key: &'static str,
}

const fn scope(id: &'static str, label_key: &'static str, detail_key: &'static str) -> TokenScope {
    TokenScope { id, label_key, detail_key }
}

pub const TOKEN_SCOPES: &[TokenScope] = &[
    scope("tasks:write", "common:scopes.tasksWrite", "common:scopes.tasksWriteDetail"),
    scope("tasks:manage", "common:scopes.tasksManage", "common:scopes.tasksManageDetail"),
    scope("notes:write", "common:scopes.notesWrite", "common:scopes.notesWriteDetail"),
    scope("notes:manage", "common:scopes.notesManage", "common:scopes.notesManageDetail"),
    scope("reports:write", "common:scopes.reportsWrite", "common:scopes.reportsWriteDetail"),
    scope("reports:manage", "common:scopes.reportsManage", "common:scopes.reportsManageDetail"),
    scope("docs:write", "common:scopes.docsWrite", "common:scopes.docsWriteDetail"),
    scope("docs:manage", "common:scopes.docsManage", "common:scopes.docsManageDetail"),
    scope("docs:share", "common:scopes.docsShare", "common:scopes.docsShareDetail"),
    scope("collections:write", "common:scopes.collectionsWrite", "common:scopes.collectionsWriteDetail"),
    scope("deploys:manage", "common:scopes.deploysManage", "common:scopes.deploysManageDetail"),
    scope("servers:manage", "common:scopes.serversManage", "common:scopes.serversManageDetail"),
    scope("notify:me", "common:scopes.notifyMe", "common:scopes.notifyMeDetail"),
    scope("posts:write", "common:scopes.postsWrite", "common:scopes.postsWriteDetail"),
    scope("chat:write", "common:scopes.chatWrite", "common:scopes.chatWriteDetail"),
    scope("chat:manage", "common:scopes.chatManage", "common:scopes.chatManageDetail"),
    scope("events:read", "common:scopes.eventsRead", "common:scopes.eventsReadDetail"),
];

/// Si están marcados todos los permisos que se pueden dar.
pub fn all_scopes_selected(selected: &[String]) -> bool {
    TOKEN_SCOPES.iter().all(|scope| selected.iter().any(|id| id == scope.id))
}

/// «Seleccionar todos»: con todos marcados, los desmarca; si falta alguno,
/// los marca todos, en el orden de la lista.
pub fn toggle_all_scopes(selected: &[String]) -> Vec<String> {
    if all_scopes_selected(selected) {
        Vec::new()
    } else {
        TOKEN_SCOPES.iter().map(|scope| scope.id.to_string()).collect()
    }
}

/// Marca o desmarca uno, sin repetirlo.
pub fn toggle_scope(selected: &[String], id: &str, on: bool) -> Vec<String> {
    let mut next: Vec<String> = selected.iter().filter(|known| *known != id).cloned().collect();
    if on {
        next.push(id.to_string());
    }
    next
}

/// El valor de un token. No se imprime con `{:?}`: un `log` o un mensaje de
/// error que lo arrastre dice `TokenValue(…)` y no la credencial.
#[derive(Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(transparent)]
pub struct TokenValue(String);

impl TokenValue {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// El valor, para quien tiene que usarlo (el comando que registra, el
    /// «Copiar» que pulsa la persona). Con nombre largo a propósito.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for TokenValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TokenValue(…)")
    }
}

/// Un token recién creado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedToken {
    pub id: String,
    pub name: String,
    pub scopes: Vec<String>,
    pub value: TokenValue,
}

#[derive(Deserialize, Default)]
struct CreatedWire {
    #[serde(default)]
    token: TokenWire,
    #[serde(default)]
    value: TokenValue,
}

#[derive(Deserialize, Default)]
struct TokenWire {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    scopes: Option<Vec<String>>,
}

/// La identidad con que habla un token (`domain.TokenAgent`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(default)]
pub struct TokenAgent {
    pub name: String,
}

/// Por qué un nombre de agente no vale (la misma regla que
/// `domain.NormalizeAgentName`; el servidor decide, esto sólo avisa antes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentNameProblem {
    Invalid,
    Reserved,
}

const RESERVED_AGENT_NAMES: [&str; 3] = ["cac", "system", "admin"];

/// El nombre tal como el servidor lo guardará: sin espacios alrededor y en
/// minúsculas. Vacío es «sin identidad».
pub fn normalize_agent_name(raw: &str) -> Result<String, AgentNameProblem> {
    let name = raw.trim().to_lowercase();
    if name.is_empty() {
        return Ok(name);
    }
    let mut chars = name.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let rest_ok = chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'));
    if !first_ok || !rest_ok || name.len() > 60 {
        return Err(AgentNameProblem::Invalid);
    }
    if RESERVED_AGENT_NAMES.contains(&name.as_str()) {
        return Err(AgentNameProblem::Reserved);
    }
    Ok(name)
}

/// Un token personal ya creado, como lo lista el servidor: sin su valor, que
/// el servidor no guarda. `preview` es el comienzo que enseña para reconocerlo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase", default)]
pub struct PersonalToken {
    pub id: String,
    pub name: String,
    pub preview: String,
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub scopes: Vec<String>,
    pub created_at: String,
    pub last_used_at: Option<String>,
    pub expires_at: Option<String>,
    pub agent: Option<TokenAgent>,
}

impl PersonalToken {
    /// El nombre de agente, o vacío si el token firma como su dueño.
    pub fn agent_name(&self) -> &str {
        self.agent.as_ref().map(|agent| agent.name.as_str()).unwrap_or("")
    }
}

/// Los permisos que la app conoce, en el orden de la lista y sin repetir:
/// lo único que se manda al crear o cambiar un token.
fn known_scopes(picked: &[String]) -> Vec<&'static str> {
    TOKEN_SCOPES.iter().map(|scope| scope.id).filter(|id| picked.iter().any(|picked| picked == id)).collect()
}

/// El nombre que lleva un token si no se escribe otro, como en la otra app.
pub const DEFAULT_TOKEN_NAME: &str = "Claude Code";

impl Core {
    /// Crea un token personal de quien está dentro, con esos permisos.
    ///
    /// Un permiso que la app no conoce no se manda: el servidor lo tiraría
    /// en silencio y el token diría menos de lo que se marcó.
    ///
    /// `agent_name` vacío deja el token sin identidad: firma como su dueño.
    pub async fn create_personal_token(&self, name: &str, scopes: &[String], agent_name: &str) -> Result<CreatedToken, ApiError> {
        let name = match name.trim() {
            "" => DEFAULT_TOKEN_NAME,
            name => name,
        };
        let mut body = serde_json::json!({ "name": name, "scopes": known_scopes(scopes) });
        if !agent_name.trim().is_empty() {
            body["agent"] = serde_json::json!({ "name": agent_name.trim() });
        }
        let reply = self.request("POST", "/api/v1/auth/tokens", Some(body.to_string()), true).await?;
        if reply.status >= 400 {
            return Err(crate::session::server_error(&reply));
        }
        let created: CreatedWire = crate::session::data_or_default(&reply);
        // Sin valor no hay nada que registrar ni que enseñar: se dice que
        // falló en vez de dar un token vacío por bueno.
        if created.value.expose().is_empty() {
            return Err(ApiError::Server { status: reply.status, code: "token-missing".into(), message: "the server did not return the token".into() });
        }
        Ok(CreatedToken { id: created.token.id, name: created.token.name, scopes: created.token.scopes.unwrap_or_default(), value: created.value })
    }

    /// Los tokens personales de quien está dentro, sin sus valores.
    pub async fn list_personal_tokens(&self) -> Result<Vec<PersonalToken>, ApiError> {
        self.get_list("/api/v1/auth/tokens").await
    }

    /// Cambia los permisos de un token que ya existe, sin tocar su valor: lo
    /// que lo tiene registrado sigue valiendo. El servidor reemplaza el
    /// conjunto entero, y una lista vacía lo deja de sólo lectura. Devuelve lo
    /// que quedó guardado, que puede ser menos de lo que se mandó.
    pub async fn update_personal_token_scopes(&self, id: &str, scopes: &[String]) -> Result<PersonalToken, ApiError> {
        self.update_personal_token(id, Some(scopes), None).await
    }

    /// Cambia lo que se manda y deja el resto: sin `agent_name` no se toca la
    /// identidad (guardar permisos no la borra); con él vacío, se quita.
    pub async fn update_personal_token(&self, id: &str, scopes: Option<&[String]>, agent_name: Option<&str>) -> Result<PersonalToken, ApiError> {
        let mut body = serde_json::json!({});
        if let Some(scopes) = scopes {
            body["scopes"] = serde_json::json!(known_scopes(scopes));
        }
        if let Some(name) = agent_name {
            body["agent"] = serde_json::json!({ "name": name.trim() });
        }
        self.call("PATCH", &format!("/api/v1/auth/tokens/{id}"), Some(body)).await
    }

    /// Revoca un token personal de quien está dentro (deja de valer ya).
    pub async fn revoke_personal_token(&self, id: &str) -> Result<(), ApiError> {
        self.call_ok("DELETE", &format!("/api/v1/auth/tokens/{id}"), None).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|id| id.to_string()).collect()
    }

    /// «Seleccionar todos» marca todos los permisos, y pulsado otra vez los
    /// desmarca; con alguno ya marcado, completa.
    ///
    /// Roturas que atrapa: marcar sólo los que faltaban dejándose alguno;
    /// no desmarcar al volver a pulsar; tomar «uno marcado» por «todos».
    #[test]
    fn select_all_marks_every_scope_and_then_clears_them() {
        let all = toggle_all_scopes(&[]);
        assert_eq!(all.len(), TOKEN_SCOPES.len());
        assert!(all_scopes_selected(&all));
        assert!(TOKEN_SCOPES.iter().all(|scope| all.iter().any(|id| id == scope.id)));
        assert!(toggle_all_scopes(&all).is_empty(), "pulsado con todos marcados, no los desmarca");
        let some = ids(&["tasks:write"]);
        assert!(!all_scopes_selected(&some));
        assert_eq!(toggle_all_scopes(&some).len(), TOKEN_SCOPES.len());
    }

    /// «Seleccionar todos» incluye los permisos que se pidieron aparte
    /// (compartir páginas y escuchar a cac): lo que jose no podía dar a su
    /// token ya creado.
    ///
    /// Rotura que atrapa: quitar `docs:share` o `events:read` de la lista.
    #[test]
    fn select_all_includes_sharing_and_listening() {
        let all = toggle_all_scopes(&[]);
        for id in ["docs:share", "events:read"] {
            assert!(all.iter().any(|picked| picked == id), "falta {id}");
        }
    }

    /// Marcar uno ya marcado no lo repite, y desmarcarlo lo quita.
    #[test]
    fn toggling_one_scope_never_repeats_it() {
        let once = toggle_scope(&[], "docs:write", true);
        assert_eq!(toggle_scope(&once, "docs:write", true), ids(&["docs:write"]));
        assert!(toggle_scope(&once, "docs:write", false).is_empty());
    }

    /// Cada permiso de la lista es uno que el servidor reconoce, y el
    /// servidor no tiene ninguno que la lista no ofrezca.
    ///
    /// Roturas que atrapa: una errata en un `id` (el servidor lo tira en
    /// silencio); un permiso nuevo en el backend que la nativa no deja dar
    /// («Seleccionar todos» no sería todos).
    #[test]
    fn every_scope_is_one_the_server_knows() {
        let go = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../backend/internal/core/domain/token.go")).unwrap();
        let mut server: Vec<String> = go
            .lines()
            .filter_map(|line| {
                let line = line.trim();
                let rest = line.strip_prefix("Scope")?;
                let (_, value) = rest.split_once("= \"")?;
                Some(value.trim_end_matches('"').to_string())
            })
            .collect();
        server.sort();
        let mut ours: Vec<String> = TOKEN_SCOPES.iter().map(|scope| scope.id.to_string()).collect();
        ours.sort();
        assert!(!server.is_empty(), "no se encontraron las constantes Scope… en token.go");
        assert_eq!(ours, server);
    }

    /// El nombre de agente se normaliza como el servidor: la vista previa de
    /// la persona es lo que quedará guardado.
    ///
    /// Roturas que atrapa: no pasar a minúsculas; aceptar un espacio dentro;
    /// dejar pasar un nombre reservado (`cac` hablaría como cac); rechazar el
    /// vacío (que es «sin identidad»).
    #[test]
    fn an_agent_name_is_normalized_like_the_server_does() {
        assert_eq!(normalize_agent_name("  Foundry-Jose "), Ok("foundry-jose".into()));
        assert_eq!(normalize_agent_name("   "), Ok(String::new()));
        assert_eq!(normalize_agent_name("foundry jose"), Err(AgentNameProblem::Invalid));
        assert_eq!(normalize_agent_name("-foundry"), Err(AgentNameProblem::Invalid));
        assert_eq!(normalize_agent_name(&"a".repeat(61)), Err(AgentNameProblem::Invalid));
        assert_eq!(normalize_agent_name(&"a".repeat(60)).map(|n| n.len()), Ok(60));
        assert_eq!(normalize_agent_name("CAC"), Err(AgentNameProblem::Reserved));
    }

    /// La lista lee la identidad del token como la manda el servidor.
    ///
    /// Roturas que atrapa: leer `agentName` (que el servidor no manda en
    /// la lista); perder el nombre; tomar un token sin `agent` por uno con él.
    #[test]
    fn a_listed_token_reads_its_agent_name() {
        let named: PersonalToken = serde_json::from_str(r#"{"id":"t1","name":"sf","agent":{"name":"foundry-jose","host":"x"}}"#).unwrap();
        assert_eq!(named.agent_name(), "foundry-jose");
        let plain: PersonalToken = serde_json::from_str(r#"{"id":"t2","name":"Claude Code"}"#).unwrap();
        assert_eq!(plain.agent_name(), "");
    }

    /// Un 409 por nombre de agente se dice en claro, no con el texto de
    /// reserva de «No se pudo guardar».
    ///
    /// Roturas que atrapa: quitar las frases de `agent-name-taken` o
    /// `agent-name-invalid` del catálogo (caería a la frase genérica).
    #[test]
    fn an_agent_name_refusal_is_said_in_plain_words() {
        for code in ["agent-name-taken", "agent-name-invalid"] {
            let error = ApiError::Server { status: 409, code: code.into(), message: "x".into() };
            let said = crate::error_phrase(crate::Locale::Es, &error, Some("nav:mcp.tokenSaveFailed"));
            assert_ne!(said, crate::text(crate::Locale::Es, "nav:mcp.tokenSaveFailed"), "{code} cayó a la frase genérica");
        }
    }

    /// Ningún `{:?}` enseña el valor de un token.
    ///
    /// Rotura que atrapa: un `#[derive(Debug)]` en `TokenValue`, que haría
    /// que un `log::warn!("{created:?}")` escribiera la credencial.
    #[test]
    fn a_token_value_never_prints() {
        let created = CreatedToken { id: "t1".into(), name: "Claude Code".into(), scopes: vec![], value: TokenValue::new("cac_pat_SECRET") };
        assert!(!format!("{created:?}").contains("SECRET"));
        assert!(!format!("{:#?}", created.value).contains("SECRET"));
    }
}
