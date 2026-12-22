//! La cuenta de quien está dentro: su contraseña, su perfil, su idioma y qué
//! le avisa. Las reglas de los formularios son del core (`account`).

use cac_core::{date_with_year, pref_rows, text, text_with, Locale, PersonalToken, PrefKey, PrefRow, TOKEN_SCOPES};
use cac_core::{FormCheck, PasswordChanged, Session};

use crate::{CacCore, CacError};

/// Si el formulario de cambiar la contraseña se puede mandar, y por qué no.
#[uniffi::export]
pub fn check_new_password(current: String, next: String, confirm: String) -> FormCheck {
    cac_core::check_new_password(&current, &next, &confirm)
}

/// Un token como se lista: sin su valor, que el servidor no guarda.
#[derive(Debug, Clone, uniffi::Record)]
pub struct TokenRow {
    pub name: String,
    pub preview: String,
    /// Los permisos por su nombre, o que sólo puede leer.
    pub scopes: String,
    pub dates: String,
}

fn token_row(token: &PersonalToken, locale: Locale) -> TokenRow {
    let dated = |key: &str, at: &str| text_with(locale, key, &[("date", &date_with_year(locale, at))]);
    let scopes: Vec<String> = TOKEN_SCOPES.iter().filter(|scope| token.scopes.iter().any(|id| id == scope.id)).map(|scope| text(locale, scope.label_key)).collect();
    let mut dates = vec![
        dated("nav:mcp.tokenCreated", &token.created_at),
        token.last_used_at.as_deref().map(|at| dated("nav:mcp.tokenUsed", at)).unwrap_or_else(|| text(locale, "nav:mcp.tokenNeverUsed")),
    ];
    if let Some(at) = token.expires_at.as_deref() {
        dates.push(dated("nav:mcp.tokenExpires", at));
    }
    TokenRow {
        name: token.name.clone(),
        preview: token.preview.clone(),
        scopes: if scopes.is_empty() { text(locale, "common:admin.readOnlyNote") } else { scopes.join(", ") },
        dates: dates.join(" · "),
    }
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

    /// Los tokens propios, sólo para verlos: se crean y revocan desde el escritorio.
    pub async fn personal_tokens(&self, locale: Locale) -> Result<Vec<TokenRow>, CacError> {
        self.run(move |core| async move { Ok(core.list_personal_tokens().await?.iter().map(|token| token_row(token, locale)).collect()) }).await
    }
}
