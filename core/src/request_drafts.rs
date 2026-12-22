//! Lo que alguien está escribiendo al contestar un pedido y todavía no mandó.
//! Como los demás borradores: de quien lo escribió, sobrevive a salir de la
//! pantalla y a que se cierre la app, y se olvida al contestar.

use serde::{Deserialize, Serialize};

use crate::Core;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(default)]
pub struct AnswerTyped {
    /// La opción marcada de un «decidir».
    pub chosen: String,
    /// La nota o el motivo del rechazo.
    pub note: String,
    pub output: String,
    /// El texto editado de un mensaje, el borrador del que salió y, si el
    /// agente lo rehízo, lo que se había escrito sobre el anterior.
    pub edited: String,
    pub edited_from: String,
    pub aside: String,
    pub screenshot_url: String,
    pub screenshot_name: String,
}

impl AnswerTyped {
    pub(crate) fn bytes(&self) -> usize {
        [&self.chosen, &self.note, &self.output, &self.edited, &self.edited_from, &self.aside, &self.screenshot_url, &self.screenshot_name].iter().map(|part| part.len()).sum()
    }
}

impl Core {
    pub fn request_typed(&self, code: &str) -> AnswerTyped {
        let Some(owner) = self.seated().session().map(|session| session.id) else { return AnswerTyped::default() };
        self.inner.answers.lock().expect("answers lock").get(&(owner, code.to_string())).cloned().unwrap_or_default()
    }

    /// `owner` es quien lo escribía: la última tecla puede llegar con la
    /// sesión ya cambiada. Vacío, se olvida.
    pub fn keep_request_typed(&self, owner: &str, code: &str, typed: AnswerTyped) {
        let at = (owner.to_string(), code.to_string());
        {
            let mut answers = self.inner.answers.lock().expect("answers lock");
            if typed == AnswerTyped::default() {
                answers.remove(&at);
            } else {
                answers.insert(at, typed);
            }
        }
        match self.session() {
            Some(session) if session.id == owner => self.drafts_changed(),
            _ => self.save_drafts(owner),
        }
    }
}
