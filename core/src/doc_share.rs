//! Compartir una página de un documento —con todo lo que cuelga de ella—
//! por un enlace firmado que caduca y se puede revocar.
//!
//! El enlace abre la página **en la web** (`/app/shared`), sin cuenta. El
//! token va detrás del `#`, como en `guest_link`: lo que va en la ruta o en
//! la consulta acaba en los logs de cualquier proxy. La caducidad y la
//! revocación viven en el servidor, no en el token: por eso un enlace vivo se
//! puede volver a copiar cuando haga falta.

use serde::{Deserialize, Serialize};

use crate::doc_responses::{validate_member_reply, validate_roster, MemberPoint, MemberPointMessage, MemberPoints, PointWait, SetPoint, ShareMode, ShareOptions, ShareSees, GENERAL_POINT};
use crate::docs::kind_segment;
use crate::error::ApiError;
use crate::nav::NodeKind;
use crate::Core;

/// Cuánto puede valer un enlace, con la clave de cómo se dice. Lo decidió
/// jose: un día, una semana o un mes, y nada más.
pub const DOC_SHARE_TTLS: [(u32, &str); 3] = [(24, "work:docShare.ttl24"), (168, "work:docShare.ttl168"), (720, "work:docShare.ttl720")];

/// Un enlace vivo a una página. Espejo de `domain.DocShareResponse`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct DocShare {
    pub id: String,
    #[serde(default)]
    pub page_id: String,
    #[serde(default)]
    pub expires_at: String,
    #[serde(default)]
    pub created_by: String,
    #[serde(default)]
    pub created_by_name: String,
    /// El token del enlace. Sólo lo ve un miembro.
    #[serde(default)]
    pub link: String,
    /// `read` o `respond`. Un enlace de antes no lo trae: es de leer.
    #[serde(default)]
    pub mode: String,
    /// Los nombres que se le ofrecen a quien responde.
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub roster: Vec<String>,
    /// A quién va el enlace.
    #[serde(default)]
    pub audience: String,
    /// `link` (sus respuestas) o `page` (las de todos los enlaces).
    #[serde(default)]
    pub sees: String,
    /// La tarea cuyos seguidores se enteran de cada respuesta.
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub response_count: u32,
    #[serde(default)]
    pub responder_count: u32,
    #[serde(default)]
    pub last_response_at: Option<String>,
}

impl DocShare {
    pub fn share_mode(&self) -> ShareMode {
        ShareMode::parse(&self.mode)
    }

    pub fn share_sees(&self) -> ShareSees {
        ShareSees::parse(&self.sees)
    }

    /// Si quien abre este enlace puede contestar a los puntos.
    pub fn accepts_answers(&self) -> bool {
        self.share_mode() == ShareMode::Respond
    }
}

/// Un enlace vivo de la organización, con la página y el espacio ya
/// resueltos por el servidor. Espejo de `domain.OrgDocShareResponse`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct OrgDocShare {
    pub id: String,
    #[serde(default)]
    pub page_id: String,
    #[serde(default)]
    pub page_title: String,
    /// `space`, `folder` o `list`: la clase del nodo del que cuelga el doc.
    #[serde(default)]
    pub doc_kind: String,
    #[serde(default)]
    pub owner_id: String,
    #[serde(default)]
    pub owner_name: String,
    /// Vacío si el nodo del doc ya no existe: el enlace sigue abriendo.
    #[serde(default)]
    pub space_id: String,
    #[serde(default)]
    pub space_name: String,
    #[serde(default)]
    pub expires_at: String,
    #[serde(default)]
    pub created_by: String,
    #[serde(default)]
    pub created_by_name: String,
    /// `read` o `respond`.
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub audience: String,
    #[serde(default)]
    pub sees: String,
    #[serde(default)]
    pub response_count: u32,
    #[serde(default)]
    pub responder_count: u32,
    #[serde(default)]
    pub last_response_at: Option<String>,
    /// El token del enlace. Sólo lo ve un miembro.
    #[serde(default)]
    pub link: String,
    /// Los nombres que se le ofrecen a quien responde, para editarlos.
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub roster: Vec<String>,
}

