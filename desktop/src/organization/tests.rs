// Las pruebas de la pantalla de la organización y de las invitaciones
// recibidas. Se incluyen en las de `workspace.rs` (con `include!`) para usar
// su servidor de mentira y sus ayudas.

/// Una organización `o1` en la que Ana tiene `role`, con el espacio `a`,
/// dos miembros (Ana y Bob) y una invitación enviada a Caro, ya caducada.
/// Y otra, `o2` («Cliente»), de la que Ana es miembro.
fn org_server(role: &str) -> FakeServer {
    org_server_with(role, json!([]))
}

/// Lo mismo, con estos proyectos de reportes (las integraciones).
fn org_server_with(role: &str, projects: serde_json::Value) -> FakeServer {
    let server = FakeServer::start();
    let get = |route: &str| Mock::given(method("GET")).and(path(route.to_string()));
    let mut organization = org("o1", "G Studio");
    organization["role"] = json!(role);
    organization["defaultInviteRole"] = json!("member");
    server.mount(get("/api/v1/organizations/").respond_with(ok(json!([organization, org("o2", "Cliente")]))));
    server.mount(get("/api/v1/organizations/o2/members").respond_with(ok(json!([{ "userId": "u1", "username": "ana", "role": "member" }]))));
    server.mount(get("/api/v1/task-spaces/").respond_with(ok(json!([space("a", "Producto")]))));
    server.mount(get("/api/v1/docs/").respond_with(ok(json!({}))));
    server.mount(get("/api/v1/tasks/").respond_with(ok(json!([]))));
    server.mount(get("/api/v1/report-projects/").respond_with(ok(projects)));
    server.mount(get("/api/v1/organizations/o1/members").respond_with(ok(json!([
        { "userId": "u1", "username": "ana", "name": "Ana Ruiz", "email": "ana@x.com", "role": role, "lastSeenAt": null },
        { "userId": "u2", "username": "bob", "email": "bob@acme.io", "role": "viewer" },
    ]))));
    server.mount(get("/api/v1/organizations/o1/invitations").respond_with(ok(json!([{
        "id": "inv-1", "orgId": "o1", "orgName": "G Studio", "role": "viewer", "status": "pending", "invitedBy": "ana",
        "invitedUser": "caro", "createdAt": "2026-01-01T10:00:00Z", "expiresAt": "2026-01-15T10:00:00Z",
    }]))));
    server
}

fn open_org(role: &str, cx: &mut TestAppContext) -> (FakeServer, AnyWindowHandle) {
    open_org_sized(role, 1100., cx)
}

fn open_org_sized(role: &str, width: f32, cx: &mut TestAppContext) -> (FakeServer, AnyWindowHandle) {
    let server = org_server(role);
    server.install(cx);
    let window = open_sized(width, cx);
    wait_until(cx, "el árbol llega", |cx| on_screen(window, "tree-a", cx));
    click(window, "rail-organization", cx);
    wait_until(cx, "llegan los miembros", |cx| on_screen(window, "org-member-u2", cx));
    (server, window)
}

/// Pulsa el campo y escribe en él.
fn type_into(window: AnyWindowHandle, field: &str, text: &str, cx: &mut TestAppContext) {
    let (field, text) = (gpui_kit::SharedString::from(field.to_string()), text.to_string());
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(field, cx);
        window.input(&text, cx);
    })
    .unwrap();
}

fn stop_stream(cx: &mut TestAppContext) {
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

/// «Organización» en el riel abre su pantalla con quién está; quien sólo es
/// miembro no ve las invitaciones ni lo que no puede tocar, y un clic en el
/// árbol vuelve a las tareas, también en la lista que ya estaba elegida.
///
/// Roturas que atrapa: el botón del riel que sigue sin hacer nada; ofrecer
/// la pestaña de invitaciones, cambiar papeles o quitar gente a quien no
/// administra; la pantalla que se queda encima al pulsar en el árbol la
/// lista en la que ya se estaba.
#[gpui_kit::test]
fn the_organization_rail_opens_its_people_and_the_tree_leaves_it(cx: &mut TestAppContext) {
    let server = org_server("member");
    server.install(cx);
    let window = open(cx);
    wait_until(cx, "el árbol llega", |cx| on_screen(window, "tree-l-a", cx));
    click(window, "tree-l-a", cx);
    wait_until(cx, "acotado a la lista", |cx| cx.update(|cx| Backend::snapshot(cx).read(cx).my_work.scope.is_some()));
    click(window, "rail-organization", cx);
    wait_until(cx, "llegan los miembros", |cx| on_screen(window, "org-member-u2", cx));
    assert!(on_screen(window, "org-page", cx) && on_screen(window, "org-tab-members", cx));
    assert!(!on_screen(window, "org-tab-invites", cx), "un miembro ve la pestaña de invitaciones");
    assert!(!on_screen(window, "org-member-remove-u2", cx) && !on_screen(window, "org-member-role-u2", cx), "un miembro puede quitar o cambiar papeles");
    assert!(!on_screen(window, "org-invite", cx));

    click(window, "tree-l-a", cx);
    wait_until(cx, "vuelve a las tareas", |cx| !on_screen(window, "org-page", cx));
    assert!(on_screen(window, "view-title", cx));
    stop_stream(cx);
}

/// Desde la organización, un clic en el panel de otro módulo (aquí, un
/// canal en el de comunicación, que no abre tarea ni documento) lleva a lo
/// pulsado.
///
/// Rotura que atrapa: la pantalla de la organización que se queda encima
/// de lo que se eligió en el panel.
#[gpui_kit::test]
fn a_click_in_another_modules_panel_leaves_the_organization(cx: &mut TestAppContext) {
    let (_server, window) = open_org("member", cx);
    click(window, "rail-comms", cx);
    wait_until(cx, "sale el panel de comunicación", |cx| on_screen(window, "comms-channel-a", cx));
    click(window, "rail-organization", cx);
    wait_until(cx, "vuelve la organización", |cx| on_screen(window, "org-page", cx));
    assert!(on_screen(window, "comms-channel-a", cx), "el panel deja de ser el del módulo");
    click(window, "comms-channel-a", cx);
    wait_until(cx, "abre lo pulsado", |cx| !on_screen(window, "org-page", cx));
    stop_stream(cx);
}

/// Quitar a alguien pregunta nombrándolo; cancelar no lo quita y aceptar
/// lo saca de la tabla.
///
/// Roturas que atrapa: quitar sin preguntar; una pregunta que no dice a
/// quién; quitar al cancelar; dejarlo en la tabla.
#[gpui_kit::test]
fn removing_a_member_asks_naming_them(cx: &mut TestAppContext) {
    let (server, window) = open_org("admin", cx);
    server.mount(Mock::given(method("DELETE")).and(path("/api/v1/organizations/o1/members/u2")).respond_with(ok(json!(null))));
    let deletes = |server: &FakeServer| server.requests().iter().filter(|request| request.method.as_str() == "DELETE").count();

    click(window, "org-member-remove-u2", cx);
    let (title, body) = cx.pending_prompt().expect("quitó sin preguntar");
    assert_eq!(title, "¿Quitar a @bob?");
    assert!(body.contains("G Studio"), "{body}");
    cx.simulate_prompt_answer("Cancelar");
    cx.run_until_parked();
    assert_eq!(deletes(&server), 0, "quitó al cancelar");

    click(window, "org-member-remove-u2", cx);
    cx.simulate_prompt_answer("Quitar");
    wait_until(cx, "sale de la tabla", |cx| !on_screen(window, "org-member-u2", cx));
    assert_eq!(deletes(&server), 1);
    stop_stream(cx);
}

/// Invitaciones: la caducada se ve como tal y se puede revivir; elegir a
/// alguien e invitarlo manda su papel y vuelve a leer la lista.
///
/// Roturas que atrapa: esconder la caducada o llamarla vigente; un
/// «Reenviar» que no llega al servidor; invitar con otro papel que el
/// elegido o sin haber elegido a nadie; no releer tras invitar.
#[gpui_kit::test]
fn an_admin_sees_the_expired_invitation_and_invites_someone(cx: &mut TestAppContext) {
    let (server, window) = open_org("admin", cx);
    server.mount(Mock::given(method("POST")).and(path("/api/v1/organizations/o1/invitations/inv-1/resend")).respond_with(ok(json!(null))));
    server.mount(Mock::given(method("GET")).and(path("/api/v1/users/search")).respond_with(ok(json!([{ "id": "u-dan", "username": "dan" }]))));
    server.mount(Mock::given(method("POST")).and(path("/api/v1/organizations/o1/invitations")).respond_with(ok(json!(null))));

    click(window, "org-tab-invites", cx);
    wait_until(cx, "sale la invitación", |cx| on_screen(window, "org-invite-inv-1", cx));
    assert_eq!(label(window, "org-invite-deadline-inv-1", cx), "caducada");

    let lists_before = server.hits("/api/v1/organizations/o1/invitations");
    click(window, "org-invite-resend-inv-1", cx);
    wait_until(cx, "la reenvía y relee", |_| server.hits("/api/v1/organizations/o1/invitations/inv-1/resend") == 1 && server.hits("/api/v1/organizations/o1/invitations") > lists_before);

    assert!(!on_screen(window, "org-person-u-dan", cx));
    type_into(window, "org-people-search", "da", cx);
    wait_until(cx, "sale Dan", |cx| on_screen(window, "org-person-u-dan", cx));
    click(window, "org-person-u-dan", cx);
    click(window, "org-invite-role", cx);
    wait_until(cx, "se abre el menú del papel", |cx| on_screen(window, "org-invite-role-admin", cx));
    click(window, "org-invite-role-admin", cx);
    click(window, "org-send-invitation", cx);
    wait_until(cx, "la manda", |_| {
        server.requests().iter().any(|request| request.method.as_str() == "POST" && request.url.path() == "/api/v1/organizations/o1/invitations")
    });
    let sent = server.requests().into_iter().find(|request| request.method.as_str() == "POST" && request.url.path() == "/api/v1/organizations/o1/invitations").unwrap();
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&sent.body).unwrap(), json!({ "userId": "u-dan", "role": "admin" }));
    wait_until(cx, "lo dice", |cx| on_screen(window, "org-notice", cx));
    assert_eq!(label(window, "org-notice", cx), "Invitado @dan a G Studio");
    stop_stream(cx);
}

/// Las fichas de los espacios cuentan sus tareas y dicen quién los ve, y
/// «Gestionar» lleva a las tareas de ese espacio.
///
/// Roturas que atrapa: no sumar las listas de las carpetas; un «Gestionar»
/// que no hace nada o que deja la organización encima.
#[gpui_kit::test]
fn a_space_card_counts_and_manage_goes_to_its_tasks(cx: &mut TestAppContext) {
    let (_server, window) = open_org("member", cx);
    click(window, "org-tab-spaces", cx);
    wait_until(cx, "sale la ficha", |cx| on_screen(window, "org-space-a", cx));
    assert_eq!(label(window, "org-space-tasks-a", cx), "7 · 5 abiertas");
    assert_eq!(label(window, "org-space-access-a", cx), "toda la organización");

    click(window, "org-space-manage-a", cx);
    wait_until(cx, "va a sus tareas", |cx| !on_screen(window, "org-page", cx));
    assert_eq!(cx.update(|cx| Backend::snapshot(cx).read(cx).my_work.scope.clone().map(|scope| scope.id)), Some("a".to_string()));
    stop_stream(cx);
}

/// Borrar la organización: sólo un superadmin, y escribiendo la frase
/// entera.
///
/// Roturas que atrapa: dejar borrar a quien no es superadmin; un botón que
/// se enciende con el nombre a secas; borrar sin la frase exacta, también
/// con Enter.
#[gpui_kit::test]
fn deleting_the_organization_is_typed_out(cx: &mut TestAppContext) {
    // Ancho para las tres tarjetas en una fila: la de peligro, a la vista.
    let (server, window) = open_org_sized("admin", 1500., cx);
    click(window, "org-tab-general", cx);
    wait_until(cx, "sale General", |cx| on_screen(window, "org-danger", cx));
    click(window, "org-delete", cx);
    assert!(!on_screen(window, "org-delete-dialog", cx), "un admin que no es superadmin abre el borrado");

    cx.update(|cx| {
        let boss = serde_json::from_value(json!({ "id": "u1", "username": "ana", "superadmin": true })).unwrap();
        Backend::core(cx).update_session(boss).unwrap();
    });
    wait_until(cx, "la pantalla sabe que es superadmin", |cx| cx.update(|cx| Backend::snapshot(cx).read(cx).session.as_ref().is_some_and(|session| session.superadmin)));
    server.mount(Mock::given(method("DELETE")).and(path("/api/v1/organizations/o1")).respond_with(ok(json!(null))));
    click(window, "org-delete", cx);
    wait_until(cx, "se abre el diálogo", |cx| on_screen(window, "org-delete-dialog", cx));
    type_into(window, "org-delete-phrase", "G Studio", cx);
    click(window, "org-delete-confirm", cx);
    // Y tampoco con Enter, que no pasa por el botón apagado.
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    let deletes = |server: &FakeServer| server.requests().iter().filter(|request| request.method.as_str() == "DELETE").count();
    assert_eq!(deletes(&server), 0, "borró con el nombre a secas");

    click(window, "org-delete-cancel", cx);
    click(window, "org-delete", cx);
    wait_until(cx, "se abre otra vez, vacío", |cx| on_screen(window, "org-delete-dialog", cx));
    type_into(window, "org-delete-phrase", "delete/G Studio", cx);
    click(window, "org-delete-confirm", cx);
    wait_until(cx, "la borra", |_| deletes(&server) == 1);
    stop_stream(cx);
}

