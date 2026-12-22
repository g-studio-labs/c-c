//! La cuenta como la usa un teléfono, contra un servidor de mentira.

mod support;

use cac_core::PrefKey;
use cac_core::{Gate, Locale};
use pollster::block_on;
use serde_json::json;
use support::{ok, signed_in};
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, ResponseTemplate};

fn refused() -> ResponseTemplate {
    ResponseTemplate::new(400).set_body_json(json!({ "success": false, "error": "wrong-password", "message": "That is not your password" }))
}

/// Catches: the profile and the language saved and the old ones still shown.
#[test]
fn a_saved_profile_and_language_are_the_ones_in_the_session() {
    let (runtime, server, core) = signed_in();
    let me = json!({ "id": "u1", "username": "ana", "name": "Ana R", "locale": "es" });
    runtime.block_on(Mock::given(method("GET")).and(path("/api/v1/auth/me")).respond_with(ok(me)).mount(&server));
    runtime.block_on(Mock::given(method("PATCH")).and(path("/api/v1/auth/me")).and(body_partial_json(json!({ "name": "Ana R" }))).respond_with(ok(json!({}))).mount(&server));
    runtime.block_on(Mock::given(method("PATCH")).and(path("/api/v1/auth/locale")).and(body_partial_json(json!({ "locale": "es" }))).respond_with(ok(json!({}))).mount(&server));

    // El idioma primero: guardar el perfil relee la sesión y ya lo traería.
    block_on(core.set_language("es".into())).unwrap();
    assert_eq!(core.workspace().session.unwrap().locale.as_deref(), Some("es"));
    let saved = block_on(core.update_profile("Ana R".into(), "".into())).unwrap();
    assert_eq!(saved.name.as_deref(), Some("Ana R"));
}

/// Catches: a refused password reported as changed.
#[test]
fn a_refused_password_is_told() {
    let (runtime, server, core) = signed_in();
    runtime.block_on(Mock::given(method("POST")).and(path("/api/v1/auth/change-password")).respond_with(refused()).mount(&server));

    let error = block_on(core.change_password("old-password".into(), "new-password".into())).unwrap_err();

    assert_eq!(error.to_string(), "That is not your password");
    assert_eq!(core.gate(), Gate::Open);
}

/// Catches: a switch that does not move, or that stays moved after a refusal.
#[test]
fn a_notification_switch_moves_only_when_the_server_takes_it() {
    let (runtime, server, core) = signed_in();
    let route = "/api/v1/notifications/preferences";
    runtime.block_on(Mock::given(method("GET")).and(path(route)).respond_with(ok(json!({ "dms": true }))).mount(&server));
    runtime.block_on(Mock::given(method("PATCH")).and(path(route)).and(body_partial_json(json!({ "dms": false }))).respond_with(ok(json!({ "dms": false }))).up_to_n_times(1).mount(&server));
    runtime.block_on(Mock::given(method("PATCH")).and(path(route)).respond_with(refused()).mount(&server));
    let dms = |rows: &[cac_core::PrefRow]| rows.iter().find(|row| row.key == PrefKey::Dms).unwrap().on;

    assert!(dms(&block_on(core.notification_prefs(Locale::En))));
    assert!(!dms(&block_on(core.toggle_notification(PrefKey::Dms, Locale::En)).unwrap()));
    assert!(block_on(core.toggle_notification(PrefKey::Dms, Locale::En)).is_err());
}
