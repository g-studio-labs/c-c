//! Lo que alguien está escribiendo y todavía no mandó, en una pantalla que se
//! puede cerrar: un comentario, una descripción.
//!
//! Vive lo que viva el proceso y nunca se guarda. Cada texto es de quien lo
//! escribió: entrando otra persona no lo ve, y volviendo la misma (la sesión
//! caducó, o salió y entró) sigue ahí.

use crate::Core;

impl Core {
    /// Lo que quien está dentro dejó a medias en `key`.
    pub fn draft(&self, key: &str) -> Option<String> {
        let owner = self.seated().session()?.id;
        self.inner.drafts.lock().expect("drafts lock").get(&(owner, key.to_string())).cloned()
    }

    /// Aparta lo escrito; vacío lo olvida. `owner` es quien lo escribía (el id
    /// de su sesión) y no quien esté dentro al llegar: la última tecla puede
    /// llegar con la sesión ya caducada.
    pub fn keep_draft(&self, owner: &str, key: &str, text: &str) {
        let mut drafts = self.inner.drafts.lock().expect("drafts lock");
        let at = (owner.to_string(), key.to_string());
        if text.is_empty() {
            drafts.remove(&at);
        } else {
            drafts.insert(at, text.to_string());
        }
    }
}