/// Las invitaciones que te esperan: una fila al pie del panel con cuántas,
/// su pantalla, y aceptar una la quita y baja el número del riel.
///
/// Roturas que atrapa: la fila que no sale (o sale sin ninguna); aceptar
/// sin llamar al servidor; la invitación aceptada que se queda en la lista;
/// el riel que sigue contándola.
#[gpui_kit::test]
fn an_invitation_for_you_is_accepted_from_the_panel(cx: &mut TestAppContext) {
    let server = org_server("member");
    let invitation = json!({ "id": "i9", "orgId": "o9", "orgName": "Dwit", "role": "viewer", "status": "pending", "invitedBy": "bea", "createdAt": "2026-11-20T10:00:00Z" });
    server.mount(Mock::given(method("GET")).and(path("/api/v1/invitations/")).respond_with(ok(json!([invitation]))).up_to_n_times(2));
    server.mount(Mock::given(method("GET")).and(path("/api/v1/invitations/")).respond_with(ok(json!([]))));
    server.mount(Mock::given(method("POST")).and(path("/api/v1/invitations/i9/accept")).respond_with(ok(json!(null))));
    server.install(cx);
    let window = open(cx);
    wait_until(cx, "sale la fila de invitaciones", |cx| on_screen(window, "panel-invitations", cx));
    assert_eq!(label(window, "rail-organization", cx), "Organización (1)");

    click(window, "panel-invitations", cx);
    wait_until(cx, "sale la invitación", |cx| on_screen(window, "invitation-i9", cx));
    click(window, "invitation-accept-i9", cx);
    wait_until(cx, "la acepta", |_| server.hits("/api/v1/invitations/i9/accept") == 1);
    wait_until(cx, "sale de la lista", |cx| !on_screen(window, "invitation-i9", cx));
    wait_until(cx, "el riel deja de contarla", |cx| !on_screen(window, "rail-organization-count", cx));
    assert!(!on_screen(window, "panel-invitations", cx), "la fila sigue sin invitaciones");
    stop_stream(cx);
}

/// Cambiar de organización con su pantalla delante la deja delante, con
/// lo de la otra.
///
/// Rotura que atrapa: cerrar la pantalla porque el core suelta o vuelve a
/// elegir conversación, ámbito o documento al cambiar de organización.
#[gpui_kit::test]
fn switching_organization_keeps_its_screen(cx: &mut TestAppContext) {
    let (server, window) = open_org("admin", cx);
    // Con un documento abierto: cambiar de organización lo cierra, y eso no
    // es irse de la pantalla.
    server.mount(Mock::given(method("GET")).and(path("/api/v1/docs/space/a")).respond_with(ok(json!({ "doc": null, "orgId": "o1", "tabs": [], "decisions": [] }))));
    cx.update(|cx| Backend::run(cx, |core| async move { core.docs().open("a").await }));
    wait_until(cx, "se abre el documento", |cx| cx.update(|cx| Backend::snapshot(cx).read(cx).docs.target.is_some()));
    click(window, "rail-organization", cx);
    wait_until(cx, "vuelve la organización", |cx| on_screen(window, "org-page", cx));
    cx.update(|cx| Backend::run(cx, |core| async move { core.switch_org("o2").await; }));
    wait_until(cx, "pasa a la otra", |cx| on_screen(window, "org-page-title", cx) && label(window, "org-page-title", cx) == "Cliente");
    cx.run_until_parked();
    assert!(on_screen(window, "org-page", cx), "cambiar de organización cerró la pantalla");
    stop_stream(cx);
}

/// Quitarte a ti mismo te lleva a otra organización.
///
/// Rotura que atrapa: seguir en la que dejaste, con un papel que ya no
/// tienes.
#[gpui_kit::test]
fn removing_yourself_moves_you_to_another_organization(cx: &mut TestAppContext) {
    let (server, window) = open_org("admin", cx);
    server.mount(Mock::given(method("DELETE")).and(path("/api/v1/organizations/o1/members/u1")).respond_with(ok(json!(null))));
    click(window, "org-member-remove-u1", cx);
    cx.simulate_prompt_answer("Quitar");
    wait_until(cx, "pasa a la otra", |cx| cx.update(|cx| Backend::snapshot(cx).read(cx).orgs.current_org_id.as_deref() == Some("o2")));
    stop_stream(cx);
}

/// Bajarte el papel a ti mismo vuelve a leer tu papel: dejan de salir las
/// invitaciones.
///
/// Rotura que atrapa: seguir viendo lo de admin tras dejar de serlo.
#[gpui_kit::test]
fn demoting_yourself_rereads_your_role(cx: &mut TestAppContext) {
    let server = FakeServer::start();
    let get = |route: &str| Mock::given(method("GET")).and(path(route.to_string()));
    let mut admin = org("o1", "G Studio");
    admin["role"] = json!("admin");
    let mut viewer = admin.clone();
    viewer["role"] = json!("viewer");
    server.mount(get("/api/v1/organizations/").respond_with(ok(json!([admin]))).up_to_n_times(1));
    server.mount(get("/api/v1/organizations/").respond_with(ok(json!([viewer]))));
    for mock in [
        get("/api/v1/task-spaces/").respond_with(ok(json!([space("a", "Producto")]))),
        get("/api/v1/docs/").respond_with(ok(json!({}))),
        get("/api/v1/tasks/").respond_with(ok(json!([]))),
        get("/api/v1/report-projects/").respond_with(ok(json!([]))),
        get("/api/v1/organizations/o1/invitations").respond_with(ok(json!([]))),
        get("/api/v1/organizations/o1/members").respond_with(ok(json!([{ "userId": "u1", "username": "ana", "role": "admin" }, { "userId": "u2", "username": "bob", "role": "viewer" }]))),
        Mock::given(method("PATCH")).and(path("/api/v1/organizations/o1/members/u1")).respond_with(ok(json!(null))),
    ] {
        server.mount(mock);
    }
    server.install(cx);
    let window = open(cx);
    wait_until(cx, "el árbol llega", |cx| on_screen(window, "tree-a", cx));
    click(window, "rail-organization", cx);
    wait_until(cx, "llegan los miembros", |cx| on_screen(window, "org-member-u2", cx));
    assert!(on_screen(window, "org-tab-invites", cx));
    click(window, "org-member-role-u1", cx);
    wait_until(cx, "se abre el menú del papel", |cx| on_screen(window, "org-member-role-u1-viewer", cx));
    click(window, "org-member-role-u1-viewer", cx);
    wait_until(cx, "deja de ser admin", |cx| !on_screen(window, "org-tab-invites", cx));
    stop_stream(cx);
}

/// El perfil y la organización no se pisan: abrir uno cierra el otro, y el
/// riel enciende la organización, o nada con el perfil, nunca dos cosas.
///
/// Roturas que atrapa: el perfil pintado debajo de la organización (o al
/// revés); la organización encendida en el riel con el perfil delante; un
/// módulo encendido a la vez que la organización.
#[gpui_kit::test]
fn the_profile_and_the_organization_exclude_each_other(cx: &mut TestAppContext) {
    let server = org_server("admin");
    server.install(cx);
    let (window, workspace) = open_with_view(1100., cx);
    wait_until(cx, "el árbol llega", |cx| on_screen(window, "tree-a", cx));
    let lit = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let workspace = workspace.read(cx);
            let modules = (1..=4).filter(|slot| workspace.module_active(*slot, cx)).count();
            (modules, workspace.organization_lit())
        })
    };
    let shown = |cx: &mut TestAppContext| (on_screen(window, "org-page", cx), on_screen(window, "profile", cx));

    click(window, "rail-organization", cx);
    wait_until(cx, "sale la organización", |cx| on_screen(window, "org-page", cx));
    assert_eq!(lit(cx), (0, true));

    click(window, "account-menu", cx);
    wait_until(cx, "el menú se abre", |cx| on_screen(window, "account-profile", cx));
    click(window, "account-profile", cx);
    cx.run_until_parked();
    assert_eq!(shown(cx), (false, true), "el perfil no tapa la organización");
    assert_eq!(lit(cx), (0, false), "el riel sigue encendiendo algo con el perfil delante");

    click(window, "rail-organization", cx);
    cx.run_until_parked();
    assert_eq!(shown(cx), (true, false), "la organización no cierra el perfil");
    assert_eq!(lit(cx), (0, true));

    click(window, "rail-work", cx);
    cx.run_until_parked();
    assert_eq!(shown(cx), (false, false));
    assert_eq!(lit(cx), (1, false));
    stop_stream(cx);
}

fn open_org_with(server: FakeServer, cx: &mut TestAppContext) -> (FakeServer, AnyWindowHandle) {
    server.install(cx);
    let window = open_sized(1100., cx);
    wait_until(cx, "el árbol llega", |cx| on_screen(window, "tree-a", cx));
    click(window, "rail-organization", cx);
    wait_until(cx, "llegan los miembros", |cx| on_screen(window, "org-member-u2", cx));
    (server, window)
}

fn request_body(server: &FakeServer, verb: &str, route: &str) -> serde_json::Value {
    let sent = server.requests().into_iter().find(|request| request.method.as_str() == verb && request.url.path() == route).unwrap_or_else(|| panic!("no hubo {verb} {route}"));
    serde_json::from_slice(&sent.body).unwrap_or(json!(null))
}

fn count_of(server: &FakeServer, verb: &str, route: &str) -> usize {
    server.requests().iter().filter(|request| request.method.as_str() == verb && request.url.path() == route).count()
}

fn a_meeting() -> serde_json::Value {
    json!({
        "id": "m1", "orgId": "o1", "title": "Daily", "wallTime": "09:30", "timezone": "America/Mexico_City", "freq": "weekly",
        "interval": 1, "weekdays": "1,2,3,4,5", "nextFireAt": "2026-10-05T15:30:00Z", "paused": false, "excludedUserIds": ["u2"],
    })
}

fn meetings_server(role: &str) -> FakeServer {
    let server = org_server(role);
    server.mount(Mock::given(method("GET")).and(path("/api/v1/organizations/o1/meetings/")).respond_with(ok(json!([a_meeting()]))));
    server.mount(Mock::given(method("PATCH")).and(path("/api/v1/meetings/m1/")).respond_with(ok(json!(null))));
    server.mount(Mock::given(method("DELETE")).and(path("/api/v1/meetings/m1/")).respond_with(ok(json!(null))));
    server.mount(Mock::given(method("PUT")).and(path("/api/v1/meetings/m1/recipients")).respond_with(ok(json!(null))));
    server.mount(Mock::given(method("POST")).and(path("/api/v1/organizations/o1/meetings/")).respond_with(ok(json!(null))));
    server
}

/// La ficha de una reunión dice su regla, a qué hora suena con su ciudad y
/// a cuántos les llega; quitar a alguien manda la lista de excluidos
/// entera; pausar manda sólo la bandera; borrar pregunta nombrándola.
///
/// Roturas que atrapa: una regla sin sus días; la hora sin la ciudad; contar
/// como convocado a quien se quitó; pausar mandando la reunión entera;
/// borrar sin preguntar o al cancelar; olvidar releer tras cada cambio.
#[gpui_kit::test]
fn a_meeting_card_says_when_and_who_and_its_buttons_change_it(cx: &mut TestAppContext) {
    let (server, window) = open_org_with(meetings_server("admin"), cx);
    click(window, "org-tab-meetings", cx);
    wait_until(cx, "sale la reunión", |cx| on_screen(window, "org-meeting-m1", cx));
    assert_eq!(label(window, "org-meeting-rule-m1", cx), "Semanal · lun, mar, mié, jue, vie");
    assert!(label(window, "org-meeting-when-m1", cx).starts_with("09:30 en Mexico City"), "{}", label(window, "org-meeting-when-m1", cx));
    assert_eq!(label(window, "org-meeting-reaches-m1", cx), "1 de 2");

    click(window, "org-meeting-people-m1", cx);
    wait_until(cx, "salen los miembros", |cx| on_screen(window, "org-meeting-person-m1-u1", cx));
    click(window, "org-meeting-person-m1-u2", cx);
    wait_until(cx, "manda quién queda excluido", |_| count_of(&server, "PUT", "/api/v1/meetings/m1/recipients") == 1);
    assert_eq!(request_body(&server, "PUT", "/api/v1/meetings/m1/recipients"), json!({ "excludedUserIds": [] }));

    let reads = server.hits("/api/v1/organizations/o1/meetings/");
    click(window, "org-meeting-pause-m1", cx);
    wait_until(cx, "pausa y relee", |_| count_of(&server, "PATCH", "/api/v1/meetings/m1/") == 1 && server.hits("/api/v1/organizations/o1/meetings/") > reads);
    assert_eq!(request_body(&server, "PATCH", "/api/v1/meetings/m1/"), json!({ "paused": true }));

    click(window, "org-meeting-delete-m1", cx);
    let (title, _) = cx.pending_prompt().expect("borró sin preguntar");
    assert_eq!(title, "¿Borrar Daily?");
    cx.simulate_prompt_answer("Cancelar");
    cx.run_until_parked();
    assert_eq!(count_of(&server, "DELETE", "/api/v1/meetings/m1/"), 0, "borró al cancelar");
    click(window, "org-meeting-delete-m1", cx);
    cx.simulate_prompt_answer("Borrar");
    wait_until(cx, "la borra", |_| count_of(&server, "DELETE", "/api/v1/meetings/m1/") == 1);
    stop_stream(cx);
}

/// Crear una reunión manda la regla entera —entre semana, la hora y la zona
/// escritas— y no se puede guardar sin nombre.
///
/// Roturas que atrapa: guardar sin nombre; los días de entre semana que no
/// viajan; la hora que no llega como se escribió; no cerrar el formulario ni
/// releer al guardar.
#[gpui_kit::test]
fn creating_a_meeting_sends_the_whole_rule(cx: &mut TestAppContext) {
    let (server, window) = open_org_with(meetings_server("admin"), cx);
    click(window, "org-tab-meetings", cx);
    wait_until(cx, "sale la reunión", |cx| on_screen(window, "org-meeting-m1", cx));
    click(window, "org-meeting-new", cx);
    wait_until(cx, "sale el formulario", |cx| on_screen(window, "org-meeting-form", cx));
    click(window, "org-meeting-save", cx);
    cx.run_until_parked();
    assert_eq!(count_of(&server, "POST", "/api/v1/organizations/o1/meetings/"), 0, "guardó sin nombre");

    type_into(window, "org-meeting-title", "Retro", cx);
    wait_until(cx, "la vista previa dice la hora", |cx| on_screen(window, "org-meeting-preview", cx));
    click(window, "org-meeting-save", cx);
    wait_until(cx, "la manda", |_| count_of(&server, "POST", "/api/v1/organizations/o1/meetings/") == 1);
    let body = request_body(&server, "POST", "/api/v1/organizations/o1/meetings/");
    assert_eq!((body["title"].as_str(), body["wallTime"].as_str(), body["freq"].as_str(), body["weekdays"].as_str()), (Some("Retro"), Some("09:00"), Some("weekly"), Some("1,2,3,4,5")), "{body}");
    assert!(cac_core::is_zone(body["timezone"].as_str().unwrap_or_default()), "{body}");
    wait_until(cx, "se cierra el formulario", |cx| !on_screen(window, "org-meeting-form", cx));
    stop_stream(cx);
}

