//! Lo que se está escribiendo en cada conversación, y mandarlo sin perderlo
//! ni publicarlo dos veces.
//!
//! El servidor no reconoce un envío repetido: si la respuesta se pierde, el
//! mensaje ya está publicado y volver a pulsar «Enviar» lo duplica. Por eso
//! un envío que queda en duda (sin red, un 5xx, la sesión caducada a mitad) se
//! apunta, y antes de repetirlo se mira si ya está en la conversación.
//!
//! Los borradores son de la persona: se apartan si su sesión termina, sólo
//! vuelven con ella (`kept_writing`) y sobreviven a que se cierre la app
//! (`saved_drafts`).

use serde::{Deserialize, Serialize};

use crate::asked::Asked;
use crate::chat::{compare_at, file_token, message_to_send, Chat};
use crate::comms::Conversation;
use crate::dm_group::not_in_group;
use crate::error::ApiError;

/// Lo que hay en la caja de una conversación.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct ChatDraft {
    /// En markdown, tal como se manda.
    pub text: String,
    /// El mensaje al que se contesta.
    pub reply_to: Option<String>,
    /// El mensaje que se está corrigiendo: entonces `text` es la corrección.
    pub editing: Option<String>,
    /// El último envío de este texto quedó en duda.
    pub unsent: bool,
    /// Los ficheros que están subiendo: mientras, no se manda.
    pub uploading: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct DraftData {
    text: String,
    reply_to: Option<String>,
    edit: Option<Editing>,
    attempt: Option<Attempt>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Editing {
    message_id: String,
    /// Lo que se estaba escribiendo antes de ponerse a corregir.
    aside_text: String,
    aside_reply: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Attempt {
    body: String,
    /// El `createdAt` del mensaje más nuevo que había al mandarlo: sólo uno
    /// posterior puede ser éste.
    since: Option<String>,
}

impl DraftData {
    /// Lo que ocupa su texto, contando lo apartado mientras se corrige.
    pub(crate) fn bytes(&self) -> usize {
        self.text.len() + self.edit.as_ref().map_or(0, |edit| edit.aside_text.len()) + self.attempt.as_ref().map_or(0, |attempt| attempt.body.len())
    }

    fn back_from_edit(&mut self) {
        let Some(edit) = self.edit.take() else { return };
        self.text = edit.aside_text;
        self.reply_to = edit.aside_reply;
    }

    fn is_empty(&self) -> bool {
        self.text.is_empty() && self.reply_to.is_none() && self.edit.is_none()
    }
}

impl Chat {
    pub fn draft(&self, conversation: &Conversation) -> ChatDraft {
        let data = self.data();
        let sending = data.sending.contains(conversation);
        let uploading = data.uploading.iter().filter(|(to, _)| to == conversation).map(|(_, name)| name.clone()).collect();
        let draft = data.drafts.get(conversation).cloned().unwrap_or_default();
        ChatDraft {
            uploading,
            text: draft.text.clone(),
            reply_to: draft.reply_to.clone(),
            editing: draft.edit.as_ref().map(|edit| edit.message_id.clone()),
            unsent: !sending && draft.attempt.as_ref().is_some_and(|attempt| attempt.body == draft.text.trim()),
        }
    }

    /// Las conversaciones con un envío que no llegó, para decirlo estando en
    /// otra pantalla.
    pub fn unsent(&self) -> Vec<Conversation> {
        let data = self.data();
        data.drafts
            .iter()
            .filter(|(conversation, draft)| !data.sending.contains(conversation) && draft.attempt.as_ref().is_some_and(|attempt| attempt.body == draft.text.trim()))
            .map(|(conversation, _)| conversation.clone())
            .collect()
    }

    /// Every conversation with something written.
    pub(crate) fn drafted(&self) -> Vec<Conversation> {
        self.data().drafts.keys().cloned().collect()
    }

    /// A group one is no longer in: nothing is written there.
    fn is_closed(&self, conversation: &Conversation) -> bool {
        matches!(conversation, Conversation::Direct { conversation_id } if self.core.counters().is_out(conversation_id))
    }

    fn change_draft(&self, conversation: Conversation, change: impl FnOnce(&mut DraftData)) {
        let mut data = self.data();
        // With the lock held: letting go of a group comes either before, and is
        // seen here, or after, and takes this with it.
        if self.is_closed(&conversation) {
            return;
        }
        let draft = data.drafts.entry(conversation.clone()).or_default();
        change(draft);
        if draft.is_empty() {
            data.drafts.remove(&conversation);
        }
        drop(data);
        self.core.drafts_changed();
    }

    /// [`Self::change_draft`] with an answer: one from an earlier stay says
    /// nothing of what is being written in this one.
    fn answer_draft(&self, conversation: Conversation, asked: Asked, change: impl FnOnce(&mut DraftData)) {
        if self.core.counters().vouch(&conversation, asked).is_ok() {
            self.change_draft(conversation, change);
        }
    }

    pub fn write_draft(&self, conversation: Conversation, text: String) {
        self.change_draft(conversation, |draft| draft.text = text);
    }

    pub fn draft_reply(&self, conversation: Conversation, message_id: Option<String>) {
        self.change_draft(conversation, |draft| draft.reply_to = message_id);
    }

    /// Pone en la caja el texto de ese mensaje para corregirlo, y aparta lo
    /// que hubiera. Un mensaje que no está cargado no hace nada.
    pub fn start_edit(&self, conversation: Conversation, message_id: String) {
        let Some(body) = self.message_text(&conversation, &message_id) else { return };
        self.change_draft(conversation, |draft| {
            // Pasar de corregir uno a corregir otro conserva lo apartado.
            let (aside_text, aside_reply) = match draft.edit.take() {
                Some(edit) => (edit.aside_text, edit.aside_reply),
                None => (std::mem::take(&mut draft.text), draft.reply_to.take()),
            };
            draft.text = body;
            draft.attempt = None;
            draft.edit = Some(Editing { message_id, aside_text, aside_reply });
        });
    }

    pub fn cancel_edit(&self, conversation: Conversation) {
        self.change_draft(conversation, DraftData::back_from_edit);
    }

    /// Manda lo que hay en la caja, o guarda la corrección. Si falla, lo
    /// escrito se queda.
    pub async fn send_draft(&self, conversation: Conversation) -> Result<(), ApiError> {
        if self.is_closed(&conversation) {
            return Err(not_in_group());
        }
        let asked = self.core.asked();
        let (draft, sending) = {
            let data = self.data();
            (data.drafts.get(&conversation).cloned().unwrap_or_default(), data.sending.contains(&conversation))
        };
        if !self.draft(&conversation).uploading.is_empty() {
            return Err(ApiError::Server { status: 0, code: "still-uploading".into(), message: "A file is still uploading".into() });
        }
        if let Some(edit) = draft.edit {
            self.edit(conversation.clone(), edit.message_id, draft.text).await?;
            self.answer_draft(conversation, asked, DraftData::back_from_edit);
            return Ok(());
        }
        let body = message_to_send(&draft.text)?;
        // Con el otro envío en camino no se toca lo que se apuntó de él.
        if sending {
            return Err(ApiError::Server { status: 0, code: "already-sending".into(), message: "A message is already on its way here".into() });
        }
        if let Some(attempt) = draft.attempt.filter(|attempt| attempt.body == body) {
            let published = self.was_published(&conversation, &attempt).await?;
            self.core.counters().vouch(&conversation, asked)?;
            if published {
                self.draft_sent(&conversation, &body);
                self.refresh().await;
                return Ok(());
            }
        }
        let since = self.newest_of(&conversation);
        if let Some(since) = since {
            self.change_draft(conversation.clone(), |draft| draft.attempt = Some(Attempt { body, since }));
            // Antes de mandar: si la app muere a mitad, al volver se mira si
            // llegó en vez de publicarlo otra vez.
            self.core.flush_drafts();
        }
        let result = self.send(conversation.clone(), draft.text, draft.reply_to).await;
        if result.as_ref().is_err_and(|error| !error.in_doubt()) {
            self.answer_draft(conversation, asked, |draft| draft.attempt = None);
        }
        result
    }

    /// El instante del mensaje más nuevo de esa conversación, si está cargada.
    fn newest_of(&self, conversation: &Conversation) -> Option<Option<String>> {
        let state = self.state();
        (state.conversation.as_ref() == Some(conversation) && !state.loading && !state.failed).then(|| state.messages.last().map(|message| message.created_at.clone()))
    }

    async fn was_published(&self, conversation: &Conversation, attempt: &Attempt) -> Result<bool, ApiError> {
        let me = self.core.session().map(|session| session.id);
        Ok(self.page(conversation, None).await?.iter().any(|message| {
            !message.system
                && Some(&message.author_user_id) == me.as_ref()
                && message.body == attempt.body
                && attempt.since.as_deref().is_none_or(|since| compare_at(&message.created_at, since).is_gt())
        }))
    }

    /// Ese texto ya está publicado: fuera de la caja, salvo que entre tanto se
    /// haya escrito otra cosa.
    pub(crate) fn draft_sent(&self, conversation: &Conversation, body: &str) {
        self.change_draft(conversation.clone(), |draft| {
            if draft.edit.is_none() && draft.text.trim() == body {
                draft.text.clear();
                draft.reply_to = None;
                draft.attempt = None;
            }
        });
    }

    /// Sube un fichero y lo cita al final de la caja de esa conversación, que
    /// es lo que lo une al mensaje.
    pub async fn attach_to_draft(&self, conversation: Conversation, file_name: String, bytes: Vec<u8>) -> Result<(), ApiError> {
        let asked = self.core.asked();
        self.data().uploading.push((conversation.clone(), file_name.clone()));
        self.publish();
        let uploaded = self.attach(conversation.clone(), file_name.clone(), bytes).await;
        {
            let mut data = self.data();
            // Leaving took it away: one with its name is of this stay.
            let held = self.core.counters().vouch(&conversation, asked).is_ok();
            if let Some(at) = data.uploading.iter().position(|(to, name)| to == &conversation && name == &file_name).filter(|_| held) {
                data.uploading.remove(at);
            }
        }
        let file = match uploaded {
            Ok(file) => file,
            Err(error) => {
                self.publish();
                return Err(error);
            }
        };
        let Some(token) = file_token(&file) else {
            return Err(ApiError::Server { status: 0, code: "not-an-attachment".into(), message: "That file does not live in this server".into() });
        };
        self.answer_draft(conversation, asked, |draft| {
            if !draft.text.is_empty() && !draft.text.ends_with('\n') {
                draft.text.push('\n');
            }
            draft.text.push_str(&token.text);
            draft.text.push('\n');
        });
        self.publish();
        Ok(())
    }
}
