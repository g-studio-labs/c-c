// La pestaña Provisioning en la ventana, contra un backend de mentira y un
// motor de Ansible de mentira: ningún playbook corre de verdad. Lo incluye
// `workspace.rs` dentro de sus pruebas, para usar sus ayudantes. Cada prueba
// dice la rotura que atrapa, comprobada rompiendo el código (`/mutar`).

use std::sync::{Arc, Mutex};

use cac_core::{AnsibleEngine, AnsibleManifest, AnsibleTools, EngineEvent, EngineSink, InventoryHost, ManualRun, PlanGaps};

/// Apunta lo que le piden y contesta como si Ansible hubiera corrido bien.
#[derive(Default)]
struct FakeEngine {
    /// Cada ejecución: el playbook y si era un ensayo.
    runs: Mutex<Vec<(String, bool)>>,
    manifest: Mutex<Option<AnsibleManifest>>,
    manifest_reads: Mutex<usize>,
    /// Con esto puesto, una ejecución se queda corriendo: su salida se guarda
    /// sin cerrar (soltarla la daría por terminada).
    hold: Mutex<bool>,
    held: Mutex<Vec<EngineSink>>,
    /// Las copias de paquete preparadas (lista, hash, bytes) y las soltadas.
    prepared: Mutex<Vec<(String, String, Vec<u8>)>>,
    released: Mutex<Vec<String>>,
    dirs: Mutex<Vec<String>>,
    /// Con esto puesto, preparar el paquete no vuelve hasta que la prueba lo suelta.
    stall: std::sync::atomic::AtomicBool,
}

fn manifest() -> AnsibleManifest {
    serde_json::from_value(json!({
        "version": 2,
        "playbooks": [
            { "id": "swarm", "file": "swarm.yml", "name": "Swarm", "risk": "change", "verify": "swarm-check", "become": true, "becomePasswordFrom": "OPS_PASSWORD",
              "vars": [ { "name": "domain", "required": true }, { "name": "traefik_version", "default": "3.1" }, { "name": "api_token", "from": "API_TOKEN" }, { "name": "admin_password", "secret": true } ] },
            { "id": "swarm-check", "file": "swarm-check.yml", "name": "Comprobar swarm", "risk": "read" },
        ]
    }))
    .unwrap()
}

impl AnsibleEngine for FakeEngine {
    fn prepare_package(&self, files: &str, hash: &str, archive: &[u8]) -> Result<String, String> {
        self.prepared.lock().unwrap().push((files.to_string(), hash.to_string(), archive.to_vec()));
        while self.stall.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Ok("/copy".into())
    }
    fn package_manifest(&self, _files: &str, _hash: &str, _archive: &[u8]) -> Result<AnsibleManifest, String> {
        self.manifest(_hash)
    }
    fn manifest_gaps(&self, manifest: &AnsibleManifest, playbook_id: &str, effective: &str) -> Result<PlanGaps, String> {
        let effective: serde_json::Value = serde_json::from_str(effective).map_err(|error| error.to_string())?;
        let vars = manifest.playbook(playbook_id).into_iter().flat_map(|p| &p.vars);
        Ok(PlanGaps { vars: vars.filter(|v| v.required && v.default.is_none() && effective["vars"].get(&v.name).is_none()).map(|v| v.name.clone()).collect(), secrets: vec![] })
    }
    fn release_package(&self, dir: &str) {
        self.released.lock().unwrap().push(dir.to_string());
    }
    fn manifest(&self, _project_dir: &str) -> Result<AnsibleManifest, String> {
        *self.manifest_reads.lock().unwrap() += 1;
        Ok(self.manifest.lock().unwrap().clone().unwrap_or_else(manifest))
    }
    fn tools(&self, _project_dir: &str, _venv: Option<&str>) -> AnsibleTools {
        AnsibleTools { platform_supported: true, reason: String::new(), ansible_playbook: Some("/usr/bin/ansible-playbook".into()) }
    }
    fn inventory(&self, _project_dir: &str, _inventory: &str, _venv: Option<&str>) -> Result<Vec<InventoryHost>, String> {
        Ok(vec![])
    }
    fn plan_gaps(&self, _project_dir: &str, _playbook_id: &str, _effective: &str) -> Result<PlanGaps, String> {
        Ok(PlanGaps::default())
    }
    fn run_with_config(&self, project_dir: &str, playbook_id: &str, _effective: &str, check: bool, sink: EngineSink) -> Result<String, String> {
        self.dirs.lock().unwrap().push(project_dir.to_string());
        self.runs.lock().unwrap().push((playbook_id.to_string(), check));
        let id = playbook_id.to_string();
        if *self.hold.lock().unwrap() {
            self.held.lock().unwrap().push(sink);
            return Ok(format!("run-{playbook_id}"));
        }
        std::thread::spawn(move || {
            sink(EngineEvent::Line(format!("TASK [{id}]")));
            sink(EngineEvent::Line("PLAY RECAP *****".into()));
            sink(EngineEvent::Line("pixel-vps : ok=2 changed=0".into()));
            sink(EngineEvent::Exit { code: Some(0), cancelled: false });
        });
        Ok(format!("run-{playbook_id}"))
    }
    fn run_manual(&self, _spec: ManualRun, _sink: EngineSink) -> Result<String, String> {
        Err("v1 en esta prueba no".into())
    }
    fn cancel(&self, _run_id: &str) -> Result<(), String> {
        Ok(())
    }
    fn check_report(&self, _lines: &[String], exit_code: i32) -> serde_json::Value {
        json!({ "hosts": ["pixel-vps"], "ok": 2, "changed": 0, "unreachable": 0, "failed": 0, "changedTasks": [], "paths": [], "diff": "", "exitCode": exit_code, "failures": [], "logTail": "" })
    }
}

fn request_row(id: &str, risk: &str, status: &str, flags: serde_json::Value) -> serde_json::Value {
    json!({
        "id": id, "createdAt": chrono::Utc::now().to_rfc3339(), "serverId": "s1", "playbook": "swarm", "project": "ansible", "risk": risk,
        "verify": "swarm-check", "rollback": "", "configSeq": 4, "reason": "", "requestedBy": "u2", "source": "mcp", "status": status,
        "flags": flags, "autoApproved": false, "requestedByName": "Luis", "grantExpiresAt": "2026-11-21T10:15:00Z",
        "check": { "hosts": ["pixel-vps"], "ok": 3, "changed": 1, "unreachable": 0, "failed": 0, "changedTasks": ["install docker"], "paths": [], "diff": "", "exitCode": 0, "failures": [], "logTail": "" }
    })
}

