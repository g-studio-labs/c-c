//! Lo hablado, a trabajo: una tarea o una nota en la documentación de la
//! lista, desde un mensaje (`MessageToTask` en `ChannelView.tsx` y
//! `MessageToDoc.tsx`).
//!
//! Sólo caben listas **del espacio del canal**: una tarjeta hecha desde el
//! canal de un cliente en el tablero de otro es un error con radio de
//! explosión, así que se rechaza aquí y no se deja a quien pinta.

use crate::chat::Chat;
use crate::comms::Conversation;
use crate::error::ApiError;
use crate::mywork::filter::fold;
use crate::mywork::{ScopeKind, WorkScope};
use crate::task::{destinations, Destination, NewTask};
use crate::texts::{text, text_with, Locale};

/// Las pestañas de la documentación que admiten un párrafo: la de decisiones
/// es un registro con su formulario, no markdown.
pub const DOC_TABS_FOR_MESSAGES: [&str; 3] = ["overview", "runbook", "links"];

/// Pasado de 120 letras se corta a 117 y un «…» (`firstLine` en `ChannelView.tsx`).
const TITLE_LIMIT: usize = 120;
const TITLE_KEPT: usize = 117;

fn refused(code: &str, message: &str) -> ApiError {
    ApiError::Server { status: 0, code: code.to_string(), message: message.to_string() }
}

/// El título de la tarea: la primera línea con letra, recortada. Sin ninguna
/// (un mensaje de sólo una imagen) dice «Mensaje».
pub fn task_title(body: &str, locale: Locale) -> String {
    let line = body.lines().map(str::trim).find(|line| !line.is_empty());
    let Some(line) = line else { return text(locale, "common:misc.message") };
    if line.chars().count() <= TITLE_LIMIT {
        return line.to_string();
    }
    let cut: String = line.chars().take(TITLE_KEPT).collect();
    format!("{cut}…")
}

/// El mensaje entero va de cuerpo, no sólo el título: el detalle suele estar
/// en las líneas de después, y una tarjeta que lo perdiera mandaría a releer
/// el canal.
pub fn task_description(body: &str, space_name: &str, locale: Locale) -> String {
    format!("{body}\n\n— {}", text_with(locale, "chat:taskFromChannel", &[("where", space_name)]))
}

/// El párrafo que entra en la documentación: citado y con de dónde salió,
/// porque uno suelto en un runbook no se distingue de uno escrito a propósito.
pub fn doc_paragraph(body: &str, space_name: &str, locale: Locale) -> String {
    let quoted = body.lines().map(|line| format!("> {line}")).collect::<Vec<_>>().join("\n");
    format!("{quoted}\n\n— {}", text_with(locale, "work:docs.fromChannel", &[("where", space_name)]))
}

/// Las listas que enseña el selector: las que casan con lo escrito (sin
/// mirar mayúsculas ni acentos, en cualquier parte del camino) y, entre ellas, primero
/// las últimas usadas, la más reciente arriba; el resto, en su orden.
pub fn pick_targets(targets: &[Destination], recent: &[String], query: &str) -> Vec<Destination> {
    let query = fold(query.trim());
    let mut shown: Vec<Destination> = targets.iter().filter(|target| fold(&target.label).contains(&query)).cloned().collect();
    shown.sort_by_key(|target| recent.iter().position(|id| *id == target.list_id).unwrap_or(usize::MAX));
    shown
}

impl Chat {
    /// Las listas donde puede nacer algo de esta conversación: las de su
    /// espacio. Un directo y la sala general no tienen.
    pub fn work_targets(&self, conversation: &Conversation) -> Vec<Destination> {
        let Conversation::Channel { space_id } = conversation else { return Vec::new() };
        let tree = self.core.tree().state();
        let org_id = self.core.orgs().state().current_org_id;
        let scope = WorkScope { kind: ScopeKind::Space, id: space_id.clone(), name: String::new(), org_id: None };
        destinations(&tree.spaces, org_id.as_deref(), Some(&scope)).options
    }

    fn space_name(&self, conversation: &Conversation) -> String {
        let Conversation::Channel { space_id } = conversation else { return String::new() };
        self.core.tree().state().spaces.iter().find(|space| &space.id == space_id).map(|space| space.name.clone()).unwrap_or_default()
    }

    fn target(&self, conversation: &Conversation, list_id: &str) -> Result<Destination, ApiError> {
        self.work_targets(conversation)
            .into_iter()
            .find(|target| target.list_id == list_id)
            .ok_or_else(|| refused("list-not-in-channel", "That list does not belong to this channel's space"))
    }

    /// Crea una tarea con el mensaje. `internal` sólo cuenta en la lista de
    /// un cliente, y ahí se manda siempre dicho (`public` o `internal`): el
    /// que lo pide ya fue preguntado.
    pub async fn task_from_message(&self, conversation: Conversation, message_id: String, list_id: String, internal: bool, locale: Locale) -> Result<(), ApiError> {
        let target = self.target(&conversation, &list_id)?;
        let body = self.message_text(&conversation, &message_id).ok_or_else(|| refused("message-gone", "That message is not on screen any more"))?;
        let new = NewTask {
            title: task_title(&body, locale),
            description: Some(task_description(&body, &self.space_name(&conversation), locale)),
            visibility: target.client.then(|| if internal { "internal" } else { "public" }.to_string()),
            ..NewTask::default()
        };
        self.core.tasks().create(&list_id, new).await?;
        if let Some(org_id) = self.core.orgs().state().current_org_id {
            self.core.tree().load(&org_id).await;
        }
        Ok(())
    }