impl OrgDocShare {
    /// El enlace de cac que abre esta página en la app, por el nodo del que
    /// cuelga su documento.
    pub fn page_route(&self) -> String {
        format!("cac://tasks?doc={}:{}&page={}", self.doc_kind, self.owner_id, self.page_id)
    }

    pub fn share_mode(&self) -> ShareMode {
        ShareMode::parse(&self.mode)
    }

    pub fn can_edit_roster(&self, user_id: &str, role: &str, superadmin: bool) -> bool {
        can_edit_roster(&self.created_by, user_id, role, superadmin)
    }
}

impl DocShare {
    pub fn can_edit_roster(&self, user_id: &str, role: &str, superadmin: bool) -> bool {
        can_edit_roster(&self.created_by, user_id, role, superadmin)
    }
}

/// Si esta persona puede cambiar los nombres de un enlace. Espejo de
/// `domain.CanEditDocShareRoster`: un admin o superadmin, o quien lo creó
/// mientras siga pudiendo escribir (un `viewer` ya no). El servidor lo vuelve
/// a decir (403 `share-not-yours`); esto es para no ofrecer lo que va a
/// rechazar.
pub fn can_edit_roster(created_by: &str, user_id: &str, role: &str, superadmin: bool) -> bool {
    if superadmin || role == "admin" {
        return true;
    }
    role == "member" && !user_id.is_empty() && user_id == created_by
}

/// Los espacios que salen en una lista de enlaces, sin repetir y con el
/// primero en aparecer primero. Un enlace sin espacio no cuenta.
pub fn share_spaces(shares: &[OrgDocShare]) -> Vec<(String, String)> {
    let mut spaces: Vec<(String, String)> = Vec::new();
    for share in shares.iter().filter(|share| !share.space_id.is_empty()) {
        if !spaces.iter().any(|(id, _)| *id == share.space_id) {
            spaces.push((share.space_id.clone(), share.space_name.clone()));
        }
    }
    spaces
}

/// Los enlaces de ese espacio; sin espacio, todos.
pub fn shares_in_space<'a>(shares: &'a [OrgDocShare], space: Option<&str>) -> Vec<&'a OrgDocShare> {
    shares.iter().filter(|share| space.is_none_or(|space| share.space_id == space)).collect()
}

fn org_shares_path(org_id: &str, space: Option<&str>) -> String {
    let base = format!("/api/v1/organizations/{org_id}/doc-shares");
    match space.filter(|space| !space.is_empty()) {
        Some(space) => format!("{base}?space={}", encoded(space)),
        None => base,
    }
}

