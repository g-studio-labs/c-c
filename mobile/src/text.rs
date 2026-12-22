//! The core's texts and rules that need no session.

use cac_core::{ConnectionState, FormCheck, Locale, Organization};

use crate::CacError;

/// The person's choice, else the phone's language, else English.
#[uniffi::export]
pub fn pick_locale(preferred: Option<String>, system: Option<String>) -> Locale {
    cac_core::pick_locale(preferred.as_deref(), system.as_deref())
}

#[uniffi::export]
pub fn locale_tag(locale: Locale) -> String {
    locale.tag().into()
}

/// A phrase of the shared catalog (`app/src/locales`), as in `work:myWork.title`.
#[uniffi::export]
pub fn text(locale: Locale, key: String) -> String {
    cac_core::text(locale, &key)
}

#[uniffi::export]
pub fn text_count(locale: Locale, key: String, count: i64) -> String {
    cac_core::text_count(locale, &key, count)
}

/// What to tell whoever reads the failure. `fallback_key` says what was being
/// attempted, for codes the catalog does not know.
#[uniffi::export]
pub fn error_phrase(locale: Locale, error: CacError, fallback_key: Option<String>) -> String {
    cac_core::error_phrase(locale, &error.into_core(), fallback_key.as_deref())
}

#[uniffi::export]
pub fn check_sign_in(username: String, password: String) -> FormCheck {
    cac_core::check_sign_in(&username, &password)
}

#[uniffi::export]
pub fn org_hint(org: Organization, spaces: u32, locale: Locale) -> String {
    cac_core::org_hint(&org, spaces as usize, locale)
}

#[uniffi::export]
pub fn initials(name: Option<String>, username: String) -> String {
    cac_core::initials(name.as_deref(), &username)
}

/// A task's state (`WorkRow.status`), for the reader.
#[uniffi::export]
pub fn status_label(locale: Locale, status: String) -> String {
    cac_core::status_label(locale, &status)
}

/// Whether to show the «no connection» notice.
#[uniffi::export]
pub fn connection_needs_notice(state: ConnectionState) -> bool {
    state.needs_notice()
}