    /// Añade el mensaje, citado, a esa pestaña de la documentación de la lista.
    pub async fn save_message_to_docs(&self, conversation: Conversation, message_id: String, list_id: String, tab: String, locale: Locale) -> Result<(), ApiError> {
        if !DOC_TABS_FOR_MESSAGES.contains(&tab.as_str()) {
            return Err(refused("bad-doc-tab", "Only the overview, runbook and links take a paragraph"));
        }
        self.target(&conversation, &list_id)?;
        let body = self.message_text(&conversation, &message_id).ok_or_else(|| refused("message-gone", "That message is not on screen any more"))?;
        let paragraph = doc_paragraph(&body, &self.space_name(&conversation), locale);
        let path = format!("/api/v1/docs/list/{list_id}/tabs/{tab}/append");
        self.core.call_ok("POST", &path, Some(serde_json::json!({ "body": paragraph }))).await
    }

    /// Registra una decisión en la lista, con el mensaje como procedencia.
    pub async fn save_message_as_decision(&self, conversation: Conversation, message_id: String, list_id: String, draft: &crate::decisions::DecisionDraft) -> Result<(), ApiError> {
        self.target(&conversation, &list_id)?;
        let Conversation::Channel { space_id } = &conversation else { return Err(refused("not-a-channel", "Only a channel message can be recorded")) };
        let payload = draft.payload_from("message", Some((&message_id, space_id)))?;
        let path = format!("/api/v1/docs/list/{list_id}/decisions");
        self.core.call_ok("POST", &path, Some(payload)).await
    }

    /// La pregunta de visibilidad, la misma que hace el tablero.
    pub fn client_sees_question(&self, locale: Locale) -> crate::task::Question {
        crate::task::Question {
            title: text(locale, "chat:clientSeesTitle"),
            body: text(locale, "chat:clientSeesBody"),
            warning: None,
            confirm: text(locale, "chat:visibleToThem"),
            cancel: text(locale, "chat:internal"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_is_the_first_line_with_letters_cut_to_the_limit() {
        assert_eq!(task_title("\n  \nrevisar el contrato\ncon Luis", Locale::Es), "revisar el contrato");
        let long = "x".repeat(130);
        let title = task_title(&long, Locale::Es);
        assert_eq!(title.chars().count(), TITLE_KEPT + 1);
        assert!(title.ends_with('…'));
        assert_eq!(task_title("   \n", Locale::Es), "Mensaje");
    }

    fn destination(id: &str, label: &str) -> Destination {
        Destination { list_id: id.into(), label: label.into(), client: false }
    }

    fn six() -> Vec<Destination> {
        ["Alfa / Uno", "Alfa / Dos", "Beta / Tres", "Beta / Cuatro", "Gamma / Cinco", "Gamma / Seis"]
            .iter()
            .enumerate()
            .map(|(index, label)| destination(&format!("l{index}"), label))
            .collect()
    }

    fn ids(shown: &[Destination]) -> Vec<&str> {
        shown.iter().map(|target| target.list_id.as_str()).collect()
    }

    #[test]
    fn the_picker_puts_the_latest_used_lists_first_and_keeps_the_rest_in_order() {
        let recent = vec!["l4".to_string(), "l1".to_string()];
        assert_eq!(ids(&pick_targets(&six(), &recent, "")), ["l4", "l1", "l0", "l2", "l3", "l5"]);
        assert_eq!(ids(&pick_targets(&six(), &[], "")), ["l0", "l1", "l2", "l3", "l4", "l5"]);
        // Una usada que ya no está en el espacio no mete nada.
        assert_eq!(ids(&pick_targets(&six(), &["gone".to_string()], "")), ["l0", "l1", "l2", "l3", "l4", "l5"]);
    }

    #[test]
    fn the_picker_search_filters_by_any_part_of_the_path_ignoring_case_and_accents() {
        assert_eq!(ids(&pick_targets(&six(), &[], "  beta ")), ["l2", "l3"]);
        assert_eq!(ids(&pick_targets(&six(), &[], "SEIS")), ["l5"]);
        assert_eq!(ids(&pick_targets(&six(), &["l5".to_string()], "gamma")), ["l5", "l4"]);
        assert!(pick_targets(&six(), &[], "zzz").is_empty());
        let accented = vec![destination("p", "Espacio / Producción"), destination("d", "Espacio / Diseño")];
        assert_eq!(ids(&pick_targets(&accented, &[], "produccion")), ["p"]);
        assert_eq!(ids(&pick_targets(&accented, &[], "DISEÑO")), ["d"]);
        assert_eq!(ids(&pick_targets(&accented, &[], "diseno")), ["d"]);
    }

    #[test]
    fn the_description_keeps_every_line_and_says_where_it_came_from() {
        let said = task_description("uno\ndos", "Producto", Locale::Es);
        assert!(said.starts_with("uno\ndos\n\n— "), "{said}");
        assert!(said.contains("Producto"), "{said}");
    }

    #[test]
    fn the_doc_paragraph_quotes_every_line() {
        let said = doc_paragraph("uno\n\ndos", "Producto", Locale::Es);
        assert!(said.starts_with("> uno\n> \n> dos\n\n— "), "{said}");
        assert!(said.contains("Producto"), "{said}");
    }
}