/// Quien sólo es miembro ve las reuniones pero ni las crea ni las cambia.
///
/// Rotura que atrapa: ofrecer a un miembro crear, editar, pausar o quitar.
#[gpui_kit::test]
fn a_member_sees_meetings_but_cannot_change_them(cx: &mut TestAppContext) {
    let (_server, window) = open_org_with(meetings_server("member"), cx);
    click(window, "org-tab-meetings", cx);
    wait_until(cx, "sale la reunión", |cx| on_screen(window, "org-meeting-m1", cx));
    let shown: Vec<&str> = ["org-meeting-new", "org-meeting-edit-m1", "org-meeting-pause-m1", "org-meeting-delete-m1", "org-meeting-people-m1"].into_iter().filter(|id| on_screen(window, id, cx)).collect();
    assert!(shown.is_empty(), "un miembro ve: {shown:?}");
    stop_stream(cx);
}

fn github_status(configured: bool, unbound: serde_json::Value) -> serde_json::Value {
    json!({
        "configured": configured,
        "installations": [{ "id": "i1", "installationId": 5, "accountLogin": "dwit", "orgId": "o1" }],
        "repos": [{ "id": "r1", "installationId": 5, "repoId": 100, "fullName": "dwit/api", "orgId": "o1", "spaceId": "", "bareRefs": false, "showDocs": false }],
        "unbound": unbound,
    })
}

fn github_server(role: &str, status: serde_json::Value) -> FakeServer {
    let server = org_server(role);
    server.mount(Mock::given(method("GET")).and(path("/api/v1/organizations/o1/github/")).respond_with(ok(status)));
    server.mount(Mock::given(method("POST")).and(path("/api/v1/organizations/o1/github/link")).respond_with(ok(json!({ "url": "https://github.com/apps/cac/installations/new?state=s" }))));
    server.mount(Mock::given(method("PATCH")).and(path("/api/v1/organizations/o1/github/repos/r1")).respond_with(ok(json!({
        "id": "r1", "installationId": 5, "repoId": 100, "fullName": "dwit/api", "orgId": "o1", "spaceId": "a", "bareRefs": false, "showDocs": false,
    }))));
    server.mount(Mock::given(method("POST")).and(path("/api/v1/organizations/o1/github/installations/9/adopt")).respond_with(ok(json!(null))));
    server
}

/// Sin la App en el servidor se dice, y no hay botón que no lleve a nada.
///
/// Rotura que atrapa: ofrecer conectar un GitHub que el servidor no tiene.
#[gpui_kit::test]
fn without_the_github_app_the_tab_says_so(cx: &mut TestAppContext) {
    let (_server, window) = open_org_with(github_server("admin", github_status(false, json!([]))), cx);
    click(window, "org-tab-github", cx);
    wait_until(cx, "lo dice", |cx| on_screen(window, "org-github-off", cx));
    assert!(!on_screen(window, "org-github-connect", cx));
    stop_stream(cx);
}

/// Conectar abre en el navegador la dirección del servidor; un repo se
/// enlaza a un espacio de esta organización y sólo entonces ofrece sus docs.
///
/// Roturas que atrapa: conectar sin pedir la dirección o sin abrirla; el
/// cuerpo del cambio sin el resto del repo (el servidor reemplaza); los docs
/// de un repo sin enlazar.
#[gpui_kit::test]
fn connecting_opens_the_browser_and_a_repo_links_to_a_space(cx: &mut TestAppContext) {
    let (server, window) = open_org_with(github_server("admin", github_status(true, json!([]))), cx);
    click(window, "org-tab-github", cx);
    wait_until(cx, "sale el repo", |cx| on_screen(window, "org-github-repo-r1", cx));
    assert!(!on_screen(window, "org-github-docs-r1", cx), "docs en un repo sin enlazar");

    click(window, "org-github-connect", cx);
    wait_until(cx, "se abre fuera", |cx| cx.opened_url().is_some());
    assert_eq!(cx.opened_url().as_deref(), Some("https://github.com/apps/cac/installations/new?state=s"));
    assert_eq!(request_body(&server, "POST", "/api/v1/organizations/o1/github/link"), json!({}));

    click(window, "org-github-space-r1", cx);
    wait_until(cx, "se abre el menú", |cx| on_screen(window, "org-github-space-r1-a", cx));
    click(window, "org-github-space-r1-a", cx);
    wait_until(cx, "lo guarda", |_| count_of(&server, "PATCH", "/api/v1/organizations/o1/github/repos/r1") == 1);
    assert_eq!(request_body(&server, "PATCH", "/api/v1/organizations/o1/github/repos/r1"), json!({ "spaceId": "a", "bareRefs": false, "showDocs": false }));
    wait_until(cx, "ya hay docs que ofrecer", |cx| on_screen(window, "org-github-docs-r1", cx));
    stop_stream(cx);
}

/// Una instalación sin organización se ata preguntando antes y con sus
/// repos a la vista; quien no administra ni la ve ni conecta.
///
/// Roturas que atrapa: atar sin preguntar o al cancelar; una pregunta sin
/// los repos; enseñar la sección o el botón a quien no administra.
#[gpui_kit::test]
fn an_unbound_installation_is_linked_only_after_asking(cx: &mut TestAppContext) {
    let unbound = json!([{ "installationId": 9, "accountLogin": "Crossfire", "repos": ["Crossfire/app"] }]);
    let (server, window) = open_org_with(github_server("admin", github_status(true, unbound.clone())), cx);
    click(window, "org-tab-github", cx);
    wait_until(cx, "sale la sección", |cx| on_screen(window, "org-github-adopt-9", cx));
    click(window, "org-github-adopt-9", cx);
    let (title, body) = cx.pending_prompt().expect("ató sin preguntar");
    assert!(title.contains("Crossfire") && body.contains("Crossfire/app"), "{title} / {body}");
    cx.simulate_prompt_answer("Cancelar");
    cx.run_until_parked();
    assert_eq!(count_of(&server, "POST", "/api/v1/organizations/o1/github/installations/9/adopt"), 0, "ató al cancelar");
    click(window, "org-github-adopt-9", cx);
    cx.simulate_prompt_answer("Atar a esta organización");
    wait_until(cx, "la ata", |_| count_of(&server, "POST", "/api/v1/organizations/o1/github/installations/9/adopt") == 1);
    stop_stream(cx);

    let (_server, window) = open_org_with(github_server("member", github_status(true, unbound)), cx);
    click(window, "org-tab-github", cx);
    wait_until(cx, "sale el repo", |cx| on_screen(window, "org-github-repo-r1", cx));
    assert!(!on_screen(window, "org-github-unbound", cx) && !on_screen(window, "org-github-connect", cx));
    stop_stream(cx);
}

fn a_project() -> serde_json::Value {
    json!({
        "id": "p1", "orgId": "o1", "name": "boaty", "slug": "boaty", "rateLimitPerHour": 500, "rateLimitPerReporterPerHour": 7, "isActive": true,
        "webhookUrl": "", "webhookConfigured": false, "createdAt": "2026-08-01T00:00:00Z", "reportsThisMonth": 12, "listId": "in-a",
    })
}

fn integrations_server(projects: serde_json::Value) -> FakeServer {
    integrations_server_as("admin", projects, None)
}

/// Con la respuesta de crear retenida, si se da una `Gate`.
fn integrations_server_as(role: &str, projects: serde_json::Value, create_held: Option<&Gate>) -> FakeServer {
    let server = org_server_with(role, projects);
    server.mount(Mock::given(method("PATCH")).and(path("/api/v1/report-projects/p1")).respond_with(ok(json!(null))));
    server.mount(Mock::given(method("DELETE")).and(path("/api/v1/report-projects/p1")).respond_with(ok(json!(null))));
    server.mount(Mock::given(method("POST")).and(path("/api/v1/report-projects/p1/rotate-key")).respond_with(ok(json!({ "ingestKey": "k-rotated" }))));
    let created = ok(json!({ "project": a_project(), "ingestKey": "k-new" }));
    server.mount(Mock::given(method("POST")).and(path("/api/v1/report-projects/")).respond_with(match create_held {
        Some(gate) => gate.hold(created),
        None => created,
    }));
    server
}

/// La ficha dice dónde caen los reportes con el nombre de la lista (no el
/// uuid), y avisa cuando no caen en ninguna parte o la lista es de otro sitio.
///
/// Roturas que atrapa: pintar el uuid; callar que lo que manda se pierde;
/// llamar «ninguna» a una lista que existe pero no es de aquí.
#[gpui_kit::test]
fn an_integration_says_where_its_reports_land(cx: &mut TestAppContext) {
    let mut lost = a_project();
    lost["id"] = json!("p2");
    lost["listId"] = json!(null);
    let mut elsewhere = a_project();
    elsewhere["id"] = json!("p3");
    elsewhere["listId"] = json!("de-otra-org");
    let (_server, window) = open_org_with(integrations_server(json!([a_project(), lost, elsewhere])), cx);
    click(window, "org-tab-integrations", cx);
    wait_until(cx, "salen las fichas", |cx| on_screen(window, "org-project-p1", cx));
    wait_until(cx, "llega el árbol", |cx| label(window, "org-project-list-p1", cx) == "Producto · Carpeta · En carpeta");
    assert_eq!(label(window, "org-project-list-p2", cx), "en ningún sitio: lo que mande se está perdiendo");
    assert_eq!(label(window, "org-project-list-p3", cx), "una lista de otra organización");
    stop_stream(cx);
}

/// Crear entrega la llave una sola vez y se queda a la vista hasta decir que
/// ya se guardó; rotar pregunta nombrándola y entrega otra; abrir y cerrar
/// el formulario no escribe nada, y pausar manda sólo la bandera.
///
/// Roturas que atrapa: la llave que no se enseña o se va sola; rotar sin
/// preguntar o al cancelar; un PATCH sin cambios; pausar con la ficha entera.
#[gpui_kit::test]
fn an_integration_shows_its_key_once_and_changes_only_what_was_asked(cx: &mut TestAppContext) {
    let (server, window) = open_org_with(integrations_server(json!([a_project()])), cx);
    click(window, "org-tab-integrations", cx);
    wait_until(cx, "salen las fichas", |cx| on_screen(window, "org-project-p1", cx));

    click(window, "org-project-new-button", cx);
    wait_until(cx, "sale el campo", |cx| on_screen(window, "org-project-new-name", cx));
    click(window, "org-project-create", cx);
    cx.run_until_parked();
    assert_eq!(count_of(&server, "POST", "/api/v1/report-projects/"), 0, "creó sin nombre");
    type_into(window, "org-project-new-name", "Latinet", cx);
    click(window, "org-project-create", cx);
    wait_until(cx, "la crea", |_| count_of(&server, "POST", "/api/v1/report-projects/") == 1);
    assert_eq!(request_body(&server, "POST", "/api/v1/report-projects/"), json!({ "orgId": "o1", "name": "Latinet" }));
    wait_until(cx, "enseña la llave", |cx| on_screen(window, "org-key", cx));
    assert_eq!(label(window, "org-key", cx), "k-new");
    click(window, "org-key-saved", cx);
    assert!(!on_screen(window, "org-key", cx));

    click(window, "org-project-rotate-p1", cx);
    let (title, _) = cx.pending_prompt().expect("rotó sin preguntar");
    assert_eq!(title, "¿Rotar la llave de boaty?");
    cx.simulate_prompt_answer("Cancelar");
    cx.run_until_parked();
    assert_eq!(count_of(&server, "POST", "/api/v1/report-projects/p1/rotate-key"), 0, "rotó al cancelar");
    click(window, "org-project-rotate-p1", cx);
    cx.simulate_prompt_answer("Rotar");
    wait_until(cx, "enseña la llave nueva", |cx| on_screen(window, "org-key", cx) && label(window, "org-key", cx) == "k-rotated");
    click(window, "org-key-saved", cx);

    click(window, "org-project-edit-p1", cx);
    wait_until(cx, "sale el formulario", |cx| on_screen(window, "org-project-save", cx));
    click(window, "org-project-save", cx);
    cx.run_until_parked();
    assert_eq!(count_of(&server, "PATCH", "/api/v1/report-projects/p1"), 0, "escribió sin cambios");
    assert!(!on_screen(window, "org-project-save", cx));

    click(window, "org-project-pause-p1", cx);
    wait_until(cx, "pausa", |_| count_of(&server, "PATCH", "/api/v1/report-projects/p1") == 1);
    assert_eq!(request_body(&server, "PATCH", "/api/v1/report-projects/p1"), json!({ "isActive": false }));
    stop_stream(cx);
}

/// Quien sólo es miembro ve las integraciones pero no las crea, edita,
/// pausa, borra ni rota.
///
/// Rotura que atrapa: ofrecerle a un miembro cualquiera de esos controles
/// (el servidor se lo negaría, y la pantalla no debe ofrecerlo).
#[gpui_kit::test]
fn a_member_sees_integrations_but_cannot_change_them(cx: &mut TestAppContext) {
    let (_server, window) = open_org_with(integrations_server_as("member", json!([a_project()]), None), cx);
    click(window, "org-tab-integrations", cx);
    wait_until(cx, "sale la ficha", |cx| on_screen(window, "org-project-p1", cx));
    let shown: Vec<&str> = ["org-project-new-button", "org-project-edit-p1", "org-project-pause-p1", "org-project-delete-p1", "org-project-rotate-p1"].into_iter().filter(|id| on_screen(window, id, cx)).collect();
    assert!(shown.is_empty(), "un miembro ve: {shown:?}");
    stop_stream(cx);
}

