/// The tests that point the access at a file take turns: the variable is the
/// whole process's.
fn pc_env() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// «Conectar esta PC» keeps the access, shows the QR, lets the phone in only on
/// a yes, removes it, and disconnects only after asking.
///
/// Catches: the access not kept; no QR; a yes that sends a no, or sends itself;
/// disconnecting without asking or leaving the access behind.
#[gpui_kit::test]
fn connecting_this_computer_keeps_the_access_and_asks_before_a_phone_enters(cx: &mut TestAppContext) {
    use crate::connect::McpSetup;
    use cac_mcp::update::{fake::FakeReleases, Machine};

    let _env = pc_env();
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
    // Accepted is not in yet, and a second yes is not offered.
    wait_until(cx, "it waits for the phone", |cx| on_screen(window, "pc-waiting", cx));
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    assert!(!on_screen(window, "pc-allow", cx), "a late answer brought the question back");
    assert!(!on_screen(window, "pc-linked", cx), "said linked before the phone was in");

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

/// Opens the dialog against `server` with the access kept in `kept`.
fn open_my_pc(server: &FakeServer, kept: &std::path::Path, cx: &mut TestAppContext) -> AnyWindowHandle {
    std::env::set_var("CAC_PC_CREDENTIAL_FILE", kept);
    server.install(cx);
    cx.update(|cx| {
        let releases = cac_mcp::update::fake::FakeReleases::start();
        let machine = cac_mcp::update::Machine { source: releases.source(), state_dir: None, look_in: Vec::new(), install_to: None };
        cx.set_global(crate::connect::McpSetup { machine, server_url: "https://cac.example".into(), claude: std::sync::Arc::new(cac_mcp::claude_code::fake::FakeClaude::new(None)) });
    });
    let (window, _workspace) = open_with_view(1100., cx);
    wait_until(cx, "the tree arrives", |cx| on_screen(window, "tree-a", cx));
    click(window, "account-menu", cx);
    wait_until(cx, "the menu opens", |cx| on_screen(window, "account-pc", cx));
    click(window, "account-pc", cx);
    window
}

fn scratch_access(name: &str, text: Option<&str>) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("cac-desktop-pc-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("pc.json");
    if let Some(text) = text {
        std::fs::write(&file, text).unwrap();
    }
    file
}

const CONNECTED: &str = r#"{"url":"https://cac.example","token":"cac_pc_invented","pcId":"pc1","name":"portatil"}"#;

fn failing(status: u16) -> wiremock::ResponseTemplate {
    wiremock::ResponseTemplate::new(status).set_body_json(json!({ "success": false, "error": "pc-not-found" }))
}

fn connected_computer(server: &FakeServer) {
    let pc = json!({ "id": "pc1", "name": "portatil" });
    server.mount(Mock::given(method("GET")).and(path("/api/v1/linked-pc")).respond_with(ok(json!([pc]))));
    server.mount(Mock::given(method("POST")).and(path("/api/v1/linked-pc/pc1/links")).respond_with(ok(json!({ "linkId": "k1", "qr": "cac-link:pc1:abc" }))));
    server.mount(Mock::given(method("GET")).and(path("/api/v1/linked-pc/pc1/phones")).respond_with(ok(json!([{ "id": "k0", "deviceName": "Old phone", "linkedAt": "2026-01-02T03:04:05Z" }]))));
}

/// Catches: «connect» offered when it could not be asked, or when the access
/// cannot be read; a retry that does not look again.
#[gpui_kit::test]
fn a_computer_that_cannot_be_checked_is_never_offered_to_connect(cx: &mut TestAppContext) {
    let _env = pc_env();
    let kept = scratch_access("unchecked", Some("half a f"));
    let server = server();
    // The first one is the account menu asking whether the server has it.
    server.mount(Mock::given(method("GET")).and(path("/api/v1/linked-pc")).respond_with(ok(json!([]))).up_to_n_times(1));
    server.mount(Mock::given(method("GET")).and(path("/api/v1/linked-pc")).respond_with(failing(500)).up_to_n_times(1));
    server.mount(Mock::given(method("GET")).and(path("/api/v1/linked-pc")).respond_with(ok(json!([]))));
    let window = open_my_pc(&server, &kept, cx);
    wait_until(cx, "it offers to delete the damaged access", |cx| on_screen(window, "pc-forget", cx));
    assert!(!on_screen(window, "pc-connect", cx), "an unreadable access read as «not connected»");

    click(window, "pc-forget", cx);
    wait_until(cx, "it asks first", |cx| on_screen(window, "pc-ask-yes", cx));
    assert!(kept.exists(), "deleted without asking");
    click(window, "pc-ask-no", cx);
    wait_until(cx, "the question goes away", |cx| !on_screen(window, "pc-ask-yes", cx));
    assert!(kept.exists(), "deleted after saying no");

    // Deleting it looks again, and now the server fails.
    let asked = server.hits("/api/v1/linked-pc");
    click(window, "pc-forget", cx);
    wait_until(cx, "it asks again first", |cx| on_screen(window, "pc-ask-yes", cx));
    click(window, "pc-ask-yes", cx);
    wait_until(cx, "it asks again", |_| server.hits("/api/v1/linked-pc") > asked);
    wait_until(cx, "it says it could not check", |cx| on_screen(window, "pc-retry", cx));
    assert!(!on_screen(window, "pc-connect", cx), "no network read as «not connected»");

    click(window, "pc-retry", cx);
    wait_until(cx, "it offers to connect", |cx| on_screen(window, "pc-connect", cx));
    assert!(on_screen(window, "pc-why", cx), "nothing says what connecting is for");
    assert!(!kept.exists(), "the damaged access stays");
    std::env::remove_var("CAC_PC_CREDENTIAL_FILE");
}

/// Catches: a QR left on screen past its life with no network; silence about
/// the network; a disconnect from the phone unnoticed; an old error left up.
#[gpui_kit::test]
fn a_qr_leaves_on_time_and_a_disconnect_made_elsewhere_is_noticed(cx: &mut TestAppContext) {
    let _env = pc_env();
    let kept = scratch_access("expiry", Some(CONNECTED));
    let server = server();
    connected_computer(&server);
    let link = "/api/v1/linked-pc/pc1/links/k1";
    let (failure, recovery) = (crate::testing::Gate::default(), crate::testing::Gate::default());
    server.mount(Mock::given(method("GET")).and(path(link)).respond_with(failure.hold(failing(500))).up_to_n_times(1));
    server.mount(Mock::given(method("GET")).and(path(link)).respond_with(recovery.hold(ok(json!({ "status": "waiting" })))).up_to_n_times(1));
    server.mount(Mock::given(method("GET")).and(path(link)).respond_with(failing(404)));
    server.mount(Mock::given(method("DELETE")).and(path("/api/v1/linked-pc/pc1/phones/k0")).respond_with(failing(500)).up_to_n_times(1));
    server.mount(Mock::given(method("DELETE")).and(path("/api/v1/linked-pc/pc1/phones/k0")).respond_with(ok(json!(true))));
    let window = open_my_pc(&server, &kept, cx);
    wait_until(cx, "the QR shows", |cx| on_screen(window, "pc-qr", cx));
    assert!(on_screen(window, "pc-phone-when-0", cx), "nothing tells two phones of the same name apart");

    click(window, "pc-remove-phone-0", cx);
    wait_until(cx, "the failure is said", |cx| on_screen(window, "pc-problem", cx));
    click(window, "pc-remove-phone-0", cx);
    wait_until(cx, "the old error goes away", |cx| !on_screen(window, "pc-problem", cx));

    // The next poll is only scheduled once the previous answer is in: every
    // advance of the clock waits for that first.
    cx.executor().advance_clock(Duration::from_secs(3));
    wait_until(cx, "it asks about the QR", |_| failure.held() == 1);
    // Past its life while cac has not answered.
    cx.executor().advance_clock(Duration::from_secs(120));
    failure.open();
    wait_until(cx, "it says cac does not answer", |cx| on_screen(window, "pc-offline", cx));
    cx.executor().advance_clock(Duration::from_secs(3));
    wait_until(cx, "it asks again", |_| recovery.held() == 1);
    wait_until(cx, "the QR leaves", |cx| on_screen(window, "pc-expired", cx));
    assert!(!on_screen(window, "pc-qr", cx));

    // cac answers again, still «waiting»: the dead QR stays off.
    recovery.open();
    wait_until(cx, "the silence is over", |cx| !on_screen(window, "pc-offline", cx));
    assert!(on_screen(window, "pc-expired", cx) && !on_screen(window, "pc-qr", cx), "a late answer brought the QR back");

    // And the phone disconnects the computer: what is left says so.
    server.mount(Mock::given(method("GET")).and(path("/api/v1/linked-pc")).respond_with(ok(json!([]))).with_priority(1));
    cx.executor().advance_clock(Duration::from_secs(3));
    wait_until(cx, "it offers to connect again", |cx| on_screen(window, "pc-connect", cx));
    std::env::remove_var("CAC_PC_CREDENTIAL_FILE");
}
