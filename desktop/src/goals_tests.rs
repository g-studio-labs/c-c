// Las pruebas de las metas. Se incluyen en las de `workspace.rs` (con
// `include!`) para usar su servidor de mentira y sus ayudas. Ana (`u1`) es
// quien tiene la sesión.

fn stop_stream(cx: &mut TestAppContext) {
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

fn goal_json(id: &str, owner: &str, status: &str) -> serde_json::Value {
    json!({
        "id": id, "orgId": "o1", "spaceId": "a", "ref": format!("a-g{id}"), "seq": 1,
        "title": format!("Meta {id}"), "objective": "Cubrir las brechas", "sourceKind": "manual",
        "doneCriterion": "Todas las brechas cerradas", "ownerUserId": owner, "ownerName": "Dueña",
        "specPageId": "pg1", "status": status, "budgetUsd": 40.0, "spentUsd": 12.5, "wipPerReviewer": 5,
        "progress": { "total": 2, "pending": 1, "inProgress": 1, "resolved": 0, "closed": 0 },
        "createdAt": "2026-11-30T10:00:00Z", "updatedAt": "2026-11-30T10:00:00Z",
    })
}

fn piece_json(id: &str, edit: impl FnOnce(&mut serde_json::Value)) -> serde_json::Value {
    let mut piece = json!({
        "id": id, "ref": format!("a-{id}"), "title": format!("Pieza {id}"), "status": "pending", "autonomy": "auto",
        "touches": ["core/"], "blockedBy": [], "pullRequests": [], "spentUsd": 0.0,
    });
    edit(&mut piece);
    piece
}

fn detail_of(goal: serde_json::Value, pieces: Vec<serde_json::Value>) -> serde_json::Value {
    let mut detail = goal;
    detail["pieces"] = json!(pieces);
    detail["entries"] = json!([{ "id": "e1", "createdAt": "2026-11-30T10:00:00Z", "kind": "contract", "body": "La API devuelve 409 con el motivo", "authorId": "u1" }]);
    detail
}

/// El servidor de siempre más las metas del espacio `a` y el detalle de cada una.
fn goals_server(goals: Vec<(serde_json::Value, Vec<serde_json::Value>)>) -> FakeServer {
    let server = server();
    let list: Vec<serde_json::Value> = goals.iter().map(|(goal, _)| goal.clone()).collect();
    server.mount(Mock::given(method("GET")).and(path("/api/v1/goals")).and(query_param("space", "a")).respond_with(ok(json!(list))));
    for (goal, pieces) in goals {
        let route = format!("/api/v1/goals/{}", goal["id"].as_str().unwrap());
        server.mount(Mock::given(method("GET")).and(path(route)).respond_with(ok(detail_of(goal, pieces))));
    }
    server
}

fn open_goals_list(server: &FakeServer, first: &str, cx: &mut TestAppContext) -> AnyWindowHandle {
    server.install(cx);
    let window = open(cx);
    wait_until(cx, "el árbol llega", |cx| on_screen(window, "tree-a", cx));
    click(window, "panel-goals", cx);
    wait_until(cx, "salen las metas", |cx| on_screen(window, &format!("goals-goal-{first}"), cx));
    window
}

fn open_one_goal(window: AnyWindowHandle, id: &str, cx: &mut TestAppContext) {
    click(window, &format!("goals-goal-{id}"), cx);
    wait_until(cx, "sale la meta", |cx| on_screen(window, "goal-detail", cx) && label(window, "goal-title", cx) == format!("Meta {id}"));
}

/// «Activar» es sólo de su dueña, y sólo en una meta `specified`: el servidor
/// no deja pasar de borrador a en marcha.
///
/// Roturas que atrapa: el botón para quien no es dueño (el servidor contestaría
/// 403 y el botón diría que sí), para una meta ya activa o en borrador (409);
/// que dejara de salirle a la dueña.
#[gpui_kit::test]
fn the_activate_button_is_only_for_the_owner(cx: &mut TestAppContext) {
    let server = goals_server(vec![
        (goal_json("1", "u1", "specified"), vec![]),
        (goal_json("2", "u2", "specified"), vec![]),
        (goal_json("3", "u1", "active"), vec![]),
        (goal_json("4", "u1", "draft"), vec![]),
    ]);
    let window = open_goals_list(&server, "1", cx);

    open_one_goal(window, "1", cx);
    assert!(on_screen(window, "goal-activate", cx), "la dueña no ve «Activar»");
    click(window, "goal-back", cx);
    wait_until(cx, "vuelve la lista", |cx| on_screen(window, "goals-goal-2", cx));

    open_one_goal(window, "2", cx);
    assert!(!on_screen(window, "goal-activate", cx), "quien no es la dueña ve «Activar»");
    click(window, "goal-back", cx);
    wait_until(cx, "vuelve la lista", |cx| on_screen(window, "goals-goal-3", cx));

    open_one_goal(window, "3", cx);
    assert!(!on_screen(window, "goal-activate", cx), "una meta en marcha ofrece «Activar»");
    click(window, "goal-back", cx);
    wait_until(cx, "vuelve la lista", |cx| on_screen(window, "goals-goal-4", cx));

    open_one_goal(window, "4", cx);
    assert!(!on_screen(window, "goal-activate", cx), "una meta en borrador ofrece «Activar»");
    stop_stream(cx);
}

/// «Activar» pregunta enseñando el presupuesto y las piezas, y no manda nada
/// hasta que se acepta; cancelar no manda nada.
///
/// Roturas que atrapa: activar al primer clic (sin preguntar); una pregunta que
/// no dice cuánto se va a poder gastar ni qué piezas se abren; cancelar que
/// aun así activa; aceptar que no manda `active`.
#[gpui_kit::test]
fn activating_asks_with_the_budget_and_the_pieces_first(cx: &mut TestAppContext) {
    let pieces = vec![piece_json("p1", |_| {}), piece_json("p2", |p| p["status"] = json!("resolved"))];
    let server = goals_server(vec![(goal_json("1", "u1", "specified"), pieces)]);
    let activated = detail_of(goal_json("1", "u1", "active"), vec![]);
    server.mount(Mock::given(method("POST")).and(path("/api/v1/goals/1/status")).respond_with(ok(activated)));
    let window = open_goals_list(&server, "1", cx);
    open_one_goal(window, "1", cx);
    let posts = |server: &FakeServer| server.requests().iter().filter(|request| request.method.as_str() == "POST" && request.url.path() == "/api/v1/goals/1/status").count();

    click(window, "goal-activate", cx);
    assert_eq!(posts(&server), 0, "activó sin preguntar");
    assert_eq!(label(window, "goal-confirm-budget", cx), "Presupuesto: $40.00");
    assert_eq!(label(window, "goal-confirm-count", cx), "1 pieza abierta");
    click(window, "goal-confirm-no", cx);
    assert!(!on_screen(window, "goal-confirm", cx), "la pregunta no se cierra al cancelar");
    assert_eq!(posts(&server), 0, "cancelar activó la meta");

    click(window, "goal-activate", cx);
    click(window, "goal-confirm-yes", cx);
    wait_until(cx, "pide activarla", |_| posts(&server) == 1);
    let body: serde_json::Value = serde_json::from_slice(&server.requests().iter().find(|request| request.method.as_str() == "POST" && request.url.path() == "/api/v1/goals/1/status").unwrap().body).unwrap();
    assert_eq!(body, json!({ "status": "active" }));
    wait_until(cx, "ya no se ofrece", |cx| !on_screen(window, "goal-activate", cx) && label(window, "goal-status", cx) == "En marcha");
    stop_stream(cx);
}

/// Una fila por pieza: quién la tiene, su PR y su veredicto. Una pieza sin PR
/// lo dice, y una sin veredicto también.
///
/// Roturas que atrapa: perder a quién tiene la pieza (o llamar persona al
/// agente); no pintar el PR de una pieza que lo tiene, o pintar uno donde no
/// hay; un veredicto que no sale o sale en la pieza de al lado.
#[gpui_kit::test]
fn a_piece_row_shows_who_has_it_its_pull_request_and_its_verdict(cx: &mut TestAppContext) {
    let with_pr = piece_json("p1", |p| {
        p["status"] = json!("in_progress");
        p["claim"] = json!({ "userId": "u2", "name": "Diego", "session": "s-1", "role": "builder", "leaseUntil": "2099-01-01T00:00:00Z" });
        p["pullRequests"] = json!([{ "number": "12", "repo": "g-studio-labs/c-c", "url": "https://github.com/g-studio-labs/c-c/pull/12", "state": "open" }]);
        p["lastVerdict"] = json!({ "id": "e9", "createdAt": "2026-11-30T11:00:00Z", "kind": "verdict", "body": "PASA", "verdict": "PASA", "authorId": "u3" });
        p["reviewerUserId"] = json!("u1");
    });
    let without_pr = piece_json("p2", |p| p["autonomy"] = json!("manual"));
    let server = goals_server(vec![(goal_json("1", "u1", "active"), vec![with_pr, without_pr])]);
    let window = open_goals_list(&server, "1", cx);
    open_one_goal(window, "1", cx);

    assert_eq!(label(window, "goal-piece-holder-p1", cx), "agente de Diego (builder)");
    assert_eq!(label(window, "goal-piece-pr-p1-12", cx), "#12 · abierta");
    assert_eq!(label(window, "goal-piece-verdict-p1", cx), "Pasó");
    assert_eq!(label(window, "goal-piece-state-p1", cx), "En curso");
    assert!(on_screen(window, "goal-piece-lease-p1", cx));
    assert!(!on_screen(window, "goal-piece-nopr-p1", cx) && !on_screen(window, "goal-piece-noverdict-p1", cx));

    assert_eq!(label(window, "goal-piece-holder-p2", cx), "Nadie");
    assert!(on_screen(window, "goal-piece-nopr-p2", cx), "una pieza sin PR no lo dice");
    assert!(!on_screen(window, "goal-piece-pr-p2-12", cx), "el PR de una pieza en la de al lado");
    assert!(on_screen(window, "goal-piece-noverdict-p2", cx) && !on_screen(window, "goal-piece-verdict-p2", cx));
    assert_eq!(label(window, "goal-piece-state-p2", cx), "Espera a una persona");
    stop_stream(cx);
}

/// La lista dice por meta su dueño, su avance y su presupuesto gastado.
///
/// Roturas que atrapa: una lista que no dice quién es dueño; un avance sin el
/// total; el gasto sin el tope.
#[gpui_kit::test]
fn the_list_says_owner_progress_and_spend(cx: &mut TestAppContext) {
    let server = goals_server(vec![(goal_json("1", "u1", "active"), vec![])]);
    let window = open_goals_list(&server, "1", cx);
    assert_eq!(label(window, "goals-owner-1", cx), "Dueño: Dueña");
    assert_eq!(label(window, "goals-progress-1", cx), "0 de 2 hechas");
    assert_eq!(label(window, "goals-budget-1", cx), "$12.50 de $40.00");
    assert_eq!(label(window, "goals-status-1", cx), "En marcha");
    stop_stream(cx);
}
