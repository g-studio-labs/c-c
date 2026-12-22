//! La cuenta de quien está dentro: su contraseña, su perfil, su idioma y qué
//! le avisa. Las reglas de los formularios son del core (`account`).

use cac_core::{pref_rows, PrefKey, PrefRow};
use cac_core::{FormCheck, Locale, PasswordChanged, Session};

use crate::{CacCore, CacError};

/// Si el formulario de cambiar la contraseña se puede mandar, y por qué no.
#[uniffi::export]
pub fn check_new_password(current: String, next: String, confirm: String) -> FormCheck {
    cac_core::check_new_password(&current, &next, &confirm)
}

#[uniffi::export]
impl CacCore {
    /// Quita también el «tiene que cambiarla»: la pantalla pasa sola.
    pub async fn change_password(&self, current: String, next: String) -> Result<PasswordChanged, CacError> {
        self.run(move |core| async move { Ok(core.change_password(&current, &next).await?) }).await
    }

    pub async fn update_profile(&self, name: String, email: String) -> Result<Session, CacError> {
        self.run(move |core| async move { Ok(core.update_profile(&name, &email).await?) }).await
    }

    /// `es`, `en`, o vacío para el del teléfono.
    pub async fn set_language(&self, tag: String) -> Result<(), CacError> {
        self.run(move |core| async move { Ok(core.set_language(&tag).await?) }).await
    }

    /// Vacía si no se pudieron leer: no se enseñan interruptores inventados.
    pub async fn notification_prefs(&self, locale: Locale) -> Vec<PrefRow> {
        self.run(move |core| async move { core.notification_prefs().load().await.map(|prefs| pref_rows(&prefs, locale)).unwrap_or_default() }).await
    }

    pub async fn toggle_notification(&self, key: PrefKey, locale: Locale) -> Result<Vec<PrefRow>, CacError> {
        self.run(move |core| async move { Ok(pref_rows(&core.notification_prefs().toggle(key).await?, locale)) }).await
    }
}
