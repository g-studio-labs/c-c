//! El comentario que alguien está escribiendo en una tarea y todavía no mandó.
//!
//! Lleva **con quién lo va a leer**: un texto que vuelve sin eso puede salirle
//! al cliente siendo una nota interna. Y lo manda el core, no la pantalla: si
//! quien escribía se va antes de que el servidor conteste, lo publicado se
//! olvida igual y no vuelve a la caja para mandarse dos veces.
//!
//! Cada borrador es de quien lo escribió: entrando otra persona no lo ve, y
//! volviendo la misma (la sesión caducó) sigue ahí. Se guarda en disco
//! (`saved_drafts.rs`) y salir a mano lo borra.

use serde::{Deserialize, Serialize};

use crate::task::refused;
use crate::{ApiError, Core};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct CommentDraft {
    /// El markdown, con las citas de lo que se le adjuntó.
    pub text: String,
    /// Que el cliente no lo lea. Si no se sabe cuál era, interna: el fallo al
    /// revés se lo enseña a quien no debía.
    #[serde(default = "unknown_is_internal")]
    pub internal: bool,
    /// Que va de camino. No se guarda: quien arranca de nuevo no está
    /// mandando nada.
    #[serde(skip)]
    pub sending: bool,
}

fn unknown_is_internal() -> bool {
    true
}

impl Core {
    /// Lo que quien está dentro dejó a medias en esa tarea.
    pub fn comment_draft(&self, task_id: &str) -> Option<CommentDraft> {
        let owner = self.seated().session()?.id;
        self.inner.drafts.lock().expect("drafts lock").get(&(owner, task_id.to_string())).cloned()
    }

    /// Aparta lo escrito. `owner` es quien lo escribía (el id de su sesión) y
    /// no quien esté dentro al llegar: la última tecla puede llegar con la
    /// sesión ya caducada.
    ///
    /// Sin texto se olvida, salvo que sea interno: quien encendió «interno» y
    /// se fue a mirar otra cosa lo encuentra encendido.
    pub fn keep_comment_draft(&self, owner: &str, task_id: &str, text: &str, internal: bool) {
        let mut drafts = self.inner.drafts.lock().expect("drafts lock");
        let at = (owner.to_string(), task_id.to_string());
        let sending = drafts.get(&at).is_some_and(|draft| draft.sending);
        if text.is_empty() && !internal && !sending {
            drafts.remove(&at);
        } else {
            drafts.insert(at, CommentDraft { text: text.to_string(), internal, sending });
        }
        drop(drafts);
        self.comment_drafts_changed(owner);
    }

    /// Manda lo apartado de la tarea abierta, con la visibilidad con la que se
    /// apartó, y lo olvida si no cambió mientras iba. Mandándose ya, no hace
    /// nada: es el segundo toque de quien salió y volvió.
    pub async fn send_comment_draft(&self, task_id: &str) -> Result<(), ApiError> {
        let Some(owner) = self.session().map(|session| session.id) else { return Ok(()) };
        if self.tasks().state().task_id.as_deref() != Some(task_id) {
            return Err(refused("no-task-open", "That task is not open"));
        }
        let at = (owner.clone(), task_id.to_string());
        let sent = {
            let mut drafts = self.inner.drafts.lock().expect("drafts lock");
            match drafts.get_mut(&at) {
                Some(draft) if !draft.sending => {
                    draft.sending = true;
                    draft.clone()
                }
                _ => return Ok(()),
            }
        };
        self.tell_drafts();
        let result = self.tasks().say(&sent.text, sent.internal).await;
        {
            let mut drafts = self.inner.drafts.lock().expect("drafts lock");
            if let Some(draft) = drafts.get_mut(&at) {
                draft.sending = false;
                if result.is_ok() && draft.text == sent.text && draft.internal == sent.internal {
                    drafts.remove(&at);
                }
            }
        }
        self.comment_drafts_changed(&owner);
        self.tell_drafts();
        result
    }

    /// Sube un fichero a la tarea abierta y lo cita en su borrador. La cita la
    /// pone el core: la pantalla puede haberse ido mientras subía.
    pub async fn attach_to_comment(&self, task_id: &str, file_name: &str, bytes: Vec<u8>, internal: bool) -> Result<(), ApiError> {
        let Some(owner) = self.session().map(|session| session.id) else { return Ok(()) };
        if self.tasks().state().task_id.as_deref() != Some(task_id) {
            return Err(refused("no-task-open", "That task is not open"));
        }
        let file = self.tasks().attach(file_name, bytes).await?;
        let Some(citation) = crate::task::file_citation(&file) else { return Ok(()) };
        {
            let mut drafts = self.inner.drafts.lock().expect("drafts lock");
            let draft = drafts
                .entry((owner.clone(), task_id.to_string()))
                .or_insert_with(|| CommentDraft { text: String::new(), internal, sending: false });
            if !draft.text.is_empty() && !draft.text.ends_with('\n') {
                draft.text.push('\n');
            }
            draft.text.push_str(&citation);
        }
        self.comment_drafts_changed(&owner);
        self.tell_drafts();
        Ok(())
    }

    /// Al disco: agrupado si es de quien está dentro, y ya si no.
    fn comment_drafts_changed(&self, owner: &str) {
        match self.session() {
            Some(session) if session.id == owner => self.drafts_changed(),
            _ => self.save_drafts(owner),
        }
    }

    /// Que la pantalla vuelva a leer: el borrador cambió sin que ella lo tocara.
    fn tell_drafts(&self) {
        let state = self.tasks().state();
        self.tell(|to| to.task_changed(state));
    }
}
