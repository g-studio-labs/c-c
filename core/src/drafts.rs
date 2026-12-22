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
    /// Los ficheros que van subiendo. Mientras haya, no se manda: su cita
    /// caería en la caja junto a un texto ya publicado.
    #[serde(skip)]
    pub uploading: Vec<String>,
    /// El último envío no llegó. Se guarda con el texto: quien ya no está en
    /// la tarea tiene que enterarse.
    #[serde(default)]
    pub failed: bool,
    /// Ese fallo no dice que no llegara: antes de repetir hay que mirar.
    #[serde(default)]
    pub unconfirmed: bool,
}

impl CommentDraft {
    fn new(internal: bool) -> Self {
        Self { text: String::new(), internal, sending: false, uploading: Vec::new(), failed: false, unconfirmed: false }
    }

    /// Sin nada que recordar. «Interno» encendido sí se recuerda.
    fn is_blank(&self) -> bool {
        self.text.is_empty() && !self.internal && !self.sending && self.uploading.is_empty()
    }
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

    /// Las tareas donde quien está dentro tiene un comentario que no llegó.
    pub fn unsent_comments(&self) -> Vec<String> {
        let Some(owner) = self.seated().session().map(|session| session.id) else { return Vec::new() };
        let drafts = self.inner.drafts.lock().expect("drafts lock");
        let mut tasks: Vec<String> = drafts
            .iter()
            .filter(|((who, _), draft)| *who == owner && draft.failed)
            .map(|((_, task), _)| task.clone())
            .collect();
        tasks.sort();
        tasks
    }

    /// Aparta lo escrito. `owner` es quien lo escribía (el id de su sesión) y
    /// no quien esté dentro al llegar: la última tecla puede llegar con la
    /// sesión ya caducada.
    ///
    /// Sin texto se olvida, salvo que sea interno: quien encendió «interno» y
    /// se fue a mirar otra cosa lo encuentra encendido.
    ///
    /// Vacío y de quien ya no está no borra nada: no es alguien limpiando la
    /// caja, es una pantalla que dejó de poder leerla.
    pub fn keep_comment_draft(&self, owner: &str, task_id: &str, text: &str, internal: bool) {
        let gone = self.seated().session().is_none_or(|session| session.id != owner);
        let mut drafts = self.inner.drafts.lock().expect("drafts lock");
        let at = (owner.to_string(), task_id.to_string());
        if gone && text.is_empty() && drafts.get(&at).is_some_and(|draft| !draft.text.is_empty()) {
            return;
        }
        let mut draft = drafts.remove(&at).unwrap_or_else(|| CommentDraft::new(internal));
        draft.text = text.to_string();
        draft.internal = internal;
        draft.failed &= !text.is_empty();
        draft.unconfirmed &= draft.failed;
        if !draft.is_blank() {
            drafts.insert(at, draft);
        }
        drop(drafts);
        self.comment_drafts_changed(owner);
    }

    /// Manda lo apartado de la tarea abierta, con la visibilidad con la que se
    /// apartó, y lo olvida si no cambió mientras iba; si no llega, lo marca.
    /// Mandándose ya, no hace nada: es el segundo toque de quien salió y
    /// volvió. Con un fichero subiendo no se manda.
    pub async fn send_comment_draft(&self, task_id: &str) -> Result<(), ApiError> {
        let Some(owner) = self.session().map(|session| session.id) else { return Ok(()) };
        if self.tasks().state().task_id.as_deref() != Some(task_id) {
            return Err(refused("no-task-open", "That task is not open"));
        }
        let at = (owner.clone(), task_id.to_string());
        let sent = {
            let mut drafts = self.inner.drafts.lock().expect("drafts lock");
            match drafts.get_mut(&at) {
                Some(draft) if !draft.uploading.is_empty() => return Err(refused("still-uploading", "A file is still uploading")),
                Some(draft) if !draft.sending => {
                    draft.sending = true;
                    draft.failed = false;
                    draft.unconfirmed = false;
                    draft.clone()
                }
                _ => return Ok(()),
            }
        };
        // Antes de mandar: queda apuntado que va en camino.
        self.save_drafts(&owner);
        self.tell_drafts();
        let result = self.tasks().say(&sent.text, sent.internal).await;
        {
            let mut drafts = self.inner.drafts.lock().expect("drafts lock");
            if let Some(draft) = drafts.get_mut(&at) {
                draft.sending = false;
                draft.failed = result.is_err();
                draft.unconfirmed = result.as_ref().is_err_and(ApiError::in_doubt);
                if result.is_ok() && draft.text == sent.text && draft.internal == sent.internal {
                    // Quien escribía en interno lo sigue haciendo.
                    if sent.internal {
                        *draft = CommentDraft::new(true);
                    } else {
                        drafts.remove(&at);
                    }
                }
            }
        }
        // Sin esperar turno: lo publicado no se queda en el aparato.
        self.save_drafts(&owner);
        self.tell_drafts();
        result
    }

    /// Sube un fichero a la tarea abierta y lo cita en su borrador. La cita la
    /// pone el core: la pantalla puede haberse ido mientras subía. Con el
    /// comentario de camino no se admite: la cita llegaría tarde a él.
    pub async fn attach_to_comment(&self, task_id: &str, file_name: &str, bytes: Vec<u8>, internal: bool) -> Result<(), ApiError> {
        let Some(owner) = self.session().map(|session| session.id) else { return Ok(()) };
        if self.tasks().state().task_id.as_deref() != Some(task_id) {
            return Err(refused("no-task-open", "That task is not open"));
        }
        let at = (owner.clone(), task_id.to_string());
        {
            let mut drafts = self.inner.drafts.lock().expect("drafts lock");
            let draft = drafts.entry(at.clone()).or_insert_with(|| CommentDraft::new(internal));
            if draft.sending {
                return Err(refused("already-sending", "The comment is already on its way"));
            }
            draft.uploading.push(file_name.to_string());
        }
        self.comment_drafts_changed(&owner);
        self.tell_drafts();
        let result = self.tasks().attach(file_name, bytes).await;
        {
            let mut drafts = self.inner.drafts.lock().expect("drafts lock");
            if let Some(draft) = drafts.get_mut(&at) {
                if let Some(index) = draft.uploading.iter().position(|name| name == file_name) {
                    draft.uploading.remove(index);
                }
                if let Some(citation) = result.as_ref().ok().and_then(crate::task::file_citation) {
                    if !draft.text.is_empty() && !draft.text.ends_with('\n') {
                        draft.text.push('\n');
                    }
                    draft.text.push_str(&citation);
                }
                if draft.is_blank() {
                    drafts.remove(&at);
                }
            }
        }
        self.comment_drafts_changed(&owner);
        self.tell_drafts();
        result.map(|_| ())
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
