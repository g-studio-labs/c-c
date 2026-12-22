/// «Conectar esta PC» deja el acceso guardado, enseña el QR y sólo deja entrar
/// al teléfono cuando se dice que sí.
///
/// Roturas que atrapa: el acceso que no se guarda; el QR que no sale; el sí que
/// manda un no, o que se manda solo.
#[gpui_kit::test]
fn connecting_this_computer_keeps_the_access_and_asks_before_a_phone_enters(cx: &mut TestAppContext) {
    use crate::connect::McpSetup;
    use cac_mcp::update::{fake::FakeReleases, Machine};

    let scratch = std::env::temp_dir().join(format!("cac-desktop-pc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let kept = scratch.join("pc.json");
    // Con esta variable el acceso va a un fichero y no toca el llavero.
    std::env::set_var("CAC_PC_CREDENTIAL_FILE", &kept);

    let releases = FakeReleases::start();
    let machine = Machine { source: releases.source(), state_dir: Some(scratch.join("state")), look_in: Vec::new(), install_to: None };
    let server = server();
    let pc = json!({ "id": "pc1", "name": "portatil", "os": "linux", "listening": false, "sessions": [], "waiting": 0 });
    server.mount(Mock::given(method("GET")).and(path("/api/v1/linked-pc")).respond_with(ok(json!([]))));
    server.mount(Mock::given(method("POST")).and(path("/api/v1/linked-pc")).respond_with(ok(json!({ "pc": pc, "token": "cac_pc_invented" }))));
    server.mount(Mock::given(method("POST")).and(path("/api/v1/linked-pc/pc1/links")).respond_with(ok(json!({ "linkId": "k1", "qr": "cac-link:pc1:abc" }))));
    server.mount(
        Mock::given(method("GET"))
            .and(path("/api/v1/linked-pc/pc1/links/k1"))
            .respond_with(ok(json!({ "status": "claimed", "deviceName": "Pixel", "check": "4821" }))),
    );
    server.mount(Mock::given(method("GET")).and(path("/api/v1/linked-pc/pc1/phones")).respond_with(ok(json!([]))));
    server.mount(Mock::given(method("POST")).and(path("/api/v1/linked-pc/pc1/links/k1/confirm")).respond_with(ok(json!({}))));
    server.install(cx);
    cx.update(|cx| cx.set_global(McpSetup { machine, server_url: "https://cac.example".into(), claude: std::sync::Arc::new(cac_mcp::claude_code::fake::FakeClaude::new(None)) }));

    let (window, _workspace) = open_with_view(1100., cx);
    wait_until(cx, "el árbol llega", |cx| on_screen(window, "tree-a", cx));
    click(window, "account-menu", cx);
    wait_until(cx, "el menú se abre", |cx| on_screen(window, "account-pc", cx));
    click(window, "account-pc", cx);
    wait_until(cx, "ofrece conectar", |cx| on_screen(window, "pc-connect", cx));
    assert!(!kept.exists(), "guardó un acceso sin pedirlo");

    click(window, "pc-connect", cx);
    wait_until(cx, "sale el QR", |cx| on_screen(window, "pc-qr", cx));
    let saved = std::fs::read_to_string(&kept).expect("el acceso no se guardó");
    assert!(saved.contains("cac_pc_invented") && saved.contains("https://cac.example"), "se guardó otra cosa");

    cx.executor().advance_clock(Duration::from_secs(3));
    wait_until(cx, "pregunta por el teléfono", |cx| on_screen(window, "pc-allow", cx));
    let confirms = |server: &FakeServer| server.hits("/api/v1/linked-pc/pc1/links/k1/confirm");
    assert_eq!(confirms(&server), 0, "dejó entrar sin preguntar");
    click(window, "pc-allow", cx);
    wait_until(cx, "se manda el sí", |_| confirms(&server) == 1);

    std::env::remove_var("CAC_PC_CREDENTIAL_FILE");
    let _ = std::fs::remove_dir_all(&scratch);
}

/// La app puede salir antes que el servidor: sin la ruta, el menú no la ofrece.
///
/// Rotura que atrapa: la fila pintada sin preguntar.
#[gpui_kit::test]
fn a_server_without_my_pc_gets_no_menu_row(cx: &mut TestAppContext) {
    let server = server();
    server.install(cx);
    let (window, _workspace) = open_with_view(1100., cx);
    wait_until(cx, "el árbol llega", |cx| on_screen(window, "tree-a", cx));
    click(window, "account-menu", cx);
    wait_until(cx, "pregunta por «Mi PC»", |_| server.hits("/api/v1/linked-pc") > 0);
    wait_until(cx, "el menú se abre", |cx| on_screen(window, "account-connect", cx));
    assert!(!on_screen(window, "account-pc", cx));
}