/// Un formulario abierto no sobrevive a perder el permiso: si te bajan de
/// admin con el de una reunión y el de una integración abiertos, se cierran.
///
/// Roturas que atrapa: el formulario de reunión o el de integración que se
/// quedan abiertos (y guardan, o lo intentan) tras el aviso `org:role`.
#[gpui_kit::test]
fn an_open_form_closes_when_you_stop_being_admin(cx: &mut TestAppContext) {
    let server = FakeServer::start();
    let get = |route: &str| Mock::given(method("GET")).and(path(route.to_string()));
    let mut admin = org("o1", "G Studio");
    admin["role"] = json!("admin");
    let mut viewer = admin.clone();
    viewer["role"] = json!("viewer");
    server.mount(get("/api/v1/organizations/").respond_with(ok(json!([admin]))).up_to_n_times(1));
    server.mount(get("/api/v1/organizations/").respond_with(ok(json!([viewer]))));
    for mock in [
        get("/api/v1/task-spaces/").respond_with(ok(json!([space("a", "Producto")]))),
        get("/api/v1/docs/").respond_with(ok(json!({}))),
        get("/api/v1/tasks/").respond_with(ok(json!([]))),
        get("/api/v1/report-projects/").respond_with(ok(json!([a_project()]))),
        get("/api/v1/organizations/o1/invitations").respond_with(ok(json!([]))),
        get("/api/v1/organizations/o1/members").respond_with(ok(json!([{ "userId": "u1", "username": "ana", "role": "admin" }, { "userId": "u2", "username": "bob", "role": "viewer" }]))),
        get("/api/v1/organizations/o1/meetings/").respond_with(ok(json!([a_meeting()]))),
    ] {
        server.mount(mock);
    }
    let (_server, window) = open_org_with(server, cx);
    click(window, "org-tab-meetings", cx);
    wait_until(cx, "sale la reunión", |cx| on_screen(window, "org-meeting-m1", cx));
    click(window, "org-meeting-edit-m1", cx);
    wait_until(cx, "el formulario de la reunión", |cx| on_screen(window, "org-meeting-form", cx));
    click(window, "org-tab-integrations", cx);
    wait_until(cx, "sale la ficha", |cx| on_screen(window, "org-project-p1", cx));
    click(window, "org-project-edit-p1", cx);
    wait_until(cx, "el formulario de la integración", |cx| on_screen(window, "org-project-save", cx));

    cx.update(|cx| {
        Backend::run(cx, |core| async move {
            core.stream().deliver(cac_core::ServerEvent { event: "org:role".into(), data: json!({ "orgId": "o1", "orgName": "G Studio", "role": "viewer" }).to_string() })
        })
    });
    wait_until(cx, "se cierra el de la integración", |cx| !on_screen(window, "org-project-save", cx));
    click(window, "org-tab-meetings", cx);
    wait_until(cx, "vuelven las reuniones", |cx| on_screen(window, "org-meeting-m1", cx));
    assert!(!on_screen(window, "org-meeting-form", cx), "el formulario de la reunión sigue abierto");
    stop_stream(cx);
}

/// La llave se entrega aunque se cambie de organización mientras se crea, dice
/// de qué proyecto y organización es, y no se va al salir de la pantalla y
/// volver: sólo cuando se dice que ya se guardó.
///
/// Roturas que atrapa: tirar en silencio la llave de lo creado en otra
/// organización; la llave sin su proyecto y su organización; borrarla al
/// reabrir la pantalla sin haberla reconocido.
#[gpui_kit::test]
fn the_key_survives_switching_organization_and_reopening(cx: &mut TestAppContext) {
    let gate = Gate::default();
    let (_server, window) = open_org_with(integrations_server_as("admin", json!([a_project()]), Some(&gate)), cx);
    click(window, "org-tab-integrations", cx);
    wait_until(cx, "salen las fichas", |cx| on_screen(window, "org-project-p1", cx));
    click(window, "org-project-new-button", cx);
    wait_until(cx, "sale el campo", |cx| on_screen(window, "org-project-new-name", cx));
    type_into(window, "org-project-new-name", "Latinet", cx);
    click(window, "org-project-create", cx);
    wait_until(cx, "la petición queda retenida", |_| gate.held() == 1);

    cx.update(|cx| Backend::run(cx, |core| async move { core.switch_org("o2").await; }));
    wait_until(cx, "pasa a la otra", |cx| on_screen(window, "org-page-title", cx) && label(window, "org-page-title", cx) == "Cliente");
    gate.open();
    wait_until(cx, "la llave sale igual", |cx| on_screen(window, "org-key", cx) && label(window, "org-key", cx) == "k-new");
    assert_eq!(label(window, "org-key-owner", cx), "Latinet · G Studio");

    click(window, "rail-comms", cx);
    wait_until(cx, "sale el panel de comunicación", |cx| on_screen(window, "comms-channel-a", cx));
    click(window, "rail-organization", cx);
    wait_until(cx, "vuelve la organización", |cx| on_screen(window, "org-page", cx));
    assert!(on_screen(window, "org-key", cx), "reabrir la pantalla tiró la llave sin reconocer");
    click(window, "org-key-saved", cx);
    assert!(!on_screen(window, "org-key", cx));
    stop_stream(cx);
}

/// Dos clics seguidos sobre la lista de a quién le llega una reunión no se
/// pisan: el segundo se calcula sobre el primero y sólo sale cuando éste
/// vuelve.
///
/// Roturas que atrapa: calcular el segundo sobre la lista vieja (que deshace
/// el primero); mandar los dos a la vez.
#[gpui_kit::test]
fn two_quick_clicks_on_who_a_meeting_reaches_do_not_undo_each_other(cx: &mut TestAppContext) {
    let gate = Gate::default();
    let server = org_server("admin");
    server.mount(Mock::given(method("GET")).and(path("/api/v1/organizations/o1/meetings/")).respond_with(ok(json!([a_meeting()]))));
    server.mount(Mock::given(method("PUT")).and(path("/api/v1/meetings/m1/recipients")).respond_with(gate.hold(ok(json!(null)))));
    let (server, window) = open_org_with(server, cx);
    click(window, "org-tab-meetings", cx);
    wait_until(cx, "sale la reunión", |cx| on_screen(window, "org-meeting-m1", cx));
    click(window, "org-meeting-people-m1", cx);
    wait_until(cx, "salen los miembros", |cx| on_screen(window, "org-meeting-person-m1-u1", cx));

    // Parte de «u2 excluido».
    click(window, "org-meeting-person-m1-u1", cx);
    wait_until(cx, "viaja el primero", |_| gate.held() == 1);
    click(window, "org-meeting-person-m1-u2", cx);
    cx.run_until_parked();
    assert_eq!(count_of(&server, "PUT", "/api/v1/meetings/m1/recipients"), 1, "mandó el segundo sin esperar al primero");

    gate.open();
    wait_until(cx, "sale el segundo", |_| count_of(&server, "PUT", "/api/v1/meetings/m1/recipients") == 2);
    let bodies: Vec<serde_json::Value> = server.requests().iter().filter(|request| request.method.as_str() == "PUT" && request.url.path() == "/api/v1/meetings/m1/recipients").map(|request| serde_json::from_slice(&request.body).unwrap()).collect();
    assert_eq!(bodies, [json!({ "excludedUserIds": ["u2", "u1"] }), json!({ "excludedUserIds": ["u1"] })]);
    stop_stream(cx);
}

/// Dos casillas del mismo repo pulsadas seguidas se guardan juntas: el
/// servidor reemplaza el repo entero, y el segundo cambio sobre el repo viejo
/// habría deshecho el primero.
///
/// Roturas que atrapa: mandar los dos PATCH a la vez; el segundo calculado
/// sobre el repo de antes del primero.
#[gpui_kit::test]
fn two_quick_checkboxes_on_a_repo_are_saved_one_after_the_other(cx: &mut TestAppContext) {
    let gate = Gate::default();
    let linked = |bare: bool, docs: bool| json!({ "id": "r1", "installationId": 5, "repoId": 100, "fullName": "dwit/api", "orgId": "o1", "spaceId": "a", "bareRefs": bare, "showDocs": docs });
    let mut status = github_status(true, json!([]));
    status["repos"] = json!([linked(false, false)]);
    let server = org_server("admin");
    server.mount(Mock::given(method("GET")).and(path("/api/v1/organizations/o1/github/")).respond_with(ok(status)));
    server.mount(Mock::given(method("PATCH")).and(path("/api/v1/organizations/o1/github/repos/r1")).respond_with(gate.hold(ok(linked(true, false)))));
    let (server, window) = open_org_with(server, cx);
    click(window, "org-tab-github", cx);
    wait_until(cx, "sale el repo", |cx| on_screen(window, "org-github-docs-r1", cx));

    click(window, "org-github-bare-r1", cx);
    wait_until(cx, "viaja el primero", |_| gate.held() == 1);
    click(window, "org-github-docs-r1", cx);
    cx.run_until_parked();
    assert_eq!(count_of(&server, "PATCH", "/api/v1/organizations/o1/github/repos/r1"), 1, "mandó el segundo sin esperar al primero");

    gate.open();
    wait_until(cx, "sale el segundo", |_| count_of(&server, "PATCH", "/api/v1/organizations/o1/github/repos/r1") == 2);
    let bodies: Vec<serde_json::Value> = server.requests().iter().filter(|request| request.method.as_str() == "PATCH").map(|request| serde_json::from_slice(&request.body).unwrap()).collect();
    assert_eq!(bodies, [json!({ "spaceId": "a", "bareRefs": true, "showDocs": false }), json!({ "spaceId": "a", "bareRefs": true, "showDocs": true })]);
    stop_stream(cx);
}

const BASECAMP: &str = "/api/v1/organizations/o1/basecamp";

fn basecamp_status(configured: bool, connected: bool, projects: serde_json::Value) -> serde_json::Value {
    if !connected {
        return json!({ "configured": configured, "connected": false, "projects": [], "unmatched": 0 });
    }
    json!({ "configured": configured, "connected": true, "accountId": 99, "accountName": "DWIT", "identityName": "Ana Ruiz", "projects": projects, "unmatched": 1 })
}

/// Una organización con Basecamp: su estado, los proyectos de la cuenta y su
/// gente. Los PUT y los DELETE se montan en cada prueba, con lo que contestan.
fn basecamp_server(role: &str, status: serde_json::Value, projects: serde_json::Value, people: serde_json::Value) -> FakeServer {
    let server = org_server(role);
    server.mount(Mock::given(method("GET")).and(path(BASECAMP)).respond_with(ok(status)));
    server.mount(Mock::given(method("GET")).and(path(format!("{BASECAMP}/projects"))).respond_with(ok(projects)));
    server.mount(Mock::given(method("GET")).and(path(format!("{BASECAMP}/people"))).respond_with(ok(people)));
    server
}

/// Sale de la ventana y vuelve a ella, como quien va al navegador a
/// autorizar y regresa.
fn come_back_to_the_window(window: AnyWindowHandle, cx: &mut TestAppContext) {
    gpui_kit::VisualTestContext::from_window(window.into(), cx).deactivate_window();
    cx.run_until_parked();
    cx.update_window(window, |_, window, _| window.activate_window()).unwrap();
}

/// Sin las credenciales de 37signals en el servidor se dice, y no queda
/// ningún botón que no lleve a nada.
///
/// Rotura que atrapa: ofrecer conectar (o desconectar) con Basecamp sin
/// configurar en el servidor.
#[gpui_kit::test]
fn without_basecamp_credentials_the_tab_says_so_and_offers_nothing(cx: &mut TestAppContext) {
    let (_server, window) = open_org_with(basecamp_server("admin", basecamp_status(false, false, json!([])), json!([]), json!([])), cx);
    click(window, "org-tab-basecamp", cx);
    wait_until(cx, "lo dice", |cx| on_screen(window, "org-basecamp-off", cx));
    assert!(!on_screen(window, "org-basecamp-connect", cx) && !on_screen(window, "org-basecamp-disconnect", cx));
    stop_stream(cx);
}

/// Sólo quien administra ve la pestaña de Basecamp.
///
/// Rotura que atrapa: enseñarle la pestaña (con la gente y los proyectos de
/// la cuenta) a un miembro; que el admin no la vea.
#[gpui_kit::test]
fn only_an_admin_sees_the_basecamp_tab(cx: &mut TestAppContext) {
    let (server, window) = open_org_with(basecamp_server("member", basecamp_status(true, false, json!([])), json!([]), json!([])), cx);
    assert!(on_screen(window, "org-tab-github", cx));
    assert!(!on_screen(window, "org-tab-basecamp", cx), "un miembro ve la pestaña de Basecamp");
    assert_eq!(count_of(&server, "GET", BASECAMP), 0, "pidió Basecamp para quien no administra");
    stop_stream(cx);

    let (_server, window) = open_org_with(basecamp_server("admin", basecamp_status(true, false, json!([])), json!([]), json!([])), cx);
    assert!(on_screen(window, "org-tab-basecamp", cx), "un admin no ve la pestaña de Basecamp");
    stop_stream(cx);
}

/// Conectar abre en el navegador la dirección del servidor y, al volver a la
/// ventana (y sólo entonces), la pantalla vuelve a leer y enseña la cuenta
/// conectada con sus proyectos.
///
/// Roturas que atrapa: conectar sin pedir la dirección o sin abrirla; la
/// pantalla que sigue diciendo «sin conectar» con la cuenta ya conectada
/// (no volver a leer al volver); volver a leer en cada vuelta a la ventana,
/// con o sin haber ido a autorizar.
#[gpui_kit::test]
fn connecting_opens_the_browser_and_coming_back_shows_the_real_state(cx: &mut TestAppContext) {
    let server = org_server("admin");
    server.mount(Mock::given(method("GET")).and(path(BASECAMP)).respond_with(ok(basecamp_status(true, false, json!([])))).up_to_n_times(1));
    server.mount(Mock::given(method("GET")).and(path(BASECAMP)).respond_with(ok(basecamp_status(true, true, json!([])))));
    server.mount(Mock::given(method("GET")).and(path(format!("{BASECAMP}/projects"))).respond_with(ok(json!([{ "id": 7, "name": "Sitio", "appUrl": "https://3.basecamp.com/99/projects/7" }]))));
    server.mount(Mock::given(method("GET")).and(path(format!("{BASECAMP}/people"))).respond_with(ok(json!([]))));
    server.mount(Mock::given(method("POST")).and(path(format!("{BASECAMP}/connect"))).respond_with(ok(json!({ "url": "https://launchpad.37signals.com/authorization/new?state=s" }))));
    let (server, window) = open_org_with(server, cx);
    click(window, "org-tab-basecamp", cx);
    wait_until(cx, "sale sin conectar", |cx| on_screen(window, "org-basecamp-connect", cx));
    assert!(!on_screen(window, "org-basecamp-disconnect", cx));

    // Ir y volver sin haber pedido autorizar no vuelve a leer.
    come_back_to_the_window(window, cx);
    cx.run_until_parked();
    assert_eq!(count_of(&server, "GET", BASECAMP), 1, "volvió a leer sin haber ido a autorizar");

    click(window, "org-basecamp-connect", cx);
    wait_until(cx, "se abre fuera", |cx| cx.opened_url().is_some());
    assert_eq!(cx.opened_url().as_deref(), Some("https://launchpad.37signals.com/authorization/new?state=s"));
    assert_eq!(request_body(&server, "POST", &format!("{BASECAMP}/connect")), json!({}));
    assert_eq!(count_of(&server, "GET", BASECAMP), 1, "leyó antes de volver");
    assert!(on_screen(window, "org-basecamp-connect", cx));

    come_back_to_the_window(window, cx);
    wait_until(cx, "enseña la cuenta conectada", |cx| on_screen(window, "org-basecamp-disconnect", cx));
    assert!(label(window, "org-basecamp-line", cx).contains("DWIT"), "{}", label(window, "org-basecamp-line", cx));
    assert!(!on_screen(window, "org-basecamp-connect", cx), "sigue ofreciendo conectar con la cuenta conectada");
    wait_until(cx, "salen sus proyectos", |cx| on_screen(window, "org-basecamp-project-7", cx));
    stop_stream(cx);
}