/// Un swarm `s1` (`pixel-vps`, de mentira) con config v4 en cac, una
/// plantilla y una petición; la pestaña Provisioning abierta con ese papel y
/// la carpeta del proyecto ya escrita.
fn provision_as(role: &str, requests: serde_json::Value, cx: &mut TestAppContext) -> (FakeServer, AnyWindowHandle, Arc<FakeEngine>) {
    let (server, window, engine) = open_provision(role, requests, true, |_| {}, cx);
    wait_until(cx, "abre la pestaña", |cx| on_screen(window, "provision-project", cx));
    click(window, "provision-project", cx);
    type_text(window, "/home/ana/infra/ansible", cx);
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, "lee el manifiesto", |cx| on_screen(window, "provision-playbook-swarm", cx));
    (server, window, engine)
}

/// La pestaña recién abierta. `seen`: si la guía ya salió antes (es modal).
fn open_provision(role: &str, requests: serde_json::Value, seen: bool, extra: impl FnOnce(&FakeServer), cx: &mut TestAppContext) -> (FakeServer, AnyWindowHandle, Arc<FakeEngine>) {
    let engine = Arc::new(FakeEngine::default());
    let shared: Arc<dyn AnsibleEngine> = engine.clone();
    cx.update(|cx| cx.set_global(crate::platform::provision_engine::LocalEngine(shared)));
    let (server, window) = swarm_servers_with(role, json!([]), &["s1"], false, json!([]), cx);
    let first = |route: &str, answer: wiremock::ResponseTemplate| Mock::given(method("GET")).and(path(route.to_string())).respond_with(answer).with_priority(2);
    let version = json!({ "id": "v4", "serverId": "s1", "seq": 4, "templateId": "t1", "templateSeq": 1, "vars": { "domain": "x.dev" }, "opRefs": { "OPS_PASSWORD": "op://Infra/pixel/password" }, "source": "app", "createdByName": "Ana", "createdAt": "2026-11-20T10:00:00Z" });
    let older = json!({ "id": "v3", "serverId": "s1", "seq": 3, "templateId": "t1", "templateSeq": 1, "vars": {}, "opRefs": {}, "source": "mcp", "createdByName": "Luis", "createdAt": "2026-11-19T10:00:00Z" });
    server.mount(first("/api/v1/servers/s1/config", ok(json!({ "current": version, "versions": [version, older] }))));
    server.mount(first("/api/v1/servers/s1/config/effective", ok(json!({
        "serverId": "s1", "configSeq": 4, "templateId": "t1", "templateName": "Swarm", "templateSeq": 1, "playbooks": ["swarm"], "vars": { "domain": "x.dev", "traefik_version": "3.1" },
        "opRefs": { "OPS_PASSWORD": "op://Infra/pixel/password" }, "requires": ["OPS_PASSWORD"], "perServer": ["OPS_PASSWORD"], "missing": [],
        "connection": { "name": "pixel-vps", "host": "127.0.0.1", "sshPort": 22, "sshUser": "deploy" }
    }))));
    server.mount(first("/api/v1/organizations/o1/server-templates/", ok(json!([
        { "id": "t1", "orgId": "o1", "name": "Swarm", "current": { "id": "tv1", "templateId": "t1", "seq": 1, "playbooks": ["swarm"], "vars": { "traefik_version": "3.1" }, "requires": ["OPS_PASSWORD"], "perServer": ["OPS_PASSWORD"] } }
    ]))));
    server.mount(first("/api/v1/servers/s1/provisioning-runs", ok(json!([
        { "id": "x1", "playbook": "swarm", "status": "succeeded", "startedAt": "2026-11-20T10:00:00Z", "configSeq": 3, "target": "pixel-vps", "startedByName": "Ana", "applied": { "vars": { "domain": "x.dev" }, "opRefs": {} } }
    ]))));
    server.mount(first("/api/v1/servers/s1/provisioning-requests", ok(requests)));
    extra(&server);
    if seen {
        cx.update(|cx| Backend::core(cx).platform().mark_guide_seen("provision"));
    }
    click(window, "server-tab-provision", cx);
    (server, window, engine)
}

fn writes(server: &FakeServer) -> Vec<(String, String, Option<serde_json::Value>)> {
    server
        .requests()
        .iter()
        .filter(|r| r.method.as_str() != "GET" && !r.url.path().ends_with("/agent-session"))
        .map(|r| (r.method.to_string(), r.url.path().to_string(), serde_json::from_slice(&r.body).ok()))
        .collect()
}

