/// «Conectar esta PC» keeps the access, shows the QR, lets the phone in only on
/// a yes, removes it, and disconnects only after asking.
///
/// Catches: the access not kept; no QR; a yes that sends a no, or sends itself;
/// disconnecting without asking or leaving the access behind.
#[gpui_kit::test]
fn connecting_this_computer_keeps_the_access_and_asks_before_a_phone_enters(cx: &mut TestAppContext) {
    use crate::connect::McpSetup;
    use cac_mcp::update::{fake::FakeReleases, Machine};

    let scratch = std::env::temp_dir().join(format!("cac-desktop-pc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let kept = scratch.join("pc.json");
    // With this variable the access goes to a file and the keychain is not touched.
    std::env::set_var("CAC_PC_CREDENTIAL_FILE", &kept);

    let releases = FakeReleases::start();
    let machine = Machine { source: releases.source(), state_dir: Some(scratch.join("state")), look_in: Vec::new(), install_to: None };
    let server = server();
    let pc = json!({ "id": "pc1", "name": "portatil", "os": "linux", "listening": false, "sessions": [], "waiting": 0 });
    server.mount(Mock::given(method("GET")).and(path("/api/v1/linked-pc")).respond_with(ok(json!([]))));
    server.mount(Mock::given(method("POST")).and(path("/api/v1/linked-pc")).respond_with(ok(json!({ "pc": pc, "token": "cac_pc_invented" }))));
    server.mount(Mock::given(method("POST")).and(path("/api/v1/linked-pc/pc1/links")).respond_with(ok(json!({ "linkId": "k1", "qr": "cac-link:pc1:abc" }))));
    server.mount(Mock::given(method("DELETE")).and(path("/api/v1/linked-pc/pc1")).respond_with(ok(json!(true))));
    server.mount(Mock::given(method("DELETE")).and(path("/api/v1/linked-pc/pc1/phones/k1")).respond_with(ok(json!(true))));
    server.mount(
        Mock::given(method("GET"))
            .and(path("/api/v1/linked-pc/pc1/links/k1"))
            .respond_with(ok(json!({ "status": "claimed", "deviceName": "Pixel", "check": "4821" }))),
    );
    server.mount(Mock::given(method("GET")).and(path("/api/v1/linked-pc/pc1/phones")).respond_with(ok(json!([{ "id": "k1", "deviceName": "Pixel" }]))));
    server.mount(Mock::given(method("POST")).and(path("/api/v1/linked-pc/pc1/links/k1/confirm")).respond_with(ok(json!({}))));
    server.install(cx);
    cx.update(|cx| cx.set_global(McpSetup { machine, server_url: "https://cac.example".into(), claude: std::sync::Arc::new(cac_mcp::claude_code::fake::FakeClaude::new(None)) }));

    let (window, _workspace) = open_with_view(1100., cx);
    wait_until(cx, "the tree arrives", |cx| on_screen(window, "tree-a", cx));
    click(window, "account-menu", cx);
    wait_until(cx, "the menu opens", |cx| on_screen(window, "account-pc", cx));
    click(window, "account-pc", cx);
    wait_until(cx, "it offers to connect", |cx| on_screen(window, "pc-connect", cx));
    assert!(!kept.exists(), "kept an access nobody asked for");

    click(window, "pc-connect", cx);
    wait_until(cx, "the QR shows", |cx| on_screen(window, "pc-qr", cx));
    let saved = std::fs::read_to_string(&kept).expect("the access was not kept");
    assert!(saved.contains("cac_pc_invented") && saved.contains("https://cac.example"), "something else was kept");

    cx.executor().advance_clock(Duration::from_secs(3));
    wait_until(cx, "it asks about the phone", |cx| on_screen(window, "pc-allow", cx));
    let confirms = |server: &FakeServer| server.hits("/api/v1/linked-pc/pc1/links/k1/confirm");
    assert_eq!(confirms(&server), 0, "let in without asking");
    click(window, "pc-allow", cx);
    wait_until(cx, "the yes is sent", |_| confirms(&server) == 1);

    wait_until(cx, "the phone is listed", |cx| on_screen(window, "pc-remove-phone-0", cx));
    click(window, "pc-remove-phone-0", cx);
    wait_until(cx, "the phone is removed", |_| server.hits("/api/v1/linked-pc/pc1/phones/k1") == 1);
    wait_until(cx, "its QR is replaced", |_| server.hits("/api/v1/linked-pc/pc1/links") == 2);

    let disconnects = |server: &FakeServer| server.hits("/api/v1/linked-pc/pc1");
    click(window, "pc-disconnect", cx);
    wait_until(cx, "it asks first", |cx| on_screen(window, "pc-ask-yes", cx));
    assert_eq!(disconnects(&server), 0, "disconnected without asking");
    click(window, "pc-ask-yes", cx);
    wait_until(cx, "it offers to connect again", |cx| on_screen(window, "pc-connect", cx));
    assert_eq!(disconnects(&server), 1);
    assert!(!kept.exists(), "the access stayed behind");

    std::env::remove_var("CAC_PC_CREDENTIAL_FILE");
    let _ = std::fs::remove_dir_all(&scratch);
}

/// The app may ship before the server: without the route the menu has no row.
///
/// Catches: the row painted without asking.
#[gpui_kit::test]
fn a_server_without_my_pc_gets_no_menu_row(cx: &mut TestAppContext) {
    let server = server();
    server.install(cx);
    let (window, _workspace) = open_with_view(1100., cx);
    wait_until(cx, "the tree arrives", |cx| on_screen(window, "tree-a", cx));
    click(window, "account-menu", cx);
    wait_until(cx, "it asks about «Mi PC»", |_| server.hits("/api/v1/linked-pc") > 0);
    wait_until(cx, "the menu opens", |cx| on_screen(window, "account-connect", cx));
    assert!(!on_screen(window, "account-pc", cx));
}