/// Un servidor que rechaza conectar se dice con su motivo, y no se abre nada.
///
/// Roturas que atrapa: abrir el navegador con el error; callar el motivo
/// (decir «falló» a secas o nada).
#[gpui_kit::test]
fn a_refused_connection_says_why_and_opens_nothing(cx: &mut TestAppContext) {
    let server = basecamp_server("admin", basecamp_status(true, false, json!([])), json!([]), json!([]));
    server.mount(Mock::given(method("POST")).and(path(format!("{BASECAMP}/connect"))).respond_with(wiremock::ResponseTemplate::new(503).set_body_json(json!({ "success": false, "error": "basecamp-off", "message": "No" }))));
    let (_server, window) = open_org_with(server, cx);
    click(window, "org-tab-basecamp", cx);
    wait_until(cx, "sale conectar", |cx| on_screen(window, "org-basecamp-connect", cx));
    click(window, "org-basecamp-connect", cx);
    wait_until(cx, "lo dice", |cx| on_screen(window, "org-notice", cx));
    assert_eq!(label(window, "org-notice", cx), "Este servidor de cac aún no tiene Basecamp configurado.");
    assert!(cx.opened_url().is_none(), "abrió el navegador con el servidor diciendo que no");
    stop_stream(cx);
}

/// Enlazar un proyecto manda sólo el espacio elegido, al proyecto de esa
/// fila, y dice lo que contestó el servidor (un webhook que no se dio de alta
/// es un problema); dejarlo «sin enlazar» lo quita y no vuelve a enlazar.
///
/// Roturas que atrapa: el cuerpo sin el espacio o con otro campo; el
/// proyecto equivocado en la ruta; un webhook sin dar de alta dicho como
/// éxito; quitar con PUT o no quitar; enlazar al elegir lo mismo que ya está.
#[gpui_kit::test]
fn linking_a_project_sends_its_space_and_unlinking_removes_it(cx: &mut TestAppContext) {
    let projects = json!([
        { "id": 7, "name": "Sitio", "appUrl": "https://x/7" },
        { "id": 8, "name": "App", "appUrl": "https://x/8", "spaceId": "a" },
    ]);
    let status = basecamp_status(true, true, json!([{ "id": "l8", "spaceId": "a", "projectId": 8, "name": "App", "webhookId": 55 }]));
    let server = basecamp_server("admin", status, projects, json!([]));
    server.mount(Mock::given(method("PUT")).and(path(format!("{BASECAMP}/projects/7"))).respond_with(ok(json!({ "id": "l7", "spaceId": "a", "projectId": 7, "name": "Sitio", "webhookId": 0 }))));
    server.mount(Mock::given(method("DELETE")).and(path(format!("{BASECAMP}/projects/8"))).respond_with(wiremock::ResponseTemplate::new(204)));
    let (server, window) = open_org_with(server, cx);
    click(window, "org-tab-basecamp", cx);
    wait_until(cx, "salen los proyectos", |cx| on_screen(window, "org-basecamp-space-7", cx));
    assert!(on_screen(window, "org-basecamp-hook-8", cx) && !on_screen(window, "org-basecamp-hook-7", cx), "el webhook se dice sólo del enlazado");

    click(window, "org-basecamp-space-7", cx);
    wait_until(cx, "se abre el menú", |cx| on_screen(window, "org-basecamp-space-7-a", cx));
    click(window, "org-basecamp-space-7-a", cx);
    wait_until(cx, "lo enlaza", |_| count_of(&server, "PUT", &format!("{BASECAMP}/projects/7")) == 1);
    assert_eq!(request_body(&server, "PUT", &format!("{BASECAMP}/projects/7")), json!({ "spaceId": "a" }));
    wait_until(cx, "lo dice como problema", |cx| on_screen(window, "org-notice", cx));
    let said = label(window, "org-notice", cx);
    assert!(said.contains("Sitio") && said.contains("Producto") && said.contains("webhook no se dio de alta"), "{said}");

    // Elegir el mismo espacio que ya tiene no manda nada.
    click(window, "org-basecamp-space-8", cx);
    wait_until(cx, "se abre el menú", |cx| on_screen(window, "org-basecamp-space-8-a", cx));
    click(window, "org-basecamp-space-8-a", cx);
    cx.run_until_parked();
    assert_eq!(count_of(&server, "PUT", &format!("{BASECAMP}/projects/8")), 0, "enlazó el que ya estaba enlazado");

    click(window, "org-basecamp-space-8", cx);
    wait_until(cx, "se abre el menú", |cx| on_screen(window, "org-basecamp-space-8-", cx));
    click(window, "org-basecamp-space-8-", cx);
    wait_until(cx, "lo quita", |_| count_of(&server, "DELETE", &format!("{BASECAMP}/projects/8")) == 1);
    assert_eq!(count_of(&server, "PUT", &format!("{BASECAMP}/projects/8")), 0, "quitar volvió a enlazar");
    stop_stream(cx);
}

/// Una persona que no casó se asigna a un miembro buscado por su nombre; las
/// ya asignadas no salen.
///
/// Roturas que atrapa: listar a quien ya tiene usuario; el cuerpo sin el
/// usuario elegido o a otra persona; el buscador que no filtra (o que busca
/// por el usuario de acceso en vez del nombre que se enseña); asignar sin
/// elegir miembro.
#[gpui_kit::test]
fn an_unmatched_person_is_assigned_to_a_member_found_by_name(cx: &mut TestAppContext) {
    let people = json!([
        { "id": "a", "personId": 31, "name": "Bob B", "email": "bobb@acme.io", "client": false, "userId": "" },
        { "id": "b", "personId": 32, "name": "Casada", "email": "ana@x.com", "client": false, "userId": "u1", "matchedBy": "email" },
    ]);
    let server = basecamp_server("admin", basecamp_status(true, true, json!([])), json!([]), people);
    server.mount(Mock::given(method("PUT")).and(path(format!("{BASECAMP}/people/31"))).respond_with(ok(json!({ "personId": 31, "name": "Bob B", "userId": "u1", "matchedBy": "manual" }))));
    let (server, window) = open_org_with(server, cx);
    click(window, "org-tab-basecamp", cx);
    wait_until(cx, "sale la persona", |cx| on_screen(window, "org-basecamp-person-31", cx));
    assert!(!on_screen(window, "org-basecamp-person-32", cx), "listó a una persona ya asignada");

    click(window, "org-basecamp-assign-open-31", cx);
    wait_until(cx, "salen los miembros", |cx| on_screen(window, "org-basecamp-assign-31-u1", cx) && on_screen(window, "org-basecamp-assign-31-u2", cx));
    type_into(window, "org-basecamp-assign-query-31", "ruiz", cx);
    wait_until(cx, "filtra por el nombre", |cx| !on_screen(window, "org-basecamp-assign-31-u2", cx));
    assert!(on_screen(window, "org-basecamp-assign-31-u1", cx));
    assert_eq!(count_of(&server, "PUT", &format!("{BASECAMP}/people/31")), 0, "asignó sin elegir");

    click(window, "org-basecamp-assign-31-u1", cx);
    wait_until(cx, "la asigna", |_| count_of(&server, "PUT", &format!("{BASECAMP}/people/31")) == 1);
    assert_eq!(request_body(&server, "PUT", &format!("{BASECAMP}/people/31")), json!({ "userId": "u1" }));
    wait_until(cx, "lo dice", |cx| on_screen(window, "org-notice", cx));
    assert!(label(window, "org-notice", cx).contains("Ana Ruiz"), "{}", label(window, "org-notice", cx));
    stop_stream(cx);
}

/// Cuando el servidor no puede leer los proyectos o la gente, cada lista lo
/// dice con su motivo y no tapa a la otra; y sin nadie por asignar se dice.
///
/// Roturas que atrapa: una lista que falla y deja a la otra vacía o a medio
/// pintar; un error mudo (la lista vacía en vez del motivo); la gente sin
/// asignar que no dice que no queda nadie.
#[gpui_kit::test]
fn a_list_that_fails_says_why_and_does_not_hide_the_other(cx: &mut TestAppContext) {
    let server = org_server("admin");
    server.mount(Mock::given(method("GET")).and(path(BASECAMP)).respond_with(ok(basecamp_status(true, true, json!([])))));
    server.mount(Mock::given(method("GET")).and(path(format!("{BASECAMP}/projects"))).respond_with(wiremock::ResponseTemplate::new(502).set_body_json(json!({ "success": false, "error": "basecamp-unreachable", "message": "No" }))));
    server.mount(Mock::given(method("GET")).and(path(format!("{BASECAMP}/people"))).respond_with(ok(json!([{ "id": "b", "personId": 32, "name": "Casada", "email": "a@x.com", "userId": "u1" }]))));
    let (_server, window) = open_org_with(server, cx);
    click(window, "org-tab-basecamp", cx);
    wait_until(cx, "sale el error de los proyectos", |cx| on_screen(window, "org-basecamp-projects-error", cx));
    wait_until(cx, "dice que nadie falta", |cx| on_screen(window, "org-basecamp-people-none", cx));
    assert!(!on_screen(window, "org-basecamp-people-error", cx));
    stop_stream(cx);
}

/// Desconectar pregunta antes: cancelar no toca nada y aceptar quita la
/// conexión.
///
/// Roturas que atrapa: desconectar sin preguntar o al cancelar; no mandar el
/// DELETE al aceptar.
#[gpui_kit::test]
fn disconnecting_asks_first(cx: &mut TestAppContext) {
    let server = basecamp_server("admin", basecamp_status(true, true, json!([])), json!([]), json!([]));
    server.mount(Mock::given(method("DELETE")).and(path(BASECAMP)).respond_with(wiremock::ResponseTemplate::new(204)));
    let (server, window) = open_org_with(server, cx);
    click(window, "org-tab-basecamp", cx);
    wait_until(cx, "sale desconectar", |cx| on_screen(window, "org-basecamp-disconnect", cx));
    click(window, "org-basecamp-disconnect", cx);
    let (title, _) = cx.pending_prompt().expect("desconectó sin preguntar");
    assert!(title.contains("Basecamp"), "{title}");
    cx.simulate_prompt_answer("Cancelar");
    cx.run_until_parked();
    assert_eq!(count_of(&server, "DELETE", BASECAMP), 0, "desconectó al cancelar");
    click(window, "org-basecamp-disconnect", cx);
    cx.simulate_prompt_answer("Desconectar");
    wait_until(cx, "desconecta", |_| count_of(&server, "DELETE", BASECAMP) == 1);
    stop_stream(cx);
}

/// Lo mismo al revés: la gente que no se pudo leer lo dice con su motivo y
/// los proyectos se siguen viendo.
///
/// Roturas que atrapa: la lista de gente que falla y se pinta como «todos
/// casados» (un error mudo); que el fallo de una tape los proyectos.
#[gpui_kit::test]
fn people_that_fail_to_load_say_why_and_the_projects_stay(cx: &mut TestAppContext) {
    let server = org_server("admin");
    server.mount(Mock::given(method("GET")).and(path(BASECAMP)).respond_with(ok(basecamp_status(true, true, json!([])))));
    server.mount(Mock::given(method("GET")).and(path(format!("{BASECAMP}/projects"))).respond_with(ok(json!([{ "id": 7, "name": "Sitio", "appUrl": "https://x/7" }]))));
    server.mount(Mock::given(method("GET")).and(path(format!("{BASECAMP}/people"))).respond_with(wiremock::ResponseTemplate::new(502).set_body_json(json!({ "success": false, "error": "basecamp-unreachable", "message": "No" }))));
    let (_server, window) = open_org_with(server, cx);
    click(window, "org-tab-basecamp", cx);
    wait_until(cx, "sale el error de la gente", |cx| on_screen(window, "org-basecamp-people-error", cx));
    assert!(on_screen(window, "org-basecamp-project-7", cx) && !on_screen(window, "org-basecamp-people-none", cx));
    assert!(!on_screen(window, "org-basecamp-projects-error", cx));
    stop_stream(cx);
}

/// Un estado que no se pudo leer es un fallo, no «no configurado»: se dice
/// que no se pudo, no hay botón de conectar, y reintentar vuelve a pedirlo.
///
/// Roturas que atrapa: pintar el estado vacío por defecto («este servidor
/// aún no tiene Basecamp configurado») cuando el GET falla; ofrecer conectar
/// sobre un estado desconocido; una pantalla de fallo sin cómo reintentar;
/// que reintentar no vuelva a pedir el estado.
#[gpui_kit::test]
fn a_status_that_fails_to_load_is_a_failure_and_can_be_retried(cx: &mut TestAppContext) {
    let server = org_server("admin");
    server.mount(Mock::given(method("GET")).and(path(BASECAMP)).respond_with(wiremock::ResponseTemplate::new(502).set_body_json(json!({ "success": false, "error": "basecamp-unreachable", "message": "No" }))).up_to_n_times(1));
    server.mount(Mock::given(method("GET")).and(path(BASECAMP)).respond_with(ok(basecamp_status(true, false, json!([])))));
    let (server, window) = open_org_with(server, cx);
    click(window, "org-tab-basecamp", cx);
    wait_until(cx, "dice que no se pudo", |cx| on_screen(window, "org-basecamp-load-failed", cx));
    assert!(!on_screen(window, "org-basecamp-off", cx), "dice «no configurado» cuando no pudo leer");
    assert!(!on_screen(window, "org-basecamp-connect", cx) && !on_screen(window, "org-basecamp-disconnect", cx), "ofrece conectar sin saber el estado");
    assert_eq!(count_of(&server, "GET", BASECAMP), 1, "se quedó pidiéndolo en bucle");

    click(window, "org-basecamp-retry", cx);
    wait_until(cx, "sale conectar", |cx| on_screen(window, "org-basecamp-connect", cx));
    assert_eq!(count_of(&server, "GET", BASECAMP), 2, "reintentar no volvió a pedir el estado");
    assert!(!on_screen(window, "org-basecamp-load-failed", cx));
    stop_stream(cx);
}