/// Ensayar en persona: pregunta, abre la petición, corre el ensayo con
/// `--check` y manda su informe; la salida se pinta.
///
/// Roturas que atrapa: ensayar sin preguntar o al cancelar; lanzar sin `check` (aplicaría
/// de verdad); no mandar el informe del ensayo (la petición se queda
/// «ensayando»); o una salida que no llega a la pantalla.
#[gpui_kit::test]
fn a_member_rehearses_asking_and_the_check_goes_to_cac(cx: &mut TestAppContext) {
    let (server, window, engine) = provision_as("member", json!([]), cx);
    server.mount(Mock::given(method("POST")).and(path("/api/v1/servers/s1/provisioning-requests")).respond_with(ok(request_row("r9", "change", "checking", json!([])))));
    server.mount(Mock::given(method("PUT")).and(path("/api/v1/servers/s1/provisioning-requests/r9/check")).respond_with(ok(request_row("r9", "change", "awaiting_approval", json!([])))));
    wait_until(cx, "lo que falta se calculó", |cx| on_screen(window, "provision-with-config", cx));
    assert_eq!(label(window, "provision-with-config", cx), "Con la config v4 de cac, contra deploy@127.0.0.1:22.");

    click(window, "provision-run", cx);
    let (title, _) = cx.pending_prompt().expect("ensayó sin preguntar");
    assert_eq!(title, "¿Ensayar «Swarm» en pixel-vps?");
    cx.simulate_prompt_answer("Cancelar");
    cx.run_until_parked();
    assert!(engine.runs.lock().unwrap().is_empty() && writes(&server).is_empty(), "ensayó al cancelar");
    click(window, "provision-run", cx);
    cx.simulate_prompt_answer("Ensayar");
    wait_until(cx, "manda el ensayo", |_| server.hits("/api/v1/servers/s1/provisioning-requests/r9/check") == 1);
    assert_eq!(*engine.runs.lock().unwrap(), [("swarm".to_string(), true)], "el ensayo no fue con --check");
    wait_until(cx, "se pinta la salida", |cx| on_screen(window, "provision-output-line-0", cx));
    assert_eq!(label(window, "provision-output-line-0", cx), "TASK [swarm]");
    wait_until(cx, "dice que se mandó", |cx| on_screen(window, "provision-line", cx));
    assert!(!writes(&server).iter().any(|(_, route, _)| route.ends_with("/provisioning-runs")), "un ensayo abrió una ejecución en cac");
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

/// Rotura que atrapa: ofrecerle aplicar, aprobar o guardar la config a un
/// lector, o no decirle quién aprueba.
#[gpui_kit::test]
fn a_reader_sees_everything_but_cannot_run_decide_or_save(cx: &mut TestAppContext) {
    let (_server, window, _) = provision_as("viewer", json!([request_row("r1", "change", "awaiting_approval", json!([]))]), cx);
    wait_until(cx, "llega la bandeja", |cx| on_screen(window, "request-r1", cx));
    assert!(on_screen(window, "request-admin-decides-r1", cx));
    assert!(!on_screen(window, "request-approve-r1", cx));
    assert!(!on_screen(window, "provision-run", cx));
    assert!(on_screen(window, "provision-run-x1", cx), "el historial se lee");
    reveal(window, "server-body", "provision-config", cx);
    assert!(!on_screen(window, "provision-config-save", cx));
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

/// Aprobar una destructiva: el botón no se enciende hasta escribir el
/// nombre exacto y reconocer la bandera roja, y aun así pregunta.
///
/// Roturas que atrapa: aprobar con otro nombre o sin reconocer la bandera;
/// aprobar sin preguntar; mandar otra cosa que lo escrito.
#[gpui_kit::test]
fn an_admin_approves_a_destructive_only_with_the_exact_name(cx: &mut TestAppContext) {
    let (server, window, _) = provision_as("admin", json!([request_row("r1", "destructive", "awaiting_approval", json!([{ "code": "destructive", "level": "red" }]))]), cx);
    let mut approved = request_row("r1", "destructive", "approved", json!([{ "code": "destructive", "level": "red" }]));
    approved["decidedByName"] = json!("Ana");
    server.mount(
        Mock::given(method("POST"))
            .and(path("/api/v1/servers/s1/provisioning-requests/r1/decision"))
            .and(wiremock::matchers::body_json(json!({ "approve": true, "note": "", "confirmServer": "pixel-vps", "acknowledgeFlags": true })))
            .respond_with(ok(approved)),
    );
    wait_until(cx, "llega la bandeja", |cx| on_screen(window, "request-approve-r1", cx));
    reveal(window, "server-body", "request-approve-r1", cx);
    click(window, "request-approve-r1", cx);
    assert!(cx.pending_prompt().is_none(), "se pudo aprobar sin nombre ni bandera");

    click(window, "request-typed-r1", cx);
    type_text(window, "PIXEL-VPS", cx);
    click(window, "request-ack-r1", cx);
    cx.run_until_parked();
    click(window, "request-approve-r1", cx);
    assert!(cx.pending_prompt().is_none(), "se pudo aprobar con otro nombre");

    click(window, "request-typed-r1", cx);
    cx.simulate_keystrokes(window, &["backspace"; 9].join(" "));
    type_text(window, "pixel-vps", cx);
    cx.run_until_parked();
    click(window, "request-approve-r1", cx);
    let (title, _) = cx.pending_prompt().expect("aprobó sin preguntar");
    assert_eq!(title, "¿Aprobar swarm en pixel-vps?");
    cx.simulate_prompt_answer("Aprobar");
    wait_until(cx, "aprueba", |_| server.hits("/api/v1/servers/s1/provisioning-requests/r1/decision") == 1);
    wait_until(cx, "queda autorizada", |cx| on_screen(window, "request-command-r1", cx));
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

/// «Correr ahora» corre lo autorizado y, si sale bien, su verificación,
/// cada una abierta y cerrada en cac con la autorización.
///
/// Roturas que atrapa: correr sin preguntar o al cancelar; correr en ensayo lo autorizado
/// (o de verdad algo que no lo está); saltarse la verificación; abrir la
/// ejecución sin la petición, que es lo que gasta la autorización.
#[gpui_kit::test]
fn run_now_runs_the_grant_and_then_its_verification(cx: &mut TestAppContext) {
    let (server, window, engine) = provision_as("admin", json!([request_row("r1", "change", "approved", json!([]))]), cx);
    server.mount(Mock::given(method("POST")).and(path("/api/v1/servers/s1/provisioning-runs")).respond_with(ok(json!({ "id": "run1" }))));
    server.mount(Mock::given(method("PATCH")).and(path("/api/v1/servers/s1/provisioning-runs/run1")).respond_with(ok(json!(null))));
    server.mount(Mock::given(method("GET")).and(path("/api/v1/servers/s1/config/effective")).and(wiremock::matchers::query_param("seq", "4")).respond_with(ok(json!({
        "serverId": "s1", "configSeq": 4, "playbooks": ["swarm"], "vars": { "domain": "x.dev" }, "opRefs": {}, "requires": [], "perServer": [], "missing": [],
        "connection": { "name": "pixel-vps", "host": "127.0.0.1", "sshPort": 22, "sshUser": "deploy" }
    }))).with_priority(1));
    wait_until(cx, "llega la bandeja", |cx| on_screen(window, "request-run-r1", cx));
    click(window, "request-run-r1", cx);
    let (title, _) = cx.pending_prompt().expect("corrió sin preguntar");
    assert_eq!(title, "¿Aplicar «Swarm» a pixel-vps?");
    cx.simulate_prompt_answer("Cancelar");
    cx.run_until_parked();
    assert!(engine.runs.lock().unwrap().is_empty(), "corrió al cancelar");
    click(window, "request-run-r1", cx);
    cx.simulate_prompt_answer("Aplicar");
    wait_until(cx, "corre las dos", |_| engine.runs.lock().unwrap().len() == 2);
    assert_eq!(*engine.runs.lock().unwrap(), [("swarm".to_string(), false), ("swarm-check".to_string(), false)]);
    wait_until(cx, "cierra las dos", |_| server.requests().iter().filter(|r| r.method.as_str() == "PATCH").count() == 2);
    let opened: Vec<serde_json::Value> = writes(&server).into_iter().filter(|(verb, route, _)| verb == "POST" && route.ends_with("/provisioning-runs")).filter_map(|(_, _, body)| body).collect();
    assert_eq!(opened.iter().map(|body| (body["playbook"].clone(), body["requestId"].clone())).collect::<Vec<_>>(), [(json!("swarm"), json!("r1")), (json!("swarm-check"), json!("r1"))]);
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

/// La config: un admin añade un secreto por su referencia y lo guarda como
/// versión nueva; un valor pegado en vez de la referencia no deja guardar;
/// restaurar una versión pregunta.
///
/// Roturas que atrapa: guardar un valor en vez de su referencia; mandar algo
/// distinto de lo escrito; restaurar sin preguntar.
#[gpui_kit::test]
fn an_admin_saves_references_and_restoring_asks(cx: &mut TestAppContext) {
    let (server, window, _) = provision_as("admin", json!([]), cx);
    server.mount(Mock::given(method("PUT")).and(path("/api/v1/servers/s1/config")).respond_with(ok(json!({ "id": "v5", "seq": 5 }))));
    reveal(window, "server-body", "provision-secret-add", cx);
    click(window, "provision-secret-add", cx);
    wait_until(cx, "sale la fila", |cx| on_screen(window, "provision-secret-name-1", cx));
    click(window, "provision-secret-name-1", cx);
    type_text(window, "CF_TOKEN", cx);
    click(window, "provision-secret-ref-1", cx);
    type_text(window, "hunter2", cx);
    wait_until(cx, "dice que no es una referencia", |cx| on_screen(window, "provision-config-problem", cx));
    reveal(window, "server-body", "provision-config-save", cx);
    click(window, "provision-config-save", cx);
    cx.run_until_parked();
    assert!(!writes(&server).iter().any(|(verb, _, _)| verb == "PUT"), "con un valor pegado llegó a guardar");

    reveal(window, "server-body", "provision-secret-remove-1", cx);
    click(window, "provision-secret-remove-1", cx);
    reveal(window, "server-body", "provision-secret-add", cx);
    click(window, "provision-secret-add", cx);
    wait_until(cx, "sale otra fila", |cx| on_screen(window, "provision-secret-name-1", cx) && !on_screen(window, "provision-config-problem", cx));
    click(window, "provision-secret-name-1", cx);
    type_text(window, "CF_TOKEN", cx);
    click(window, "provision-secret-ref-1", cx);
    type_text(window, "op://Infra/cloudflare/token", cx);
    cx.run_until_parked();
    reveal(window, "server-body", "provision-config-save", cx);
    click(window, "provision-config-save", cx);
    wait_until(cx, "guarda", |_| server.requests().iter().any(|r| r.method.as_str() == "PUT"));
    let saved = writes(&server).into_iter().find(|(verb, _, _)| verb == "PUT").and_then(|(_, _, body)| body).unwrap();
    assert_eq!(saved["opRefs"], json!({ "CF_TOKEN": "op://Infra/cloudflare/token", "OPS_PASSWORD": "op://Infra/pixel/password" }));
    assert_eq!(saved["templateId"], "t1");

    reveal(window, "server-body", "provision-version-restore-3", cx);
    click(window, "provision-version-restore-3", cx);
    let (title, _) = cx.pending_prompt().expect("restauró sin preguntar");
    assert_eq!(title, "¿Restaurar la versión 3?");
    cx.simulate_prompt_answer("Cancelar");
    cx.run_until_parked();
    assert_eq!(writes(&server).iter().filter(|(verb, _, _)| verb == "PUT").count(), 1, "restauró al cancelar");
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

/// Una plantilla nueva sale de las etapas elegidas del manifiesto, con sus
/// valores por defecto y la contraseña de sudo como propia de cada servidor.
///
/// Roturas que atrapa: crear la plantilla sin etapas; perder los
/// defaults o el secreto de cada máquina; no cerrar el diálogo al guardar.
#[gpui_kit::test]
fn a_new_template_comes_from_the_chosen_stages(cx: &mut TestAppContext) {
    let (server, window, _) = provision_as("admin", json!([]), cx);
    server.mount(Mock::given(method("POST")).and(path("/api/v1/organizations/o1/server-templates/")).respond_with(ok(json!({ "id": "t2", "orgId": "o1", "name": "Nueva" }))));
    reveal(window, "server-body", "provision-template-new", cx);
    click(window, "provision-template-new", cx);
    wait_until(cx, "se abre", |cx| on_screen(window, "template-dialog", cx));
    click(window, "template-name", cx);
    type_text(window, "Nueva", cx);
    cx.run_until_parked();
    click(window, "template-save", cx);
    cx.run_until_parked();
    assert!(writes(&server).iter().all(|(_, route, _)| !route.contains("server-templates")), "creó una plantilla sin etapas");

    click(window, "template-stage-swarm", cx);
    cx.run_until_parked();
    click(window, "template-save", cx);
    wait_until(cx, "crea", |_| writes(&server).iter().any(|(_, route, _)| route.contains("server-templates")));
    let body = writes(&server).into_iter().find(|(_, route, _)| route.contains("server-templates")).and_then(|(_, _, body)| body).unwrap();
    assert_eq!((body["name"].clone(), body["playbooks"].clone(), body["vars"].clone(), body["requires"].clone(), body["perServer"].clone()), (json!("Nueva"), json!(["swarm"]), json!({ "traefik_version": "3.1" }), json!(["API_TOKEN", "OPS_PASSWORD"]), json!(["OPS_PASSWORD"])));
    wait_until(cx, "se cierra", |cx| !on_screen(window, "template-dialog", cx));
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

fn custom_request_row(id: &str, playbook: &str, risk: &str, status: &str, verify: &str) -> serde_json::Value {
    let mut row = request_row(id, risk, status, json!([]));
    row["playbook"] = json!(playbook);
    row["verify"] = json!(verify);
    row
}

#[gpui_kit::test]
fn live_polling_discovers_mcp_requests_and_refreshes_on_window_return(cx: &mut TestAppContext) {
    let (server, window, _) = provision_as("admin", json!([]), cx);
    let current_requests = Arc::new(Mutex::new(json!([])));
    let current_runs = Arc::new(Mutex::new(json!([])));
    let req_state = current_requests.clone();
    let run_state = current_runs.clone();
    server.mount(
        Mock::given(method("GET"))
            .and(path("/api/v1/servers/s1/provisioning-requests"))
            .respond_with(move |_: &wiremock::Request| ok(req_state.lock().unwrap().clone()))
            .with_priority(1),
    );
    server.mount(
        Mock::given(method("GET"))
            .and(path("/api/v1/servers/s1/provisioning-runs"))
            .respond_with(move |_: &wiremock::Request| ok(run_state.lock().unwrap().clone()))
            .with_priority(1),
    );
    cx.update_window(window, |_, window, _| window.activate_window()).unwrap();
    cx.run_until_parked();
    assert!(!on_screen(window, "request-approve-rq-mcp", cx));

    // MCP creates a request while Provisioning is open with an empty inbox.
    let hits_before_mcp = server.hits("/api/v1/servers/s1/provisioning-requests");
    *current_requests.lock().unwrap() = json!([custom_request_row("rq-mcp", "swarm", "change", "awaiting_approval", "swarm-check")]);
    cx.executor().advance_clock(std::time::Duration::from_secs(5));
    wait_until(cx, "approve button appears live", |cx| on_screen(window, "request-approve-rq-mcp", cx));
    assert!(server.hits("/api/v1/servers/s1/provisioning-requests") > hits_before_mcp);

    // Deactivate window: polling pauses while inactive, then refreshes immediately on window return.
    gpui_kit::VisualTestContext::from_window(window.into(), cx).deactivate_window();
    cx.run_until_parked();
    let hits_while_away = server.hits("/api/v1/servers/s1/provisioning-requests");

    let mut done_row = custom_request_row("rq-mcp", "swarm", "change", "succeeded", "swarm-check");
    done_row["runId"] = json!("run-cli-1");
    *current_requests.lock().unwrap() = json!([done_row]);
    *current_runs.lock().unwrap() = json!([
        { "id": "run-cli-1", "playbook": "swarm", "status": "succeeded", "startedAt": "2026-12-20T01:00:00Z", "configSeq": 4, "target": "pixel-vps", "startedByName": "Ana", "source": "cli" }
    ]);

    cx.executor().advance_clock(std::time::Duration::from_secs(10));
    cx.run_until_parked();
    assert_eq!(server.hits("/api/v1/servers/s1/provisioning-requests"), hits_while_away);

    cx.update_window(window, |_, window, _| window.activate_window()).unwrap();
    wait_until(cx, "cli run history appears on window focus", |cx| on_screen(window, "provision-run-run-cli-1", cx));
    assert!(!on_screen(window, "request-approve-rq-mcp", cx));
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

#[gpui_kit::test]
fn run_now_re_reads_manifest_and_separates_missing_playbook_from_risk_change(cx: &mut TestAppContext) {
    let requests = json!([
        custom_request_row("r-missing", "cac-secrets", "change", "approved", ""),
        custom_request_row("r-risk", "swarm", "destructive", "approved", ""),
    ]);
    let (server, window, engine) = provision_as("admin", requests, cx);
    server.mount(Mock::given(method("POST")).and(path("/api/v1/servers/s1/provisioning-runs")).respond_with(ok(json!({ "id": "run1" }))));
    server.mount(Mock::given(method("PATCH")).and(path("/api/v1/servers/s1/provisioning-runs/run1")).respond_with(ok(json!(null))));
    server.mount(
        Mock::given(method("GET"))
            .and(path("/api/v1/servers/s1/config/effective"))
            .and(wiremock::matchers::query_param("seq", "4"))
            .respond_with(ok(json!({
                "serverId": "s1", "configSeq": 4, "playbooks": ["swarm", "cac-secrets"], "vars": { "domain": "x.dev" }, "opRefs": {}, "requires": [], "perServer": [], "missing": [],
                "connection": { "name": "pixel-vps", "host": "127.0.0.1", "sshPort": 22, "sshUser": "deploy" }
            })))
            .with_priority(1),
    );
    wait_until(cx, "requests appear", |cx| on_screen(window, "request-run-r-missing", cx));
    let reads_before = *engine.manifest_reads.lock().unwrap();

    // 1. Playbook still missing after re-reading disk manifest: distinct error with manifest path, no prompt, grant preserved.
    click(window, "request-run-r-missing", cx);
    wait_until(cx, "missing playbook error appears", |cx| on_screen(window, "requests-line", cx));
    assert!(*engine.manifest_reads.lock().unwrap() > reads_before);
    assert!(cx.pending_prompt().is_none());
    assert!(engine.runs.lock().unwrap().is_empty());
    assert!(writes(&server).is_empty());
    let missing_msg = label(window, "requests-line", cx);
    let expected_missing = cac_core::provision_phrase(
        cac_core::Locale::Es,
        &cac_core::ProvisionError::PlaybookNotInManifest {
            playbook: "cac-secrets".into(),
            manifest_path: "/home/ana/infra/ansible/cac.playbooks.yml".into(),
        },
        "common:misc.errSave",
    );
    assert_eq!(missing_msg, expected_missing);

    // 2. Adding the playbook on disk lets Run now re-read the manifest, prompt with its name, and run it.
    let updated: AnsibleManifest = serde_json::from_value(json!({
        "version": 2,
        "playbooks": [
            { "id": "swarm", "file": "swarm.yml", "name": "Swarm", "risk": "change", "verify": "swarm-check" },
            { "id": "cac-secrets", "file": "cac-secrets.yml", "name": "CAC Secrets", "risk": "change" },
        ]
    }))
    .unwrap();
    *engine.manifest.lock().unwrap() = Some(updated);
    click(window, "request-run-r-missing", cx);
    wait_until(cx, "confirm prompt opens after manifest re-read", |cx| cx.pending_prompt().is_some());
    let (title, _) = cx.pending_prompt().unwrap();
    assert_eq!(title, cac_core::text_with(cac_core::Locale::Es, "common:provision.confirmTitle", &[("playbook", "CAC Secrets"), ("server", "pixel-vps")]));
    let confirm_label = cac_core::text(cac_core::Locale::Es, "common:provision.run");
    cx.simulate_prompt_answer(&confirm_label);
    wait_until(cx, "runs cac-secrets", |_| *engine.runs.lock().unwrap() == [("cac-secrets".to_string(), false)]);

    // 3. Risk mismatch reports RiskChanged distinctly without prompting or consuming the grant.
    let writes_before_risk = writes(&server).len();
    reveal(window, "server-body", "request-run-r-risk", cx);
    click(window, "request-run-r-risk", cx);
    wait_until(cx, "risk changed error appears", |cx| on_screen(window, "requests-line", cx) && label(window, "requests-line", cx).contains("swarm"));
    assert!(cx.pending_prompt().is_none());
    assert_eq!(*engine.runs.lock().unwrap(), [("cac-secrets".to_string(), false)]);
    assert_eq!(writes(&server).len(), writes_before_risk);
    let risk_msg = label(window, "requests-line", cx);
    let expected_risk = cac_core::provision_phrase(
        cac_core::Locale::Es,
        &cac_core::ProvisionError::RiskChanged("swarm".into()),
        "common:misc.errSave",
    );
    assert_eq!(risk_msg, expected_risk);
    assert_ne!(missing_msg, risk_msg);
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

/// Roturas que atrapa: que la guía no salga la primera vez, que vuelva a salir
/// sola, que Escape no la quite, que no se pueda reabrir, o que el recorrido
/// señale un control que no está (aquí no hay peticiones).
#[gpui_kit::test]
fn the_guide_shows_once_and_its_tour_only_points_at_what_is_there(cx: &mut TestAppContext) {
    let (_server, window, _) = open_provision("member", json!([]), false, |_| {}, cx);
    wait_until(cx, "sale sola", |cx| on_screen(window, "guide-slides", cx));
    assert!(cx.update(|cx| Backend::core(cx).platform().guide_seen("provision")), "no se apuntó al salir");
    cx.simulate_keystrokes(window, "escape");
    wait_until(cx, "Escape la quita", |cx| !on_screen(window, "guide-slides", cx));

    click(window, "server-tab-overview", cx);
    click(window, "server-tab-provision", cx);
    wait_until(cx, "vuelve a la pestaña", |cx| on_screen(window, "guide-open", cx));
    cx.run_until_parked();
    assert!(!on_screen(window, "guide-slides", cx), "volvió a salir sola");

    click(window, "guide-open", cx);
    for _ in 0..5 {
        click(window, "guide-next", cx);
    }
    wait_until(cx, "empieza el recorrido", |cx| on_screen(window, "guide-card", cx));
    // Sin carpeta no hay botón de ensayar, y sin peticiones no hay bandeja.
    assert_eq!(label(window, "guide-step", cx), "Paso 1 de 5");
    click(window, "guide-skip", cx);
    wait_until(cx, "se cierra", |cx| !on_screen(window, "guide-card", cx));
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

/// Roturas que atrapa: una pantalla sin su dibujo, o un ejemplo hecho con los
/// controles de la pantalla.
#[gpui_kit::test]
fn the_guide_shows_each_step_with_a_drawn_example(cx: &mut TestAppContext) {
    let (_server, window, _) = open_provision("admin", json!([]), false, |_| {}, cx);
    wait_until(cx, "sale con ejemplo", |cx| on_screen(window, "guide-example", cx));
    for n in 0..5 {
        let drawing = format!("guide-drawing-{n}");
        wait_until(cx, "el dibujo del paso", |cx| on_screen(window, &drawing, cx));
        for control in ["provision-run-example", "request-approve-example", "request-example"] {
            assert!(!on_screen(window, control, cx), "paso {n}: {control}");
        }
        if n < 4 {
            click(window, "guide-next", cx);
        }
    }
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

/// Rotura que atrapa: ofrecer o dejar la guía encima de una corrida.
#[gpui_kit::test]
fn the_guide_stays_out_of_the_way_of_a_run(cx: &mut TestAppContext) {
    let (server, window, engine) = provision_as("member", json!([]), cx);
    server.mount(Mock::given(method("POST")).and(path("/api/v1/servers/s1/provisioning-requests")).respond_with(ok(request_row("r9", "change", "checking", json!([])))));
    *engine.hold.lock().unwrap() = true;
    wait_until(cx, "lo que falta se calculó", |cx| on_screen(window, "provision-with-config", cx));
    click(window, "provision-run", cx);
    cx.simulate_prompt_answer("Ensayar");
    wait_until(cx, "corre", |cx| on_screen(window, "guide-blocked", cx));
    click(window, "guide-open", cx);
    cx.run_until_parked();
    assert!(!on_screen(window, "guide-slides", cx), "la guía se abrió sobre la corrida");
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

/// El servidor con `infra` v2 fijado y una v3 publicada después.
fn pinned_package(server: &FakeServer) {
    let first = |route: &str, answer: wiremock::ResponseTemplate| Mock::given(method("GET")).and(path(route.to_string())).respond_with(answer).with_priority(1);
    let playbook = |id: &str| json!({ "id": id, "name": id, "risk": "change" });
    server.mount(first("/api/v1/servers/s1/config/effective", ok(json!({
        "serverId": "s1", "configSeq": 4, "connection": { "name": "pixel-vps", "host": "h", "sshPort": 22, "sshUser": "deploy" },
        "package": { "id": "p1", "name": "infra", "seq": 2, "hash": "h2" }
    }))));
    server.mount(first("/api/v1/organizations/o1/provisioning-packages", ok(json!([{ "id": "p1", "name": "infra", "current": { "seq": 3 } }]))));
    server.mount(first("/api/v1/organizations/o1/provisioning-packages/p1/versions/2", ok(json!({ "files": [{ "path": "swarm.yml" }] }))));
    server.mount(first("/api/v1/organizations/o1/provisioning-packages/p1/versions/2/archive", wiremock::ResponseTemplate::new(200).set_body_bytes(b"tgz".to_vec())));
    server.mount(first("/api/v1/organizations/o1/provisioning-packages/p1", ok(json!({ "id": "p1", "name": "infra", "versions": [
        { "seq": 3, "hash": "h3", "playbooks": [playbook("newer")] }, { "seq": 2, "hash": "h2", "source": "mcp", "playbooks": [playbook("swarm")] }
    ] }))));
}

fn pinned_package_with_its_vars(server: &FakeServer) {
    let answer = ok(json!({
        "serverId": "s1", "configSeq": 4, "vars": { "domain": "example.test" }, "connection": { "name": "pixel-vps", "host": "h", "sshPort": 22, "sshUser": "deploy" },
        "package": { "id": "p1", "name": "infra", "seq": 2, "hash": "h2" }
    }));
    server.mount(Mock::given(method("GET")).and(path("/api/v1/servers/s1/config/effective")).respond_with(answer).with_priority(1));
    pinned_package(server);
}

/// Roturas que atrapa: ofrecer los playbooks de la última versión en vez de la
/// fijada, dejar ensayar la carpeta sobre un paquete, o quitar el paquete sin
/// preguntar o mandando algo más que el paquete vacío.
#[gpui_kit::test]
fn a_pinned_package_offers_its_version_and_leaves_only_on_confirmation(cx: &mut TestAppContext) {
    let (server, window, _engine) = open_provision("admin", json!([]), true, pinned_package, cx);
    server.mount(Mock::given(method("PUT")).and(path("/api/v1/servers/s1/config")).respond_with(ok(json!({}))));
    wait_until(cx, "lee el paquete", |cx| on_screen(window, "provision-playbook-swarm", cx));
    assert!(!on_screen(window, "provision-playbook-newer", cx));
    assert!(!on_screen(window, "provision-project", cx), "con paquete no hay carpeta");
    assert!(on_screen(window, "provision-newer", cx));
    assert!(on_screen(window, "provision-why", cx), "no dice qué va a pasar");

    click(window, "provision-unpin", cx);
    cx.simulate_prompt_answer("Cancelar");
    cx.run_until_parked();
    assert!(writes(&server).is_empty(), "quitó el paquete al cancelar");
    click(window, "provision-unpin", cx);
    cx.simulate_prompt_answer("Quitar el paquete");
    wait_until(cx, "guarda", |_| !writes(&server).is_empty());
    assert_eq!(writes(&server)[0].2, Some(json!({ "packageId": "", "note": "Sin paquete" })));
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

/// Roturas que atrapa: ensayar sobre la carpeta, preparar otra cosa que la
/// versión fijada, no decir qué versión se ensayó o dejar la copia en disco.
#[gpui_kit::test]
fn a_rehearsal_from_a_package_runs_on_a_copy_that_is_then_deleted(cx: &mut TestAppContext) {
    let (server, window, engine) = open_provision("member", json!([]), true, pinned_package_with_its_vars, cx);
    server.mount(Mock::given(method("POST")).and(path("/api/v1/servers/s1/provisioning-requests")).respond_with(ok(request_row("r9", "change", "checking", json!([])))));
    server.mount(Mock::given(method("PUT")).and(path("/api/v1/servers/s1/provisioning-requests/r9/check")).respond_with(ok(request_row("r9", "change", "awaiting_approval", json!([])))));
    wait_until(cx, "lee el paquete", |cx| on_screen(window, "provision-playbook-swarm", cx));
    click(window, "provision-run", cx);
    cx.simulate_prompt_answer("Ensayar");
    wait_until(cx, "manda el informe y suelta la copia", |_| !engine.released.lock().unwrap().is_empty() && server.hits("/api/v1/servers/s1/provisioning-requests/r9/check") == 1);
    assert_eq!(*engine.prepared.lock().unwrap(), [(r#"[{"path":"swarm.yml"}]"#.to_string(), "h2".to_string(), b"tgz".to_vec())]);
    assert_eq!(*engine.dirs.lock().unwrap(), ["/copy"]);
    assert_eq!(*engine.released.lock().unwrap(), ["/copy"]);
    let sent = writes(&server);
    assert_eq!(sent[0].2.as_ref().unwrap()["project"], "infra");
    assert_eq!(sent[1].2.as_ref().unwrap()["packageHash"], "h2");
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

/// Una autorizada sobre el paquete `package_hash`.
fn approved_for(package_hash: &str) -> serde_json::Value {
    let mut row = request_row("r1", "change", "approved", json!([]));
    row["packageHash"] = json!(package_hash);
    row["verify"] = json!("");
    row["grantExpiresAt"] = json!((chrono::Utc::now() + chrono::Duration::minutes(10)).to_rfc3339());
    row
}

/// Roturas que atrapa: gastar la autorización sin el hash, o correr lo que se
/// aprobó para otra versión.
#[gpui_kit::test]
fn an_approved_request_runs_only_on_the_package_it_was_approved_for(cx: &mut TestAppContext) {
    for (hash, runs) in [("h2", true), ("other", false)] {
        let (server, window, engine) = open_provision("member", json!([approved_for(hash)]), true, pinned_package_with_its_vars, cx);
        server.mount(Mock::given(method("GET")).and(path("/api/v1/servers/s1/config/effective")).and(wiremock::matchers::query_param("seq", "4")).respond_with(ok(json!({
            "serverId": "s1", "configSeq": 4, "connection": { "name": "pixel-vps", "host": "h", "sshPort": 22, "sshUser": "deploy" },
            "package": { "id": "p1", "name": "infra", "seq": 2, "hash": "h2" }
        }))).with_priority(1));
        server.mount(Mock::given(method("POST")).and(path("/api/v1/servers/s1/provisioning-runs")).respond_with(ok(json!({ "id": "run1" }))));
        server.mount(Mock::given(method("PATCH")).and(path("/api/v1/servers/s1/provisioning-runs/run1")).respond_with(ok(json!({}))));
        wait_until(cx, "llega la bandeja", |cx| on_screen(window, "request-run-r1", cx));
        reveal(window, "server-body", "request-run-r1", cx);
        click(window, "request-run-r1", cx);
        cx.simulate_prompt_answer("Aplicar");
        if runs {
            wait_until(cx, "corre y suelta la copia", |_| !engine.released.lock().unwrap().is_empty());
            let sent = writes(&server);
            let body = sent[0].2.as_ref().unwrap();
            assert_eq!((&body["packageHash"], &body["project"]), (&json!("h2"), &json!("infra")));
            assert_eq!(*engine.dirs.lock().unwrap(), ["/copy"]);
        } else {
            wait_until(cx, "lo dice", |cx| on_screen(window, "requests-line", cx));
            assert!(engine.prepared.lock().unwrap().is_empty() && writes(&server).is_empty());
        }
        cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
    }
}

fn press(window: AnyWindowHandle, key: &str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.press(key, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// Desde la pantalla `slide`, Tab y Espacio `tabs` veces: nada puede preguntar,
/// escribir ni preparar una copia. Si el espacio cierra la guía, se reabre.
fn press_around_the_guide(slide: usize, tabs: usize, window: AnyWindowHandle, server: &FakeServer, engine: &FakeEngine, cx: &mut TestAppContext) {
    let open = |cx: &mut TestAppContext| {
        click(window, "guide-open", cx);
        for _ in 0..slide {
            click(window, "guide-next", cx);
        }
    };
    for n in 1..=tabs {
        if !on_screen(window, "guide-slides", cx) && !on_screen(window, "guide-card", cx) {
            open(cx);
        }
        for _ in 0..n {
            press(window, "tab", cx);
        }
        press(window, "space", cx);
        assert!(cx.pending_prompt().is_none(), "pantalla {}, {n} Tab: preguntó {:?}", slide + 1, cx.pending_prompt());
        assert!(writes(server).is_empty(), "pantalla {}, {n} Tab: escribió {:?}", slide + 1, writes(server));
        assert!(engine.prepared.lock().unwrap().is_empty(), "pantalla {}, {n} Tab: preparó el paquete", slide + 1);
    }
}

/// Rotura que atrapa: un ejemplo de la guía con controles de verdad, a los que
/// se llega con el teclado y que escriben sobre el servidor abierto.
#[gpui_kit::test]
fn the_guide_examples_cannot_write_even_from_the_keyboard(cx: &mut TestAppContext) {
    let (server, window, engine) = open_provision("admin", json!([]), false, pinned_package, cx);
    wait_until(cx, "sale la guía", |cx| on_screen(window, "guide-slides", cx));
    press(window, "escape", cx);
    for slide in [1, 2, 3, 4] {
        press_around_the_guide(slide, 6, window, &server, &engine, cx);
        press(window, "escape", cx);
    }
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

/// Rotura que atrapa: que Tab salga de la guía o del recorrido y lo de debajo
/// responda (quitar el paquete, ensayar, restaurar una versión).
#[gpui_kit::test]
fn with_the_guide_open_the_keyboard_never_reaches_the_screen_below(cx: &mut TestAppContext) {
    let (server, window, engine) = open_provision("admin", json!([]), false, pinned_package, cx);
    wait_until(cx, "sale la guía", |cx| on_screen(window, "guide-slides", cx));
    press(window, "escape", cx);
    press_around_the_guide(0, 24, window, &server, &engine, cx);
    press(window, "escape", cx);
    click(window, "guide-open", cx);
    for _ in 0..5 {
        click(window, "guide-next", cx);
    }
    wait_until(cx, "el recorrido", |cx| on_screen(window, "guide-card", cx));
    for n in 1..=24 {
        if !on_screen(window, "guide-card", cx) {
            break;
        }
        press(window, "tab", cx);
        press(window, "space", cx);
        assert!(cx.pending_prompt().is_none() && writes(&server).is_empty(), "recorrido, paso {n}: lo de debajo respondió");
    }
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

/// Rotura que atrapa: con un paquete, dejar ensayar sin las variables que pide
/// el manifiesto de la versión fijada, o no decir cuáles faltan.
#[gpui_kit::test]
fn a_pinned_package_blocks_the_rehearsal_and_names_the_missing_vars(cx: &mut TestAppContext) {
    let (_server, window, engine) = open_provision("admin", json!([]), true, pinned_package, cx);
    wait_until(cx, "lee el paquete", |cx| on_screen(window, "provision-playbook-swarm", cx));
    wait_until(cx, "dice qué falta", |cx| on_screen(window, "provision-why", cx) && label(window, "provision-why", cx).contains("domain"));
    click(window, "provision-run", cx);
    cx.run_until_parked();
    assert!(cx.pending_prompt().is_none(), "dejó ensayar sin las variables");
    assert!(engine.runs.lock().unwrap().is_empty());
    assert!(on_screen(window, "provision-config-field-domain", cx), "no hay campo para llenarla");
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

/// Roturas que atrapa: fijar una versión sin confirmar, o que mirar los
/// ejemplos de la guía le pida paquetes al servidor.
#[gpui_kit::test]
fn a_version_is_pinned_only_after_confirming_and_the_examples_ask_for_nothing(cx: &mut TestAppContext) {
    let (server, window, _engine) = open_provision("admin", json!([]), true, pinned_package, cx);
    wait_until(cx, "se ven las versiones", |cx| on_screen(window, "provision-package-version-3", cx));
    let packages = |server: &FakeServer| server.requests().iter().filter(|r| r.url.path().contains("provisioning-packages")).count();
    let asked = packages(&server);
    click(window, "guide-open", cx);
    for _ in 1..5 {
        click(window, "guide-next", cx);
    }
    press(window, "escape", cx);
    assert_eq!(packages(&server), asked);
    click(window, "provision-package-version-3", cx);
    click(window, "provision-pin", cx);
    cx.simulate_prompt_answer("Cancelar");
    cx.run_until_parked();
    assert!(writes(&server).is_empty(), "{:?}", writes(&server));
}

/// Roturas que atrapa: guardar en claro lo que el paquete declara secreto,
/// venga el nombre con `secret` o con `from`.
#[gpui_kit::test]
fn a_value_for_a_secret_variable_of_the_package_cannot_be_saved(cx: &mut TestAppContext) {
    for name in ["api_token", "admin_password"] {
        let (server, window, _) = open_provision("admin", json!([]), true, |server| {
            let version = json!({ "id": "v4", "seq": 4, "vars": { name: "made-up" }, "opRefs": {}, "source": "app", "createdByName": "Ana", "createdAt": "2026-11-20T10:00:00Z" });
            server.mount(Mock::given(method("GET")).and(path("/api/v1/servers/s1/config")).respond_with(ok(json!({ "current": version, "versions": [version] }))).with_priority(1));
            pinned_package(server);
        }, cx);
        wait_until(cx, "dice que es secreta", |cx| on_screen(window, "provision-config-secret", cx));
        assert!(label(window, "provision-config-secret", cx).contains(name));
        reveal(window, "server-body", "provision-secret-ref-0", cx);
        click(window, "provision-secret-ref-0", cx);
        type_text(window, "op://v/i/f", cx);
        cx.run_until_parked();
        reveal(window, "server-body", "provision-config-save", cx);
        click(window, "provision-config-save", cx);
        cx.run_until_parked();
        assert!(!writes(&server).iter().any(|(verb, _, _)| verb == "PUT"), "guardó el valor de una secreta");
        cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
    }
}

/// Roturas que atrapa: ofrecer «Correr ahora» sin lo obligatorio, o bajar el
/// paquete antes de mirarlo.
#[gpui_kit::test]
fn run_now_checks_the_variables_before_downloading_the_package(cx: &mut TestAppContext) {
    let (server, window, engine) = open_provision("member", json!([approved_for("h2")]), true, pinned_package, cx);
    wait_until(cx, "dice qué falta", |cx| on_screen(window, "request-missing-r1", cx));
    reveal(window, "server-body", "request-run-r1", cx);
    click(window, "request-run-r1", cx);
    cx.run_until_parked();
    assert!(cx.pending_prompt().is_none());
    assert!(engine.prepared.lock().unwrap().is_empty() && writes(&server).is_empty());
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

/// Rotura que atrapa: rechazar un pedido sin preguntar.
#[gpui_kit::test]
fn rejecting_a_request_asks_first(cx: &mut TestAppContext) {
    let (server, window, _) = open_provision("admin", json!([request_row("r1", "change", "awaiting_approval", json!([]))]), true, |_| {}, cx);
    server.mount(Mock::given(method("POST")).and(path("/api/v1/servers/s1/provisioning-requests/r1/decision")).respond_with(ok(request_row("r1", "change", "rejected", json!([])))));
    wait_until(cx, "llega la bandeja", |cx| on_screen(window, "request-reject-r1", cx));
    reveal(window, "server-body", "request-reject-r1", cx);
    click(window, "request-reject-r1", cx);
    cx.simulate_prompt_answer("Cancelar");
    cx.run_until_parked();
    assert!(writes(&server).is_empty(), "{:?}", writes(&server));
    click(window, "request-reject-r1", cx);
    cx.simulate_prompt_answer("Rechazar");
    wait_until(cx, "rechaza", |_| server.hits("/api/v1/servers/s1/provisioning-requests/r1/decision") == 1);
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

/// Rotura que atrapa: bajar el paquete sin decir que el servidor no se toca.
#[gpui_kit::test]
fn while_the_package_is_fetched_the_server_is_said_untouched(cx: &mut TestAppContext) {
    let (_server, window, engine) = open_provision("admin", json!([]), true, pinned_package_with_its_vars, cx);
    wait_until(cx, "lee el paquete", |cx| on_screen(window, "provision-playbook-swarm", cx));
    // Se suelta también si la prueba falla: si no, el hilo retenido la cuelga.
    struct Release(Arc<FakeEngine>);
    impl Drop for Release {
        fn drop(&mut self) {
            self.0.stall.store(false, std::sync::atomic::Ordering::SeqCst);
        }
    }
    engine.stall.store(true, std::sync::atomic::Ordering::SeqCst);
    let _release = Release(engine.clone());
    reveal(window, "server-body", "provision-run", cx);
    click(window, "provision-run", cx);
    cx.simulate_prompt_answer("Ensayar");
    wait_until(cx, "dice que prepara", |cx| on_screen(window, "provision-output-preparing", cx));
    assert!(label(window, "provision-output-preparing", cx).contains("El servidor todavía no se toca."));
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}