fn encoded(value: &str) -> String {
    value.bytes().map(|byte| if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') { (byte as char).to_string() } else { format!("%{byte:02X}") }).collect()
}

fn points_path(kind: NodeKind, owner_id: &str, page_id: &str) -> String {
    format!("/api/v1/docs/{}/{owner_id}/pages/{page_id}/points", kind_segment(kind))
}

/// Lo más que espera el servidor en una petición de esperar respuestas (12 s):
/// el core pide menos para que la respuesta llegue antes del plazo de la red.
pub const WAIT_CHUNK_SECONDS: u32 = 10;

/// El enlace web de una página compartida, en este servidor.
pub fn shared_doc_link(base_url: &str, token: &str) -> String {
    format!("{}/app/shared#{token}", base_url.trim_end_matches('/'))
}

fn share_path(id: &str) -> String {
    format!("/api/v1/doc-shares/{}", encoded(id))
}

/// Lo que se manda al cambiar los nombres: recortados, como al crear.
fn roster_body(roster: &[String]) -> serde_json::Value {
    serde_json::json!({ "roster": roster.iter().map(|name| name.trim()).collect::<Vec<_>>() })
}

fn shares_path(kind: NodeKind, owner_id: &str, page_id: &str) -> String {
    format!("/api/v1/docs/{}/{owner_id}/pages/{page_id}/shares", kind_segment(kind))
}

/// Los enlaces públicos de las páginas, con la sesión de este core.
pub struct DocShares {
    core: Core,
}

impl Core {
    pub fn doc_shares(&self) -> DocShares {
        DocShares { core: self.seated() }
    }
}

impl DocShares {
    /// Crea un enlace a esa página que vale `ttl_hours` horas. La página se
    /// nombra como en el resto de rutas de páginas: por el nodo del que
    /// cuelga el documento.
    pub async fn create_share(&self, kind: NodeKind, owner_id: &str, page_id: &str, ttl_hours: u32) -> Result<DocShare, ApiError> {
        self.create_share_with(kind, owner_id, page_id, ttl_hours, &ShareOptions::default()).await
    }

    /// Lo mismo con su modo, su audiencia, sus nombres, qué respuestas ve y la
    /// tarea que se entera. Los topes se miran antes del viaje.
    pub async fn create_share_with(&self, kind: NodeKind, owner_id: &str, page_id: &str, ttl_hours: u32, options: &ShareOptions) -> Result<DocShare, ApiError> {
        options.validate()?;
        self.core.call("POST", &shares_path(kind, owner_id, page_id), Some(options.to_json(ttl_hours))).await
    }

    /// Los puntos de la página con sus hilos. `since` es el `cursor` de la
    /// lectura anterior (0 para todo); `pending` deja sólo los que esperan una
    /// decisión; `share` mira sólo lo de un enlace.
    pub async fn list_points(&self, kind: NodeKind, owner_id: &str, page_id: &str, since: i64, pending: bool, share: Option<&str>) -> Result<MemberPoints, ApiError> {
        let mut query = vec![format!("since={}", since.max(0))];
        if pending {
            query.push("pending=1".into());
        }
        if let Some(share) = share.filter(|share| !share.is_empty()) {
            query.push(format!("share={}", encoded(share)));
        }
        self.core.get(&format!("{}?{}", points_path(kind, owner_id, page_id), query.join("&"))).await
    }

    /// Una espera de hasta `seconds` segundos (el servidor la topa a 12): vuelve
    /// en cuanto hay algo nuevo desde `since`.
    async fn wait_points_once(&self, kind: NodeKind, owner_id: &str, page_id: &str, since: i64, seconds: u32) -> Result<PointWait, ApiError> {
        self.core.get(&format!("{}/wait?since={}&timeout={}", points_path(kind, owner_id, page_id), since.max(0), seconds.clamp(1, WAIT_CHUNK_SECONDS))).await
    }

    /// Espera respuestas hasta `timeout_seconds`, repitiendo esperas cortas
    /// (la red no aguanta una larga). Vuelve en cuanto algo llega, o con lo
    /// último que se supo cuando se acaba el tiempo. Se cuenta el tiempo
    /// pedido, no el del reloj: cada espera descuenta lo que pidió.
    pub async fn wait_points(&self, kind: NodeKind, owner_id: &str, page_id: &str, since: i64, timeout_seconds: u32) -> Result<PointWait, ApiError> {
        let mut left = timeout_seconds.max(1);
        loop {
            let chunk = left.min(WAIT_CHUNK_SECONDS);
            let wait = self.wait_points_once(kind, owner_id, page_id, since, chunk).await?;
            left -= chunk;
            if wait.new || left == 0 {
                return Ok(wait);
            }
        }
    }

    /// Contesta en un punto (o en la página entera, con `point_id` vacío). El
    /// equipo propone, no vota: sólo texto y, si acaso, un fichero.
    pub async fn reply_point(&self, kind: NodeKind, owner_id: &str, page_id: &str, point_id: &str, body: &str, file: Option<(&str, Vec<u8>)>) -> Result<MemberPointMessage, ApiError> {
        validate_member_reply(body, file.is_some())?;
        let point = if point_id.is_empty() { GENERAL_POINT } else { point_id };
        let path = format!("{}/{}/messages", points_path(kind, owner_id, page_id), encoded(point));
        match file {
            None => self.core.call("POST", &path, Some(serde_json::json!({ "body": body }))).await,
            Some((name, bytes)) => {
                crate::task::attachment_fits(bytes.len() as u64)?;
                let (content_type, form) = crate::task::multipart_with_fields(&[("body", body)], name, &bytes);
                self.core.upload(&path, &content_type, form).await
            }
        }
    }

    /// Marca un punto (aplicado, descartado, de nuevo abierto) o le pone su
    /// destino. El sha sólo va con `applied`.
    pub async fn set_point(&self, kind: NodeKind, owner_id: &str, page_id: &str, point_id: &str, change: &SetPoint) -> Result<MemberPoint, ApiError> {
        change.validate()?;
        self.core.call("PATCH", &format!("{}/{}", points_path(kind, owner_id, page_id), encoded(point_id)), Some(change.to_json())).await
    }

    /// Los bytes del fichero `n` de un mensaje (el primero es el 0). Lo pudo
    /// subir alguien sin cuenta: quien lo abre lo trata como descarga, nunca
    /// lo ejecuta.
    pub async fn point_message_attachment(&self, message_id: &str, n: usize) -> Result<Vec<u8>, ApiError> {
        self.core.download(&format!("/api/v1/doc-point-messages/{}/attachments/{n}", encoded(message_id))).await
    }

    /// Los enlaces vivos de esa página.
    pub async fn list_shares(&self, kind: NodeKind, owner_id: &str, page_id: &str) -> Result<Vec<DocShare>, ApiError> {
        self.core.get_list(&shares_path(kind, owner_id, page_id)).await
    }

    /// Todos los enlaces vivos de la organización (los que caducan antes,
    /// primero), o sólo los de un espacio.
    pub async fn list_org_shares(&self, org_id: &str, space: Option<&str>) -> Result<Vec<OrgDocShare>, ApiError> {
        self.core.get_list(&org_shares_path(org_id, space)).await
    }

    /// Revoca un enlace: deja de abrir la página al momento.
    pub async fn revoke_share(&self, id: &str) -> Result<(), ApiError> {
        self.core.call_ok("DELETE", &share_path(id), None).await
    }

    /// Cambia los nombres de un enlace de responder sin tocar el enlace: el
    /// token y la dirección siguen siendo los mismos, y quien lo abra después
    /// ve la lista nueva (command-and-control-619). Reemplaza la lista
    /// entera; quitar un nombre no borra lo que contestó.
    pub async fn update_roster(&self, id: &str, roster: &[String]) -> Result<DocShare, ApiError> {
        validate_roster(roster)?;
        self.core.call("PATCH", &share_path(id), Some(roster_body(roster))).await
    }

    /// El enlace web de ese enlace vivo, a este servidor.
    pub fn link(&self, share: &DocShare) -> String {
        shared_doc_link(self.core.base_url(), &share.link)
    }

    /// Lo mismo para un enlace de la lista de la organización.
    pub fn org_link(&self, share: &OrgDocShare) -> String {
        shared_doc_link(self.core.base_url(), &share.link)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// El enlace va a la página pública de la web, con el token detrás del
    /// `#`.
    ///
    /// Roturas que atrapa: el token en la ruta o en la consulta, donde acaba
    /// en los logs; una barra doble con una base que termina en `/`; el
    /// enlace de las llamadas (`/app/join`) en vez del de los documentos.
    #[test]
    fn the_shared_link_goes_to_the_web_with_the_token_after_the_hash() {
        assert_eq!(shared_doc_link("https://cac.guz-studio.dev/", "s1.firma"), "https://cac.guz-studio.dev/app/shared#s1.firma");
    }

    /// Cambia los nombres un admin o superadmin y quien creó el enlace si aún
    /// puede escribir; otro miembro, un lector (aunque lo creara) y quien no
    /// se conoce, no.
    ///
    /// Roturas que atrapa: ofrecerlo a cualquier miembro; negárselo a su
    /// creador o a un admin; dejarlo a un lector que fue quien lo creó; que
    /// un id vacío iguale a un `created_by` vacío.
    #[test]
    fn only_the_creator_who_can_still_write_or_an_admin_edits_the_names() {
        let link = OrgDocShare { created_by: "u1".into(), ..Default::default() };
        assert!(link.can_edit_roster("u1", "member", false));
        assert!(link.can_edit_roster("u9", "admin", false));
        assert!(link.can_edit_roster("u9", "viewer", true));
        assert!(!link.can_edit_roster("u2", "member", false));
        assert!(!link.can_edit_roster("u1", "viewer", false));
        assert!(!OrgDocShare::default().can_edit_roster("", "member", false));
    }

    fn share(id: &str, space: &str, name: &str) -> OrgDocShare {
        OrgDocShare { id: id.into(), space_id: space.into(), space_name: name.into(), ..Default::default() }
    }

    /// La página se abre en la app por el nodo de su documento, no por el
    /// espacio.
    ///
    /// Roturas que atrapa: abrir por el espacio en vez del dueño; perder la
    /// página (se abriría la portada del doc); la clase del nodo cambiada.
    #[test]
    fn a_shared_page_opens_in_the_app_by_its_owner() {
        let share = OrgDocShare { doc_kind: "folder".into(), owner_id: "f1".into(), page_id: "p9".into(), space_id: "s1".into(), ..Default::default() };
        assert_eq!(share.page_route(), "cac://tasks?doc=folder:f1&page=p9");
    }

    /// Los chips de espacio salen una vez cada uno, en orden de aparición, y
    /// un enlace sin espacio no inventa uno; filtrar deja sólo ese espacio.
    ///
    /// Roturas que atrapa: un espacio repetido por cada enlace; un chip
    /// vacío para el nodo borrado; el filtro que deja pasar otros espacios o
    /// que, sin espacio elegido, quita los enlaces sin espacio.
    #[test]
    fn the_space_chips_are_each_space_once_and_the_filter_keeps_only_that_space() {
        let shares = [share("a", "s1", "Producto"), share("b", "s2", "Demo"), share("c", "s1", "Producto"), share("d", "", "")];
        assert_eq!(share_spaces(&shares), [("s1".to_string(), "Producto".to_string()), ("s2".to_string(), "Demo".to_string())]);
        let ids = |space| shares_in_space(&shares, space).iter().map(|share| share.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(Some("s1")), ["a", "c"]);
        assert_eq!(ids(None), ["a", "b", "c", "d"]);
    }

    /// Cambiar los nombres va al mismo enlace (su id, codificado) y manda
    /// sólo la lista, recortada; los topes se dicen antes del viaje.
    ///
    /// Roturas que atrapa: la ruta de otra cosa (crear un enlace nuevo en
    /// vez de cambiar el que hay); mandar los nombres sin recortar o con
    /// otra clave; no mirar los topes de crear.
    #[test]
    fn changing_the_names_goes_to_the_same_link_with_only_the_list() {
        assert_eq!(share_path("s1/x"), "/api/v1/doc-shares/s1%2Fx");
        assert_eq!(roster_body(&[" Ana ".into(), "Emmanuel".into()]), serde_json::json!({ "roster": ["Ana", "Emmanuel"] }));
        assert_eq!(roster_body(&[]), serde_json::json!({ "roster": [] }));
        assert!(validate_roster(&(0..30).map(|n| format!("n{n}")).collect::<Vec<_>>()).is_ok());
        assert!(validate_roster(&(0..31).map(|n| format!("n{n}")).collect::<Vec<_>>()).is_err());
        assert!(validate_roster(&["x".repeat(61)]).is_err());
        assert!(validate_roster(&["  ".into()]).is_err());
    }

    /// El espacio va en la consulta, codificado; sin espacio no hay consulta.
    ///
    /// Roturas que atrapa: la ruta de `/orgs/`, que no existe; el espacio sin
    /// codificar; una consulta vacía (`?space=`) cuando no se filtra.
    #[test]
    fn the_org_list_asks_the_organizations_route_with_the_space_encoded() {
        assert_eq!(org_shares_path("o1", None), "/api/v1/organizations/o1/doc-shares");
        assert_eq!(org_shares_path("o1", Some("")), "/api/v1/organizations/o1/doc-shares");
        assert_eq!(org_shares_path("o1", Some("a b&c")), "/api/v1/organizations/o1/doc-shares?space=a%20b%26c");
    }
}