/// Con la renovación fallida se ofrece conectar de nuevo, sin desconectar:
/// pide la URL igual que conectar y no manda ningún DELETE (que borraría los
/// proyectos enlazados).
///
/// Roturas que atrapa: no ofrecer conectar con la renovación fallida; que
/// reconectar pase por desconectar; el texto que manda a desconectar.
#[gpui_kit::test]
fn a_failed_renewal_connects_again_without_disconnecting(cx: &mut TestAppContext) {
    let mut status = basecamp_status(true, true, json!([]));
    status["refreshFailedAt"] = json!("2026-11-26T10:00:00Z");
    let server = basecamp_server("admin", status, json!([]), json!([]));
    server.mount(Mock::given(method("POST")).and(path(format!("{BASECAMP}/connect"))).respond_with(ok(json!({ "url": "https://launchpad.37signals.com/authorization/new?state=s" }))));
    let (server, window) = open_org_with(server, cx);
    click(window, "org-tab-basecamp", cx);
    wait_until(cx, "sale conectar de nuevo", |cx| on_screen(window, "org-basecamp-connect", cx));
    assert!(!label(window, "org-basecamp-reconnect", cx).to_lowercase().contains("desconecta"), "{}", label(window, "org-basecamp-reconnect", cx));
    click(window, "org-basecamp-connect", cx);
    wait_until(cx, "pide la URL", |_| count_of(&server, "POST", &format!("{BASECAMP}/connect")) == 1);
    assert_eq!(count_of(&server, "DELETE", BASECAMP), 0, "reconectar desconectó");
    stop_stream(cx);
}

const SHARES: &str = "/api/v1/organizations/o1/doc-shares";

fn a_share(id: &str, title: &str, space: &str, space_name: &str) -> serde_json::Value {
    json!({
        "id": id, "pageId": format!("p-{id}"), "pageTitle": title, "docKind": "list", "ownerId": "l1", "ownerName": "Sitio",
        "spaceId": space, "spaceName": space_name, "expiresAt": "2026-12-28T15:00:00Z", "createdBy": "u1", "createdByName": "Ana Ruiz",
        "mode": "read", "responseCount": 0, "link": format!("{id}.firma"),
    })
}

fn shares_server(role: &str) -> FakeServer {
    let server = org_server(role);
    server.mount(Mock::given(method("GET")).and(path(SHARES)).respond_with(ok(json!([
        a_share("s1", "Guía de Demo", "a", "Demo"),
        a_share("s2", "Propuesta SEO", "b", "Doctor Demo"),
        a_share("s3", "Otra guía", "a", "Demo"),
    ]))));
    server.mount(Mock::given(method("DELETE")).and(path("/api/v1/doc-shares/s1")).respond_with(ok(json!(null))));
    server
}

/// La pestaña lista los enlaces vivos con su página, su espacio y quién lo
/// creó; los chips de espacio dejan sólo los de ese espacio; copiar pone en
/// el portapapeles la URL de la web con el token detrás del `#`; un miembro
/// que no administra también la ve.
///
/// Roturas que atrapa: la pestaña escondida a un miembro; un enlace que sale
/// sin su espacio o sin quién lo creó; el filtro que no filtra (o que deja
/// los de otro espacio); copiar el token a secas o con otra ruta que
/// `/app/shared#`.
#[gpui_kit::test]
fn the_shared_links_tab_lists_filters_by_space_and_copies_the_web_link(cx: &mut TestAppContext) {
    let (server, window) = open_org_with(shares_server("member"), cx);
    click(window, "org-tab-shares", cx);
    wait_until(cx, "salen los enlaces", |cx| on_screen(window, "org-share-s1", cx));
    assert_eq!(label(window, "org-share-page-s1", cx), "Guía de Demo");
    assert_eq!(label(window, "org-share-place-s1", cx), "Demo · Sitio");
    assert!(label(window, "org-share-line-s1", cx).contains("Ana Ruiz"), "{}", label(window, "org-share-line-s1", cx));
    assert_eq!(label(window, "org-share-mode-s1", cx), "Leer · Respuestas: 0");

    click(window, "org-shares-space-b", cx);
    cx.run_until_parked();
    assert!(on_screen(window, "org-share-s2", cx));
    assert!(!on_screen(window, "org-share-s1", cx) && !on_screen(window, "org-share-s3", cx), "dejó pasar otro espacio");
    click(window, "org-shares-space-all", cx);
    cx.run_until_parked();
    assert!(on_screen(window, "org-share-s1", cx) && on_screen(window, "org-share-s2", cx));

    click(window, "org-share-copy-s2", cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default();
    assert_eq!(copied, format!("http://127.0.0.1:{}/app/shared#s2.firma", server.port()));
    stop_stream(cx);
}

/// Revocar pregunta nombrando la página y no toca al servidor sin el sí;
/// con el sí manda el DELETE de ese enlace y vuelve a leer la lista.
///
/// Roturas que atrapa: revocar sin preguntar o al cancelar; el diálogo que no
/// dice qué página; revocar otro enlace; no releer la lista después.
#[gpui_kit::test]
fn revoking_a_shared_link_asks_first_and_then_reloads(cx: &mut TestAppContext) {
    let (server, window) = open_org_with(shares_server("admin"), cx);
    click(window, "org-tab-shares", cx);
    wait_until(cx, "salen los enlaces", |cx| on_screen(window, "org-share-s1", cx));

    click(window, "org-share-revoke-s1", cx);
    let (title, _) = cx.pending_prompt().expect("revocó sin preguntar");
    assert_eq!(title, "¿Revocar el enlace a Guía de Demo?");
    cx.simulate_prompt_answer("Cancelar");
    cx.run_until_parked();
    assert_eq!(count_of(&server, "DELETE", "/api/v1/doc-shares/s1"), 0, "revocó al cancelar");

    let reads = server.hits(SHARES);
    click(window, "org-share-revoke-s1", cx);
    cx.simulate_prompt_answer("Revocar enlace");
    wait_until(cx, "revoca y relee", |_| count_of(&server, "DELETE", "/api/v1/doc-shares/s1") == 1 && server.hits(SHARES) > reads);
    stop_stream(cx);
}

/// «Editar nombres» de un enlace de responder cambia su lista con un PATCH
/// al mismo enlace —ni crea otro ni revoca—, con la lista entera: sin el
/// nombre quitado, con el añadido y con lo que se tecleó sin pulsar
/// «Añadir». Un enlace de leer no lo ofrece, y cancelar no escribe nada
/// (command-and-control-619).
///
/// Roturas que atrapa: el botón en un enlace de leer; guardar con un POST
/// (un enlace nuevo) o con un DELETE; mandar sólo el nombre nuevo en vez de
/// la lista; perder lo tecleado sin «Añadir»; que cancelar guarde; que el
/// editor siga abierto tras guardar.
#[gpui_kit::test]
fn editing_the_names_of_a_link_patches_the_same_link_with_the_whole_list(cx: &mut TestAppContext) {
    let server = org_server("member");
    let mut respond = a_share("s4", "Propuesta", "a", "Demo");
    respond["mode"] = json!("respond");
    respond["roster"] = json!(["Ana", "Luis"]);
    server.mount(Mock::given(method("GET")).and(path(SHARES)).respond_with(ok(json!([a_share("s1", "Guía de Demo", "a", "Demo"), respond]))));
    let mut saved = a_share("s4", "Propuesta", "a", "Demo");
    saved["mode"] = json!("respond");
    saved["roster"] = json!(["Luis", "Emmanuel", "Bea"]);
    server.mount(Mock::given(method("PATCH")).and(path("/api/v1/doc-shares/s4")).respond_with(ok(saved)));
    let (server, window) = open_org_with(server, cx);
    click(window, "org-tab-shares", cx);
    wait_until(cx, "salen los enlaces", |cx| on_screen(window, "org-share-s4", cx));
    assert!(!on_screen(window, "org-share-names-s1", cx), "un enlace de leer ofrece editar nombres");

    click(window, "org-share-names-s4", cx);
    wait_until(cx, "se abre el editor", |cx| on_screen(window, "roster-edit-s4", cx));
    click(window, "roster-edit-cancel", cx);
    cx.run_until_parked();
    assert!(!on_screen(window, "roster-edit-s4", cx), "cancelar no cerró");

    click(window, "org-share-names-s4", cx);
    wait_until(cx, "se abre otra vez", |cx| on_screen(window, "roster-edit-s4", cx));
    click(window, "roster-edit-name-0", cx);
    type_into(window, "roster-edit-input", "Emmanuel", cx);
    click(window, "roster-edit-add", cx);
    type_into(window, "roster-edit-input", "Bea", cx);
    click(window, "roster-edit-save", cx);
    wait_until(cx, "guarda y cierra", |cx| count_of(&server, "PATCH", "/api/v1/doc-shares/s4") == 1 && !on_screen(window, "roster-edit-s4", cx));

    let sent: Vec<serde_json::Value> = server
        .requests()
        .iter()
        .filter(|request| request.method.as_str() == "PATCH" && request.url.path() == "/api/v1/doc-shares/s4")
        .map(|request| serde_json::from_slice(&request.body).unwrap())
        .collect();
    assert_eq!(sent, [json!({ "roster": ["Luis", "Emmanuel", "Bea"] })]);
    let shares_written = server.requests().iter().filter(|request| request.url.path().contains("share") && matches!(request.method.as_str(), "POST" | "DELETE")).count();
    assert_eq!(shares_written, 0, "creó o revocó un enlace");
    stop_stream(cx);
}

/// «Editar nombres» sólo sale a quien el servidor deja: el creador del
/// enlace que aún escribe, y un admin en cualquiera; un miembro ante el
/// enlace de otro no lo ve (command-and-control-619).
///
/// Roturas que atrapa: ofrecerlo a cualquier miembro (el servidor contesta
/// 403 y el botón no dice nada); escondérselo al creador o a un admin.
#[gpui_kit::test]
fn edit_names_is_offered_only_to_whoever_the_server_lets(cx: &mut TestAppContext) {
    for (role, mine, theirs) in [("member", true, false), ("admin", true, true)] {
        let server = org_server(role);
        let (mut own, mut other) = (a_share("s4", "Propuesta", "a", "Demo"), a_share("s5", "Otra", "a", "Demo"));
        for (share, creator) in [(&mut own, "u1"), (&mut other, "u2")] {
            share["mode"] = json!("respond");
            share["createdBy"] = json!(creator);
        }
        server.mount(Mock::given(method("GET")).and(path(SHARES)).respond_with(ok(json!([own, other]))));
        let (_server, window) = open_org_with(server, cx);
        click(window, "org-tab-shares", cx);
        wait_until(cx, "salen los enlaces", |cx| on_screen(window, "org-share-s5", cx));
        assert_eq!(on_screen(window, "org-share-names-s4", cx), mine, "{role}: su propio enlace");
        assert_eq!(on_screen(window, "org-share-names-s5", cx), theirs, "{role}: el enlace de otro");
        stop_stream(cx);
    }
}

/// La pestaña «Mapa de autoridad» lista las reglas con su clase y su fuente,
/// dice en qué modo está la organización, la ve un miembro y no tiene nada
/// que escriba.
///
/// Roturas que atrapa: la pestaña escondida a un miembro; una regla sin su
/// clase o sin su fuente; el modo sin decir (alguien creería que ya filtra);
/// que pida el mapa de otra organización.
#[gpui_kit::test]
fn the_authority_tab_lists_the_rules_with_class_and_source_and_says_the_mode(cx: &mut TestAppContext) {
    let server = org_server("member");
    server.mount(Mock::given(method("GET")).and(path("/api/v1/authority/mode")).respond_with(ok(json!({ "mode": "shadow" }))));
    server.mount(Mock::given(method("GET")).and(path("/api/v1/authority/rules")).respond_with(ok(json!([
        { "id": "r1", "action": "message.tcg", "surface": "tcg:*", "class": 4, "locked": true, "promotable": true, "ownerKind": "users", "fallbackAfterMinutes": 240, "source": "R-739" },
        { "id": "r2", "action": "sandbox.run", "surface": "*", "class": 1, "ownerKind": "none", "source": "reversible" }
    ]))));
    server.mount(Mock::given(method("GET")).and(path("/api/v1/actions")).respond_with(ok(json!([]))));
    let (server, window) = open_org_with(server, cx);
    click(window, "org-tab-authority", cx);
    wait_until(cx, "salen las reglas", |cx| on_screen(window, "org-authority-rule-r1", cx));
    assert_eq!(label(window, "org-authority-action-r1", cx), "message.tcg");
    assert_eq!(label(window, "org-authority-class-r1", cx), "4 · Aprobación humana");
    assert_eq!(label(window, "org-authority-class-r2", cx), "1 · Actúa solo");
    assert!(label(window, "org-authority-mode", cx).starts_with("En sombra"), "{}", label(window, "org-authority-mode", cx));
    assert!(server.requests().iter().any(|request| request.url.path() == "/api/v1/authority/rules" && request.url.query().unwrap_or_default().contains("orgId=o1")));
    stop_stream(cx);
}

fn authority_server(role: &str) -> FakeServer {
    let server = org_server(role);
    server.mount(Mock::given(method("GET")).and(path("/api/v1/authority/mode")).respond_with(ok(json!({ "mode": "shadow" }))));
    server.mount(Mock::given(method("GET")).and(path("/api/v1/authority/rules")).respond_with(ok(json!([
        { "id": "r1", "action": "message.team", "surface": "team:*", "class": 3, "locked": false, "promotable": true, "ownerKind": "users", "ownerUserIds": ["u2"], "fallbackAfterMinutes": 60, "source": "una fuente" },
        { "id": "r2", "action": "deploy.prod", "surface": "*", "class": 4, "locked": true, "ownerKind": "none", "source": "fija" }
    ]))));
    server.mount(Mock::given(method("GET")).and(path("/api/v1/actions")).respond_with(ok(json!([]))));
    server
}

fn rule_reads(server: &FakeServer) -> usize {
    server.requests().iter().filter(|request| request.method.as_str() == "GET" && request.url.path() == "/api/v1/authority/rules").count()
}

fn rule_writes(server: &FakeServer) -> Vec<serde_json::Value> {
    server.requests().iter().filter(|request| request.method.as_str() == "POST" && request.url.path() == "/api/v1/authority/rules").map(|request| serde_json::from_slice(&request.body).unwrap()).collect()
}

/// «Cambiar regla» es de quien administra: un miembro no tiene el botón, un
/// admin sí, y la regla fija sale apagada con su motivo a la vista.
///
/// Roturas que atrapa: el botón a un miembro; el botón que falta a un admin;
/// una regla fija con el botón vivo; la fija apagada sin decir por qué; que
/// apagada igual abra el diálogo.
#[gpui_kit::test]
fn changing_a_rule_is_offered_only_to_an_admin_and_a_locked_rule_says_why_it_is_off(cx: &mut TestAppContext) {
    let (_, window) = open_org_with(authority_server("member"), cx);
    click(window, "org-tab-authority", cx);
    wait_until(cx, "salen las reglas", |cx| on_screen(window, "org-authority-rule-r1", cx));
    assert!(!on_screen(window, "org-authority-change-r1", cx), "un miembro tiene el botón");
    assert!(!on_screen(window, "org-authority-change-r2", cx));
    stop_stream(cx);

    let (_, window) = open_org_with(authority_server("admin"), cx);
    click(window, "org-tab-authority", cx);
    wait_until(cx, "salen las reglas", |cx| on_screen(window, "org-authority-rule-r1", cx));
    assert!(on_screen(window, "org-authority-change-r1", cx), "el admin no tiene el botón");
    assert!(!on_screen(window, "org-authority-locked-why-r1", cx));
    assert_eq!(label(window, "org-authority-locked-why-r2", cx), "Fija: no se baja ni se suelta.");
    click(window, "org-authority-change-r2", cx);
    cx.run_until_parked();
    assert!(!on_screen(window, "org-authority-dialog", cx), "la fija abrió el diálogo");
    stop_stream(cx);
}

/// Cambiar una regla enseña la de hoy junto a la nueva, pide el porqué, y lo
/// que se manda lleva `supersedes`, el porqué y lo demás de la regla.
///
/// Roturas que atrapa: guardar sin porqué; perder `supersedes`; mandar la
/// clase de antes; soltar los dueños o el relevo; el diálogo que no enseña
/// qué cambia; que guardar no relea el mapa.
#[gpui_kit::test]
fn a_changed_rule_replaces_the_old_one_with_its_why(cx: &mut TestAppContext) {
    let server = authority_server("admin");
    server.mount(Mock::given(method("POST")).and(path("/api/v1/authority/rules")).respond_with(ok(json!({ "id": "r3", "supersedesId": "r1" }))));
    let (server, window) = open_org_with(server, cx);
    click(window, "org-tab-authority", cx);
    wait_until(cx, "salen las reglas", |cx| on_screen(window, "org-authority-rule-r1", cx));
    click(window, "org-authority-change-r1", cx);
    wait_until(cx, "se abre el diálogo", |cx| on_screen(window, "org-authority-dialog", cx));
    click(window, "org-authority-pick-2", cx);
    assert_eq!(label(window, "org-authority-diff", cx), "3 · Pregunta al dueño → 2 · Actúa y avisa");
    click(window, "org-authority-save", cx);
    cx.run_until_parked();
    assert!(rule_writes(&server).is_empty(), "guardó sin el porqué");

    type_into(window, "org-authority-why", "lo hacen solos", cx);
    let reads = rule_reads(&server);
    click(window, "org-authority-save", cx);
    wait_until(cx, "lo manda", |_| rule_writes(&server).len() == 1);
    let body = rule_writes(&server).remove(0);
    assert_eq!(body["supersedes"], "r1");
    assert_eq!(body["why"], "lo hacen solos");
    assert_eq!(body["class"], 2);
    assert_eq!(body["orgId"], "o1");
    assert_eq!(body["ownerUserIds"], json!(["u2"]));
    assert_eq!(body["fallbackAfterMinutes"], 60);
    wait_until(cx, "relee el mapa", |_| rule_reads(&server) > reads);
    wait_until(cx, "cierra el diálogo", |cx| !on_screen(window, "org-authority-dialog", cx));
    stop_stream(cx);
}

fn refusal(status: u16, code: &str) -> wiremock::ResponseTemplate {
    wiremock::ResponseTemplate::new(status).set_body_json(json!({ "success": false, "message": "From the server", "error": code }))
}

/// Un rechazo del servidor se dice dentro del diálogo, con el texto del
/// catálogo, y el diálogo sigue abierto con lo escrito.
///
/// Roturas que atrapa: el diálogo mudo ante un 403 o un 409; el texto del
/// servidor en vez del del catálogo; el diálogo que se cierra y se lleva lo escrito.
#[gpui_kit::test]
fn a_refusal_is_said_inside_the_dialog_and_it_stays_open(cx: &mut TestAppContext) {
    for (status, code, said) in [(409, "authority-locked", "Una regla fija no se baja ni se suelta."), (403, "admin-required", "")] {
        let server = authority_server("admin");
        server.mount(Mock::given(method("POST")).and(path("/api/v1/authority/rules")).respond_with(refusal(status, code)));
        let (server, window) = open_org_with(server, cx);
        click(window, "org-tab-authority", cx);
        wait_until(cx, "salen las reglas", |cx| on_screen(window, "org-authority-rule-r1", cx));
        click(window, "org-authority-change-r1", cx);
        wait_until(cx, "se abre el diálogo", |cx| on_screen(window, "org-authority-dialog", cx));
        click(window, "org-authority-pick-2", cx);
        type_into(window, "org-authority-why", "lo hacen solos", cx);
        click(window, "org-authority-save", cx);
        wait_until(cx, "lo dice", |cx| on_screen(window, "org-authority-problem", cx));
        let text = label(window, "org-authority-problem", cx);
        assert!(!text.is_empty() && text != "From the server", "{code}: {text}");
        if !said.is_empty() {
            assert_eq!(text, said);
        }
        assert!(on_screen(window, "org-authority-dialog", cx), "{code}: el diálogo se cerró");
        assert_eq!(rule_writes(&server).len(), 1);
        stop_stream(cx);
    }
}

/// Si otra persona ya reemplazó la regla, el mapa se relee: la nueva queda
/// a la vista, el diálogo de la vieja se cierra y el motivo se dice.
///
/// Roturas que atrapa: no releer tras el 409 (la regla vieja se queda y cada
/// reintento da otro 409); el diálogo de la regla vieja que sigue abierto.
#[gpui_kit::test]
fn a_rule_replaced_by_someone_else_rereads_the_map_and_closes_the_dialog(cx: &mut TestAppContext) {
    let server = authority_server("admin");
    server.mount(Mock::given(method("POST")).and(path("/api/v1/authority/rules")).respond_with(refusal(409, "authority-rule-replaced")));
    let (server, window) = open_org_with(server, cx);
    click(window, "org-tab-authority", cx);
    wait_until(cx, "salen las reglas", |cx| on_screen(window, "org-authority-rule-r1", cx));
    click(window, "org-authority-change-r1", cx);
    wait_until(cx, "se abre el diálogo", |cx| on_screen(window, "org-authority-dialog", cx));
    click(window, "org-authority-pick-2", cx);
    type_into(window, "org-authority-why", "lo hacen solos", cx);
    server.mount(
        Mock::given(method("GET"))
            .and(path("/api/v1/authority/rules"))
            .respond_with(ok(json!([
                { "id": "r9", "action": "message.team", "surface": "team:*", "class": 1, "locked": false, "ownerKind": "none", "source": "otra persona" },
                { "id": "r2", "action": "deploy.prod", "surface": "*", "class": 4, "locked": true, "ownerKind": "none", "source": "fija" }
            ])))
            .with_priority(1),
    );
    click(window, "org-authority-save", cx);
    wait_until(cx, "la regla nueva a la vista", |cx| on_screen(window, "org-authority-rule-r9", cx));
    assert!(!on_screen(window, "org-authority-rule-r1", cx), "la vieja sigue en pantalla");
    wait_until(cx, "el diálogo de la vieja se cierra", |cx| !on_screen(window, "org-authority-dialog", cx));
    wait_until(cx, "dice por qué", |cx| on_screen(window, "org-notice", cx));
    assert!(label(window, "org-notice", cx).contains("reemplazó"), "{}", label(window, "org-notice", cx));
    assert_eq!(rule_writes(&server).len(), 1);
    stop_stream(cx);
}

fn sample_skill_summary(id: &str, slug: &str, name: &str, space_id: &str, enabled: bool, version: i64) -> serde_json::Value {
    json!({
        "id": id,
        "orgId": "o1",
        "spaceId": space_id,
        "slug": slug,
        "name": name,
        "description": format!("Instructions for {name}"),
        "enabled": enabled,
        "version": version,
        "renderedSha256": format!("sha-{id}-v{version}"),
        "decisionIds": ["d1"],
        "resolvedDecisions": [],
        "fileCount": 1,
        "updatedAt": "2026-12-20T00:00:00Z",
        "createdAt": "2026-12-19T00:00:00Z"
    })
}

fn sample_skill_detail(id: &str, slug: &str, name: &str, space_id: &str, enabled: bool, version: i64, effective_version: i64) -> serde_json::Value {
    json!({
        "id": id,
        "orgId": "o1",
        "spaceId": space_id,
        "slug": slug,
        "name": name,
        "description": format!("Instructions for {name}"),
        "body": format!("# {name} v{effective_version}\n\n1. Verify every detail."),
        "enabled": enabled,
        "version": version,
        "effectiveVersion": effective_version,
        "renderedMarkdown": format!("---\nname: {slug}\ndescription: >-\n  Instructions for {name}\n---\n# {name} v{effective_version}\n\n1. Verify every detail.\n"),
        "renderedSha256": format!("abcdef123456-v{effective_version}"),
        "decisionIds": ["d1"],
        "resolvedDecisions": [{
            "id": "d2",
            "resolvedFromId": "d1",
            "title": "Use theme tokens",
            "body": "Always read desktop/src/theme.rs",
            "decidedAt": "2026-12-18T12:00:00Z",
            "superseded": true
        }],
        "files": [{ "path": "scripts/check.sh", "content": "#!/bin/sh\necho ok\n" }],
        "versions": [
            {
                "id": "ver-2",
                "version": 2,
                "renderedSha256": "abcdef123456-v2",
                "changeNote": "Added script check",
                "createdById": "u1",
                "createdByName": "ana",
                "createdAt": "2026-12-20T00:00:00Z"
            },
            {
                "id": "ver-1",
                "version": 1,
                "renderedSha256": "abcdef123456-v1",
                "changeNote": "Initial draft",
                "createdById": "u1",
                "createdByName": "ana",
                "createdAt": "2026-12-19T00:00:00Z"
            }
        ],
        "createdById": "u1",
        "updatedById": "u1",
        "createdAt": "2026-12-19T00:00:00Z",
        "updatedAt": "2026-12-20T00:00:00Z"
    })
}

fn open_org_skills(server: FakeServer, cx: &mut TestAppContext) -> (FakeServer, AnyWindowHandle) {
    server.install(cx);
    cx.update(|cx| cx.set_global(crate::lang::SystemLanguage(Some("en_US.UTF-8".into()))));
    let window = open_sized(1200., cx);
    wait_until(cx, "tree loads", |cx| on_screen(window, "tree-a", cx));
    click(window, "rail-organization", cx);
    wait_until(cx, "members load", |cx| on_screen(window, "org-member-u2", cx));
    click(window, "org-tab-skills", cx);
    (server, window)
}

#[gpui_kit::test]
fn skills_tab_lists_and_inspects_rendered_markdown_files_decisions_and_history(cx: &mut TestAppContext) {
    let server = org_server("viewer");
    server.mount(
        Mock::given(method("GET"))
            .and(path("/api/v1/orgs/o1/skills"))
            .respond_with(ok(json!([
                sample_skill_summary("sk-1", "ux-review", "UX Review", "", true, 2),
                sample_skill_summary("sk-2", "db-guard", "DB Guard", "a", false, 1),
            ]))),
    );
    server.mount(
        Mock::given(method("GET"))
            .and(path("/api/v1/orgs/o1/skills/ux-review"))
            .and(wiremock::matchers::query_param("version", "1"))
            .respond_with(ok(sample_skill_detail("sk-1", "ux-review", "UX Review", "", true, 2, 1)))
            .with_priority(1),
    );
    server.mount(
        Mock::given(method("GET"))
            .and(path("/api/v1/orgs/o1/skills/ux-review"))
            .respond_with(ok(sample_skill_detail("sk-1", "ux-review", "UX Review", "", true, 2, 2)))
            .with_priority(5),
    );

    let (server, window) = open_org_skills(server, cx);
    wait_until(cx, "skills list and detail load", |cx| {
        on_screen(window, "org-skill-card-ux-review", cx) && on_screen(window, "org-skill-detail-name", cx)
    });

    assert!(on_screen(window, "org-skill-card-db-guard", cx));
    assert_eq!(label(window, "org-skill-detail-name", cx), "UX Review");
    assert_eq!(label(window, "org-skill-detail-version", cx), "v2");
    assert_eq!(label(window, "org-skill-status-ux-review", cx), "Enabled");
    assert_eq!(label(window, "org-skill-status-db-guard", cx), "Disabled");
    assert!(on_screen(window, "org-skill-rendered-body", cx));

    click(window, "org-skill-copy-markdown", cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default();
    assert!(copied.contains("name: ux-review"), "copied markdown missing frontmatter: {copied}");

    // Filter by search query.
    type_into(window, "org-skills-search", "guard", cx);
    wait_until(cx, "search filters skills list", |cx| !on_screen(window, "org-skill-card-ux-review", cx));
    assert!(on_screen(window, "org-skill-card-db-guard", cx));

    // Inspect decisions and supporting files tab.
    click(window, "org-skill-tab-parts", cx);
    wait_until(cx, "decisions and files render", |cx| {
        on_screen(window, "org-skill-decision-d2", cx) && on_screen(window, "org-skill-file-0", cx)
    });

    // Inspect historical version v1 and return to latest v2.
    click(window, "org-skill-tab-history", cx);
    wait_until(cx, "history versions render", |cx| on_screen(window, "org-skill-inspect-1", cx));
    click(window, "org-skill-inspect-1", cx);
    wait_until(cx, "v1 loads", |cx| label(window, "org-skill-detail-version", cx) == "v1");
    assert!(on_screen(window, "org-skill-back-to-latest", cx));
    assert!(server.requests().iter().any(|r| r.url.path() == "/api/v1/orgs/o1/skills/ux-review" && r.url.query() == Some("version=1")));

    click(window, "org-skill-back-to-latest", cx);
    wait_until(cx, "returns to v2", |cx| label(window, "org-skill-detail-version", cx) == "v2");
    stop_stream(cx);
}

#[gpui_kit::test]
fn skills_viewer_is_read_only_while_member_can_write(cx: &mut TestAppContext) {
    let viewer_server = org_server("viewer");
    viewer_server.mount(Mock::given(method("GET")).and(path("/api/v1/orgs/o1/skills")).respond_with(ok(json!([
        sample_skill_summary("sk-1", "ux-review", "UX Review", "", true, 1),
    ]))));
    viewer_server.mount(Mock::given(method("GET")).and(path("/api/v1/orgs/o1/skills/ux-review")).respond_with(ok(
        sample_skill_detail("sk-1", "ux-review", "UX Review", "", true, 1, 1),
    )));

    let (_server, viewer_window) = open_org_skills(viewer_server, cx);
    wait_until(cx, "viewer sees skill detail", |cx| on_screen(viewer_window, "org-skill-detail-name", cx));
    assert!(!on_screen(viewer_window, "org-skills-new", cx));
    assert!(!on_screen(viewer_window, "org-skill-toggle-enabled", cx));
    assert!(!on_screen(viewer_window, "org-skill-edit", cx));
    assert!(!on_screen(viewer_window, "org-skill-delete", cx));
    stop_stream(cx);

    let member_server = org_server("member");
    member_server.mount(Mock::given(method("GET")).and(path("/api/v1/orgs/o1/skills")).respond_with(ok(json!([
        sample_skill_summary("sk-1", "ux-review", "UX Review", "", true, 1),
    ]))));
    member_server.mount(Mock::given(method("GET")).and(path("/api/v1/orgs/o1/skills/ux-review")).respond_with(ok(
        sample_skill_detail("sk-1", "ux-review", "UX Review", "", true, 1, 1),
    )));

    let (_server, member_window) = open_org_skills(member_server, cx);
    wait_until(cx, "member sees skill write actions", |cx| on_screen(member_window, "org-skill-detail-name", cx));
    assert!(on_screen(member_window, "org-skills-new", cx));
    assert!(on_screen(member_window, "org-skill-toggle-enabled", cx));
    assert!(on_screen(member_window, "org-skill-edit", cx));
    assert!(on_screen(member_window, "org-skill-delete", cx));
    stop_stream(cx);
}

#[gpui_kit::test]
fn creating_editing_and_toggling_a_skill_validates_and_sends_expected_payloads(cx: &mut TestAppContext) {
    let server = org_server("member");
    server.mount(Mock::given(method("GET")).and(path("/api/v1/orgs/o1/skills")).respond_with(ok(json!([]))).up_to_n_times(1));
    server.mount(
        Mock::given(method("GET"))
            .and(path("/api/v1/orgs/o1/skills"))
            .respond_with(ok(json!([sample_skill_summary("sk-new", "deploy-check", "Deploy Check", "", true, 1)]))),
    );
    server.mount(
        Mock::given(method("POST"))
            .and(path("/api/v1/orgs/o1/skills"))
            .respond_with(ok(sample_skill_detail("sk-new", "deploy-check", "Deploy Check", "", true, 1, 1))),
    );
    server.mount(
        Mock::given(method("PUT"))
            .and(path("/api/v1/orgs/o1/skills/sk-new"))
            .respond_with(ok(sample_skill_detail("sk-new", "deploy-check", "Deploy Check v2", "", true, 2, 2))),
    );

    let (server, window) = open_org_skills(server, cx);
    wait_until(cx, "empty state renders", |cx| on_screen(window, "org-skills-empty", cx));

    click(window, "org-skills-new", cx);
    wait_until(cx, "skill dialog opens", |cx| on_screen(window, "org-skill-dialog", cx));

    // Submitting blank shows an explicit validation error and never hits POST.
    click(window, "org-skill-dialog-submit", cx);
    wait_until(cx, "validation error appears", |cx| on_screen(window, "org-skill-dialog-error", cx));
    assert_eq!(count_of(&server, "POST", "/api/v1/orgs/o1/skills"), 0);

    type_into(window, "org-skill-field-name", "Deploy Check", cx);
    type_into(window, "org-skill-field-description", "Check deploys safely", cx);
    type_into(window, "org-skill-field-body", "# Steps\n1. Check diff", cx);
    reveal(window, "org-skill-dialog-scroll", "org-skill-decision-manual", cx);
    type_into(window, "org-skill-decision-manual", "dec-42", cx);
    click(window, "org-skill-decision-add-manual", cx);
    reveal(window, "org-skill-dialog-scroll", "org-skill-file-add", cx);
    click(window, "org-skill-file-add", cx);
    wait_until(cx, "file row renders", |cx| on_screen(window, "org-skill-file-row-0", cx));
    reveal(window, "org-skill-dialog-scroll", "org-skill-field-change-note", cx);
    type_into(window, "org-skill-field-change-note", "Initial release", cx);

    click(window, "org-skill-dialog-submit", cx);
    wait_until(cx, "skill is created and dialog closes", |cx| {
        count_of(&server, "POST", "/api/v1/orgs/o1/skills") == 1 && !on_screen(window, "org-skill-dialog", cx)
    });

    let post_body: serde_json::Value = server
        .requests()
        .into_iter()
        .find(|r| r.method.as_str() == "POST" && r.url.path() == "/api/v1/orgs/o1/skills")
        .map(|r| serde_json::from_slice(&r.body).unwrap())
        .unwrap();
    assert_eq!(post_body["slug"], "deploy-check");
    assert_eq!(post_body["name"], "Deploy Check");
    assert_eq!(post_body["decisionIds"], json!(["dec-42"]));
    assert_eq!(post_body["files"][0]["path"], "references/notes.md");
    assert_eq!(post_body["changeNote"], "Initial release");

    wait_until(cx, "created skill detail is visible", |cx| on_screen(window, "org-skill-edit", cx));
    click(window, "org-skill-edit", cx);
    wait_until(cx, "edit dialog opens", |cx| on_screen(window, "org-skill-dialog", cx));
    reveal(window, "org-skill-dialog-scroll", "org-skill-field-change-note", cx);
    type_into(window, "org-skill-field-change-note", "Second pass", cx);
    click(window, "org-skill-dialog-submit", cx);
    wait_until(cx, "skill is updated", |cx| {
        count_of(&server, "PUT", "/api/v1/orgs/o1/skills/sk-new") == 1 && !on_screen(window, "org-skill-dialog", cx)
    });

    click(window, "org-skill-toggle-enabled", cx);
    wait_until(cx, "toggle enabled sends PUT", |_cx| count_of(&server, "PUT", "/api/v1/orgs/o1/skills/sk-new") == 2);
    let put_bodies: Vec<serde_json::Value> = server
        .requests()
        .into_iter()
        .filter(|r| r.method.as_str() == "PUT" && r.url.path() == "/api/v1/orgs/o1/skills/sk-new")
        .map(|r| serde_json::from_slice(&r.body).unwrap())
        .collect();
    assert_eq!(put_bodies[1], json!({ "enabled": false }));
    stop_stream(cx);
}

#[gpui_kit::test]
fn deleting_a_skill_requires_confirmation_and_cancels_cleanly(cx: &mut TestAppContext) {
    let server = org_server("admin");
    server.mount(Mock::given(method("GET")).and(path("/api/v1/orgs/o1/skills")).respond_with(ok(json!([
        sample_skill_summary("sk-1", "ux-review", "UX Review", "", true, 1),
    ]))));
    server.mount(Mock::given(method("GET")).and(path("/api/v1/orgs/o1/skills/ux-review")).respond_with(ok(
        sample_skill_detail("sk-1", "ux-review", "UX Review", "", true, 1, 1),
    )));
    server.mount(Mock::given(method("DELETE")).and(path("/api/v1/orgs/o1/skills/sk-1")).respond_with(ok(json!({ "deleted": true }))));

    let (server, window) = open_org_skills(server, cx);
    wait_until(cx, "detail renders", |cx| on_screen(window, "org-skill-delete", cx));

    click(window, "org-skill-delete", cx);
    let (title, body) = cx.pending_prompt().expect("delete ran without confirmation prompt");
    assert_eq!(title, "Delete UX Review?");
    assert!(body.contains("ux-review"), "{body}");
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(count_of(&server, "DELETE", "/api/v1/orgs/o1/skills/sk-1"), 0);

    click(window, "org-skill-delete", cx);
    cx.simulate_prompt_answer("Delete");
    wait_until(cx, "delete request is sent", |_| count_of(&server, "DELETE", "/api/v1/orgs/o1/skills/sk-1") == 1);
    stop_stream(cx);
}

#[gpui_kit::test]
fn switching_organization_on_skills_tab_never_shows_old_org_skills_and_loads_new_org(cx: &mut TestAppContext) {
    let server = org_server("admin");
    let o1_refresh_gate = Gate::default();
    server.mount(
        Mock::given(method("GET"))
            .and(path("/api/v1/orgs/o1/skills"))
            .respond_with(ok(json!([sample_skill_summary("sk-1", "ux-review", "UX Review", "", true, 1)])))
            .up_to_n_times(1)
            .with_priority(1),
    );
    server.mount(
        Mock::given(method("GET"))
            .and(path("/api/v1/orgs/o1/skills"))
            .respond_with(o1_refresh_gate.hold(ok(json!([
                sample_skill_summary("sk-1", "ux-review", "UX Review", "", true, 1),
            ]))))
            .with_priority(5),
    );
    server.mount(Mock::given(method("GET")).and(path("/api/v1/orgs/o1/skills/ux-review")).respond_with(ok(
        sample_skill_detail("sk-1", "ux-review", "UX Review", "", true, 1, 1),
    )));

    let o1_write_gate = Gate::default();
    server.mount(
        Mock::given(method("POST"))
            .and(path("/api/v1/orgs/o1/skills"))
            .respond_with(o1_write_gate.hold(ok(sample_skill_detail("sk-late", "late-o1", "Late O1", "", true, 1, 1)))),
    );

    let o2_list_gate = Gate::default();
    server.mount(
        Mock::given(method("GET"))
            .and(path("/api/v1/orgs/o2/skills"))
            .respond_with(o2_list_gate.hold(ok(json!([
                sample_skill_summary("sk-o2", "billing-audit", "Billing Audit", "", true, 1),
            ])))),
    );
    server.mount(
        Mock::given(method("GET"))
            .and(path("/api/v1/orgs/o2/skills/billing-audit"))
            .respond_with(ok(sample_skill_detail("sk-o2", "billing-audit", "Billing Audit", "", true, 1, 1))),
    );

    let (server, window) = open_org_skills(server, cx);
    wait_until(cx, "o1 skills and detail render", |cx| {
        on_screen(window, "org-skill-card-ux-review", cx) && on_screen(window, "org-skill-detail-name", cx)
    });
    assert_eq!(label(window, "org-skill-detail-name", cx), "UX Review");

    // Start both an in-flight o1 refresh (setting raw_state.loading = true) and an in-flight o1 write.
    click(window, "org-skills-refresh", cx);
    wait_until(cx, "o1 refresh is in flight", |_| o1_refresh_gate.held() == 1);
    cx.update(|cx| {
        Backend::run(cx, |core| async move {
            let input = cac_core::OrgSkillInput {
                slug: "late-o1".into(),
                name: "Late O1".into(),
                description: "Late".into(),
                body: "# Late".into(),
                ..Default::default()
            };
            let _ = core.org_skills().create("o1", &input).await;
        });
    });
    wait_until(cx, "o1 write is in flight", |_| o1_write_gate.held() == 1);

    // Flip current org to o2 while o1's refresh is still loading:
    // o1's loading must not block o2 from loading, and o1's skills must never show under o2.
    cx.update(|cx| {
        assert!(Backend::core(cx).orgs().set_current("o2"));
    });
    wait_until(cx, "o2 org title renders and o2 skills request is in flight", |cx| {
        on_screen(window, "org-page-title", cx)
            && label(window, "org-page-title", cx) == "Cliente"
            && o2_list_gate.held() == 1
    });
    assert!(on_screen(window, "org-skills-loading", cx));
    assert!(!on_screen(window, "org-skill-card-ux-review", cx));
    assert!(!on_screen(window, "org-skill-detail-name", cx));

    // Releasing the in-flight o1 refresh and write must not leak o1 state or reload o1 under o2.
    let o1_list_hits = server.hits("/api/v1/orgs/o1/skills");
    o1_refresh_gate.open();
    o1_write_gate.open();
    cx.run_until_parked();
    assert!(on_screen(window, "org-skills-loading", cx));
    assert!(!on_screen(window, "org-skill-card-ux-review", cx));
    assert!(!on_screen(window, "org-skill-card-late-o1", cx));
    assert!(!on_screen(window, "org-skill-detail-name", cx));
    assert_eq!(server.hits("/api/v1/orgs/o1/skills"), o1_list_hits);

    // Releasing o2's list renders o2's skill and detail cleanly.
    o2_list_gate.open();
    wait_until(cx, "o2 skill and detail render", |cx| {
        on_screen(window, "org-skill-card-billing-audit", cx)
            && on_screen(window, "org-skill-detail-name", cx)
            && label(window, "org-skill-detail-name", cx) == "Billing Audit"
    });
    assert!(!on_screen(window, "org-skill-card-ux-review", cx));
    stop_stream(cx);
}
