//! La voz contra un servidor de mentira y un motor de mentira. Cada prueba
//! dice la rotura que atrapa, comprobada rompiendo el código (`/mutar`).

#[path = "support/envelope.rs"]
mod envelope;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cac_core::{voice_tiles, GuestEntry, Config, Core, Locale, Publishing, ScreenSource, ScreenSources, ServerEvent, Session, Storage, VideoSource, VoiceEngine, VoiceEvent, VoiceFocus, VoiceFuture, VoiceLayout, VoicePhase, VoiceState};
use serde_json::{json, Value};
use wiremock::matchers::{method, path, path_regex, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[path = "support/gated.rs"]
mod gated;
use gated::{Gate, GatedProxy};

#[derive(Default)]
struct MemoryStorage(Mutex<HashMap<String, String>>);

impl Storage for MemoryStorage {
    fn get(&self, key: &str) -> Option<String> {
        self.0.lock().unwrap().get(key).cloned()
    }
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        self.0.lock().unwrap().insert(key.into(), value.into());
        Ok(())
    }
    fn remove(&self, key: &str) {
        self.0.lock().unwrap().remove(key);
    }
}

struct Quiet;

impl cac_core::Listener for Quiet {
    fn session_changed(&self, _session: Option<Session>) {}
}

/// Un motor que apunta lo que se le pide. `join` tarda lo que diga `delay`.
#[derive(Default)]
struct FakeEngine {
    calls: Mutex<Vec<String>>,
    delay: Mutex<Duration>,
    fail: Mutex<Option<String>>,
    /// Lo que se le dijo de mirar el vídeo, aparte de `calls`.
    video: Mutex<Vec<bool>>,
    /// Lo que contesta a `screen_sources`.
    sources: Mutex<ScreenSources>,
    /// Entra sin micrófono: mientras entra le cuenta al core este motivo,
    /// como el motor de verdad por su `EventSink`.
    no_mic: Mutex<Option<(Core, String)>>,
}

impl FakeEngine {
    fn log(&self, line: impl Into<String>) {
        self.calls.lock().unwrap().push(line.into());
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl VoiceEngine for FakeEngine {
    fn join(&self, url: String, token: String, noise: bool) -> VoiceFuture<Result<String, String>> {
        self.log(format!("join {url} {token} noise={noise}"));
        let delay = *self.delay.lock().unwrap();
        let fail = self.fail.lock().unwrap().clone();
        let no_mic = self.no_mic.lock().unwrap().clone();
        Box::pin(async move {
            tokio::time::sleep(delay).await;
            if let Some((core, code)) = no_mic {
                core.voice().engine_event(VoiceEvent::MicUnavailable { code });
            }
            match fail {
                Some(code) => Err(code),
                None => Ok("u1".to_string()),
            }
        })
    }
    fn leave(&self) -> VoiceFuture<()> {
        self.log("leave");
        Box::pin(async {})
    }
    fn set_mic(&self, on: bool) {
        self.log(format!("mic {on}"));
    }
    fn set_deaf(&self, on: bool) {
        self.log(format!("deaf {on}"));
    }
    fn set_noise_suppression(&self, on: bool) {
        self.log(format!("noise {on}"));
    }
    fn watch_video(&self, on: bool) {
        self.video.lock().unwrap().push(on);
    }
    fn set_camera(&self, on: bool) {
        self.log(format!("camera {on}"));
    }
    fn screen_sources(&self) -> ScreenSources {
        self.sources.lock().unwrap().clone()
    }
    fn share_screen(&self, source: Option<ScreenSource>) {
        self.log(format!("share {}", source.map(|s| s.id).unwrap_or_else(|| "system".into())));
    }
    fn stop_share(&self) {
        self.log("stop share");
    }
}

fn source(id: &str) -> ScreenSource {
    ScreenSource { id: id.into(), title: format!("Fuente {id}") }
}

struct Rig {
    server: MockServer,
    _proxy: Option<GatedProxy>,
    core: Core,
    engine: Arc<FakeEngine>,
    storage: Arc<MemoryStorage>,
}

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(envelope::envelope(&data))
}

fn token(space: &str) -> Value {
    json!({ "url": "wss://sfu", "token": format!("t-{space}"), "room": format!("voice:{space}"), "orgId": "o1", "spaceName": format!("Canal {space}") })
}

/// Cuánto suena un timbre en estas pruebas.
const RING_FOR: Duration = Duration::from_millis(150);

/// Lo que se le dijo al motor del audio, en orden.
fn audio(rig: &Rig) -> Vec<String> {
    rig.engine.calls().into_iter().filter(|call| call.starts_with("mic ") || call.starts_with("deaf ")).collect()
}

/// Las salas a las que se entró o de las que se salió, sin lo del audio.
fn rooms(rig: &Rig) -> Vec<String> {
    rig.engine.calls().into_iter().filter(|call| call.starts_with("join ") || call == "leave").collect()
}

async fn rig() -> Rig {
    rig_polling_every(Duration::from_millis(60)).await
}

async fn rig_polling_every(every: Duration) -> Rig {
    rig_with(every, false).await
}

/// Con un proxy delante que retiene las respuestas que la prueba pida.
async fn rig_through_gate() -> Rig {
    rig_with(Duration::from_millis(60), true).await
}

async fn rig_with(every: Duration, gated: bool) -> Rig {
    let server = MockServer::start().await;
    let org = json!({ "id": "o1", "name": "Org", "slug": "o1", "role": "member", "memberCount": 2, "createdAt": "2026-06-09T12:00:00Z" });
    Mock::given(method("GET")).and(path("/api/v1/organizations/")).respond_with(ok(json!([org]))).mount(&server).await;
    for space in ["a", "b"] {
        Mock::given(method("POST")).and(path(format!("/api/v1/task-spaces/{space}/voice/token"))).respond_with(ok(token(space))).mount(&server).await;
    }
    let meet = json!({ "url": "wss://sfu", "token": "t-meet", "room": "meet:m1", "orgId": "o1", "spaceId": "a", "inviteId": "m1", "title": "Con el cliente", "sessionId": "cs1" });
    Mock::given(method("POST")).and(path("/api/v1/call-invites/m1/voice/token")).respond_with(ok(meet)).mount(&server).await;
    Mock::given(method("POST")).and(path_regex(r"/voice/ring$")).respond_with(ok(json!({ "ringId": "r1" }))).mount(&server).await;
    Mock::given(method("DELETE")).and(path_regex(r"/ring/")).respond_with(ok(json!(null))).mount(&server).await;
    Mock::given(method("GET"))
        .and(path("/api/v1/chat/voice-presence"))
        .respond_with(ok(json!({ "a": [{ "identity": "u2", "name": "Luis" }] })))
        .mount(&server)
        .await;

    let proxy = gated.then(|| GatedProxy::start(server.uri()));
    let mut config = Config::new(proxy.as_ref().map_or_else(|| server.uri(), GatedProxy::uri));
    config.voice_presence_every = every;
    config.ring_for = RING_FOR;
    config.guest_chat_every = Duration::from_millis(40);
    let storage = Arc::new(MemoryStorage::default());
    let core = Core::new(config, storage.clone(), Arc::new(Quiet)).unwrap();
    let ana = serde_json::from_value(json!({ "id": "u1", "username": "ana", "name": "Ana Ruiz" })).unwrap();
    core.sign_in(ana, "access".into(), "refresh".into()).unwrap();
    core.orgs().load().await;
    let engine = Arc::new(FakeEngine::default());
    core.set_voice_engine(engine.clone());
    Rig { server, _proxy: proxy, core, engine, storage }
}

fn state(rig: &Rig) -> VoiceState {
    rig.core.voice().state()
}

async fn requests(server: &MockServer, verb: &str, route: &str) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|request| request.method.as_str() == verb && request.url.path() == route)
        .map(|request| serde_json::from_slice(&request.body).unwrap_or(Value::Null))
        .collect()
}

async fn asked(server: &MockServer) -> usize {
    server.received_requests().await.unwrap().iter().filter(|request| request.url.path() == "/api/v1/chat/voice-presence").count()
}

async fn until_asked(server: &MockServer, wanted: usize, what: &str) {
    for _ in 0..300 {
        if asked(server).await >= wanted {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no llegó: {what}");
}

async fn wait_until(what: &str, mut check: impl FnMut() -> bool) {
    for _ in 0..200 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no llegó: {what}");
}

fn event(name: &str, data: Value) -> ServerEvent {
    ServerEvent { event: name.into(), data: data.to_string() }
}

/// Entrar pide el pase del canal, abre la sala mientras conecta y conecta con
/// él; lo que cuenta el motor pone a la gente, quién habla y quién está mudo;
/// quien se va sale de todo eso.
///
/// Roturas que atrapa: no abrir la sala hasta conectar; olvidar a quien se
/// fue en la lista de los que hablan o de los mudos; apuntar dos veces a la
/// misma persona; pasar la supresión de ruido que no es.
#[tokio::test]
async fn joining_a_channel_fills_the_room() {
    let rig = rig().await;
    *rig.engine.delay.lock().unwrap() = Duration::from_millis(80);
    let voice = rig.core.voice();
    let joining = tokio::spawn(async move { voice.join_channel("a", None, None).await });
    wait_until("la sala abierta mientras conecta", || state(&rig).phase == VoicePhase::Joining).await;
    assert!(state(&rig).stage_open);
    joining.await.unwrap();

    let now = state(&rig);
    assert_eq!((now.phase, now.space_id.as_deref(), now.me.as_deref(), now.mic), (VoicePhase::In, Some("a"), Some("u1"), true));
    assert_eq!(now.space_name.as_deref(), Some("Canal a"), "el nombre que da el pase si la lista no lo sabe");
    assert_eq!(rig.engine.calls(), ["join wss://sfu t-a noise=true", "deaf false", "mic true"], "el micrófono se abre al terminar de entrar");

    let voice = rig.core.voice();
    voice.engine_event(VoiceEvent::Joined { identity: "u2".into(), name: "Luis".into() });
    voice.engine_event(VoiceEvent::Joined { identity: "u2".into(), name: "Luis".into() });
    voice.engine_event(VoiceEvent::Muted { identity: "u2".into(), muted: true });
    voice.engine_event(VoiceEvent::Speaking { identities: vec!["u2".into()] });
    voice.engine_event(VoiceEvent::Latency { ms: 42 });
    let now = state(&rig);
    assert_eq!(now.people.len(), 1);
    assert_eq!((now.muted.get("u2"), now.speaking.clone(), now.latency_ms), (Some(&true), vec!["u2".to_string()], Some(42)));

    voice.engine_event(VoiceEvent::Left { identity: "u2".into() });
    let now = state(&rig);
    assert!(now.people.is_empty() && now.speaking.is_empty() && now.muted.is_empty());
}

/// Lo que se elige mientras conecta vale al entrar: silenciado, o sordo.
///
/// Roturas que atrapa: abrir el micrófono al terminar de conectar sin mirar
/// lo elegido; que la sala diga una cosa y el motor haga otra; perder la
/// sordera; que tu recuadro no salga mudo.
#[tokio::test]
async fn what_you_choose_while_connecting_holds_once_inside() {
    for deafen in [false, true] {
        let rig = rig().await;
        *rig.engine.delay.lock().unwrap() = Duration::from_millis(80);
        let voice = rig.core.voice();
        let joining = tokio::spawn(async move { voice.join_channel("a", None, None).await });
        wait_until("conectando", || rig.engine.calls().len() == 1).await;
        if deafen {
            rig.core.voice().toggle_deaf();
        } else {
            rig.core.voice().toggle_mic();
        }
        joining.await.unwrap();

        let now = state(&rig);
        assert_eq!((now.phase, now.mic, now.deaf), (VoicePhase::In, false, deafen));
        assert_eq!(now.muted.get("u1"), Some(&true), "tu recuadro sale mudo");
        assert_eq!(audio(&rig), [format!("deaf {deafen}"), "mic false".to_string()], "y al motor nunca se le pide abrirlo");

        rig.core.voice().toggle_mic();
        assert_eq!(audio(&rig).last().unwrap(), "mic true", "abrirlo sigue siendo un gesto tuyo");
    }
}

/// Quien se silenció sigue silenciado al pasar a otra sala, y al volver tras
/// una que se cayó o no conectó. Colgar a mano sí lo olvida.
///
/// Roturas que atrapa: abrir el micrófono al cambiar de sala, al seguir una
/// mudanza o al reintentar; arrastrarlo para siempre a la siguiente llamada.
#[tokio::test]
async fn muting_yourself_outlives_the_room() {
    let rig = rig().await;
    let voice = rig.core.voice();
    voice.join_channel("a", None, None).await;
    voice.toggle_deaf();
    voice.join_channel("b", None, None).await;
    assert_eq!((state(&rig).mic, state(&rig).deaf), (false, true), "al cambiar de canal");
    voice.join_meeting("m1").await;
    assert_eq!((state(&rig).mic, state(&rig).deaf), (false, true), "al pasar a una reunión");

    voice.engine_event(VoiceEvent::Disconnected { reason: "SignalClose".into() });
    voice.join_channel("a", None, None).await;
    assert!(!state(&rig).mic, "al volver tras un corte");

    *rig.engine.fail.lock().unwrap() = Some("voice-connect".into());
    voice.join_channel("b", None, None).await;
    *rig.engine.fail.lock().unwrap() = None;
    voice.join_channel("b", None, None).await;
    assert!(!state(&rig).mic, "al reintentar una que no conectó");
    assert_eq!(audio(&rig).iter().filter(|call| *call == "mic true").count(), 1, "sólo la primera entrada lo abrió");

    voice.leave().await;
    voice.join_channel("a", None, None).await;
    assert!(state(&rig).mic, "colgar acaba la llamada, y con ella lo elegido");
}

/// Dejar de ver la app apaga tu cámara, encendida o arrancando, y se dice.
/// Vuelve sólo si la enciendes tú.
///
/// Roturas que atrapa: que siga encendida; no decirlo; que un «encendida»
/// que se cruza la dé por buena sin que el motor la apague; decirlo sin que
/// hubiera cámara; que el aviso se quede al encenderla, o que se encienda
/// sola.
#[tokio::test]
async fn a_camera_nobody_is_looking_at_turns_off() {
    let rig = rig().await;
    let voice = rig.core.voice();
    voice.join_channel("a", None, None).await;
    voice.pause_camera();
    assert!(!state(&rig).camera_paused && !rig.engine.calls().iter().any(|call| call.starts_with("camera")), "sin cámara no hay nada que apagar");

    for started in [false, true] {
        voice.toggle_camera();
        assert!(!state(&rig).camera_paused, "encenderla quita el aviso");
        if started {
            voice.engine_event(own("u1", VideoSource::Camera, true));
        }
        voice.pause_camera();
        let now = state(&rig);
        assert_eq!((now.camera, now.camera_paused, now.cameras.len()), (Publishing::Off, true, 0));
        assert_eq!(rig.engine.calls().last().unwrap(), "camera false");
    }
}

/// Dos timbres seguidos: cada botón es del timbre que enseñaba.
///
/// Roturas que atrapa: entrar a la sala del que llegó después; rechazar al
/// que no se vio; llevarse la tarjeta del otro.
#[tokio::test]
async fn each_ring_button_is_for_the_ring_it_showed() {
    let rig = rig().await;
    let ring = |space: &str, from: &str| {
        let expires = (chrono::Utc::now() + chrono::Duration::seconds(30)).to_rfc3339();
        event("voice.ring", json!({ "ringId": format!("r-{space}-{from}"), "spaceId": space, "orgId": "o1", "spaceName": "Canal", "from": { "id": from, "name": "Luis" }, "expiresAt": expires }))
    };
    rig.core.stream().deliver(ring("a", "u2"));
    let seen = state(&rig).incoming.unwrap();
    rig.core.stream().deliver(ring("b", "u3"));

    rig.core.voice().decline_ring(seen.clone()).await;
    assert_eq!(requests(&rig.server, "POST", "/api/v1/task-spaces/a/voice/ring/u2/decline").await.len(), 1);
    assert_eq!(state(&rig).incoming.map(|ring| ring.space_id).as_deref(), Some("b"), "el otro sigue sonando");

    rig.core.voice().accept_ring(seen).await;
    let now = state(&rig);
    assert_eq!((now.phase, now.space_id.as_deref()), (VoicePhase::In, Some("a")));
    assert_eq!(now.incoming.map(|ring| ring.space_id).as_deref(), Some("b"));
}

/// Ensordecer silencia también el micrófono, y quitarlo no lo reabre.
///
/// Roturas que atrapa: que quitar la sordera devuelva el micrófono (volver
/// hablando sin querer); que ensordecer deje el micrófono abierto; que tu
/// recuadro no salga mudo.
#[tokio::test]
async fn undeafening_does_not_reopen_the_mic() {
    let rig = rig().await;
    rig.core.voice().join_channel("a", None, None).await;
    rig.core.voice().toggle_deaf();
    let now = state(&rig);
    assert!(now.deaf && !now.mic);
    assert_eq!(now.muted.get("u1"), Some(&true));
    rig.core.voice().toggle_deaf();
    let now = state(&rig);
    assert!(!now.deaf && !now.mic, "el micrófono sigue cerrado");
    assert_eq!(audio(&rig)[2..], ["deaf true", "mic false", "deaf false", "mic false"]);

    rig.core.voice().toggle_mic();
    assert!(state(&rig).mic);
    assert_eq!(rig.engine.calls().last().unwrap(), "mic true");
}

/// Una sala a la vez: entrar en otra sale de la primera, y volver a pulsar
/// la misma no reconecta.
///
/// Roturas que atrapa: dos salas abiertas; reconectar la misma (cortaría la
/// conversación para dejarla igual).
#[tokio::test]
async fn one_room_at_a_time() {
    let rig = rig().await;
    rig.core.voice().join_channel("a", None, None).await;
    rig.core.voice().join_channel("a", None, None).await;
    assert_eq!(rooms(&rig), ["join wss://sfu t-a noise=true"]);
    rig.core.voice().join_channel("b", None, None).await;
    assert_eq!(rooms(&rig), ["join wss://sfu t-a noise=true", "leave", "join wss://sfu t-b noise=true"]);
    assert_eq!(state(&rig).space_id.as_deref(), Some("b"));
}

/// Si se sale mientras conecta, la conexión que llega tarde se cuelga y no
/// deja la llamada por dentro.
///
/// Rotura que atrapa: quitar el turno de la entrada (quedaría un micrófono
/// abierto en una sala que la pantalla dice que dejaste).
#[tokio::test]
async fn a_late_connection_is_hung_up() {
    let rig = rig().await;
    *rig.engine.delay.lock().unwrap() = Duration::from_millis(150);
    let voice = rig.core.voice();
    let joining = tokio::spawn(async move { voice.join_channel("a", None, None).await });
    wait_until("conectando", || rig.engine.calls().len() == 1).await;
    rig.core.voice().leave().await;
    joining.await.unwrap();
    assert_eq!(state(&rig).phase, VoicePhase::Out);
    assert_eq!(rig.engine.calls().iter().filter(|call| *call == "leave").count(), 2, "salir, y colgar la que llegó tarde");
}

/// Un fallo del motor se dice con su etiqueta y de qué canal es, y un corte
/// del servidor con su motivo.
///
/// Roturas que atrapa: perder de qué canal es el error (el botón de cada
/// canal se pintaría en rojo); seguir «dentro» tras un corte; enseñar el
/// motivo crudo de LiveKit; no soltar el motor cuando entrar falla (se
/// quedaría con lo que hubiera abierto).
#[tokio::test]
async fn failures_say_what_and_where() {
    let rig = rig().await;
    *rig.engine.fail.lock().unwrap() = Some("voice-no-mic".into());
    rig.core.voice().join_channel("a", None, None).await;
    let now = state(&rig);
    assert_eq!(now.phase, VoicePhase::Out);
    let error = now.error.unwrap();
    assert_eq!((error.code.as_str(), error.space_id.as_deref()), ("voice-no-mic", Some("a")));
    assert_eq!(rooms(&rig), ["join wss://sfu t-a noise=true", "leave"], "the engine lets go of what it opened");

    *rig.engine.fail.lock().unwrap() = None;
    rig.core.voice().join_channel("b", None, None).await;
    assert!(state(&rig).error.is_none(), "entrar limpia el fallo anterior");
    rig.core.voice().engine_event(VoiceEvent::Recording { active: true, id: "rec1".into(), by: "Luis".into(), since: "2026-11-19T10:00:00Z".into() });
    assert_eq!(state(&rig).recording.unwrap().by, "Luis");
    rig.core.voice().engine_event(VoiceEvent::Disconnected { reason: "DuplicateIdentity".into() });
    let now = state(&rig);
    assert_eq!(now.phase, VoicePhase::Out);
    assert!(now.recording.is_none(), "el punto rojo se va con la llamada");
    assert_eq!(now.error.unwrap().code, "voice-joined-elsewhere");
    wait_until("el motor suelta el micrófono", || rig.engine.calls().last().map(String::as_str) == Some("leave")).await;
    rig.core.voice().engine_event(VoiceEvent::Joined { identity: "u9".into(), name: "Nadie".into() });
    assert!(state(&rig).people.is_empty(), "fuera de la sala no se escucha al motor");
}

/// Si la llamada del canal se acaba de mudar a una reunión, el pase lo dice y
/// se entra a la reunión. Y si se muda estando dentro, se va detrás, salvo
/// quien la mudó.
///
/// Roturas que atrapa: entrar al canal vacío; no seguir la mudanza; seguirla
/// también quien la hizo; seguir una de otro canal.
#[tokio::test]
async fn a_moved_call_is_followed() {
    let rig = rig().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/task-spaces/c/voice/token"))
        .respond_with(ok(json!({ "url": "wss://sfu", "token": "t-c", "room": "voice:c", "orgId": "o1", "spaceName": "c", "movedTo": { "inviteId": "m1", "title": "Con el cliente" } })))
        .mount(&rig.server)
        .await;
    rig.core.voice().join_channel("c", None, None).await;
    let now = state(&rig);
    assert_eq!((now.meet_id.as_deref(), now.space_id.as_deref(), now.title.as_deref()), (Some("m1"), None, Some("Con el cliente")));
    assert_eq!(now.meet_space_id.as_deref(), Some("a"));
    assert_eq!(now.moved.unwrap().invite_id, "m1");
    assert_eq!(rooms(&rig).last().unwrap(), "join wss://sfu t-meet noise=true");

    rig.core.voice().clear_moved();
    rig.core.voice().join_channel("a", None, None).await;
    let moved = |actor: &str, space: &str| event("voice.moved", json!({ "spaceId": space, "inviteId": "m1", "title": "Con el cliente", "actorId": actor }));
    rig.core.stream().deliver(moved("u1", "a"));
    rig.core.stream().deliver(moved("u2", "b"));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(state(&rig).space_id.as_deref(), Some("a"), "ni la mía ni la de otro canal");
    rig.core.stream().deliver(moved("u2", "a"));
    wait_until("detrás de la mudanza", || state(&rig).meet_id.as_deref() == Some("m1") && state(&rig).phase == VoicePhase::In).await;
}

/// Quién anda por los canales se pregunta sólo mientras alguien mira, de la
/// organización que se mira.
///
/// Roturas que atrapa: preguntar sin nadie mirando; no parar al dejar de
/// mirar; parar cuando aún mira otro; preguntar sin decir de qué
/// organización.
#[tokio::test]
async fn occupancy_is_asked_only_while_watched() {
    let rig = rig().await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(asked(&rig.server).await, 0, "nadie mira");

    let first = rig.core.voice().watch_occupancy();
    let second = rig.core.voice().watch_occupancy();
    wait_until("la ocupación", || state(&rig).occupancy.get("a").is_some_and(|peers| peers[0].name == "Luis")).await;
    until_asked(&rig.server, 3, "cada poco").await;
    let while_watching = asked(&rig.server).await;
    drop(first);
    until_asked(&rig.server, while_watching + 1, "otro sigue mirando").await;
    drop(second);
    let stopped = asked(&rig.server).await;
    tokio::time::sleep(Duration::from_millis(250)).await;
    // La pregunta que ya había salido puede llegar todavía: parar es no
    // hacer más, no deshacer la que va de camino.
    assert!(asked(&rig.server).await <= stopped + 1, "nadie mira: se para");
    let queries: Vec<String> = rig.server.received_requests().await.unwrap().iter().filter(|r| r.url.path() == "/api/v1/chat/voice-presence").map(|r| r.url.query().unwrap_or_default().to_string()).collect();
    assert!(queries.iter().all(|query| query == "orgId=o1"));
}

/// Llamar a alguien: suena, se rinde a su hora, y colgar le calla el
/// teléfono. Si dice que no, queda «no contestó».
///
/// Roturas que atrapa: no rendirse nunca (el servidor no guarda el timbre);
/// salir de la sala dejándole sonar; llamar al canal desde una reunión; que
/// un rechazo borre la fila en vez de decir «no contestó».
#[tokio::test]
async fn ringing_someone_gives_up_and_hangs_up() {
    let rig = rig().await;
    rig.core.voice().join_channel("a", None, None).await;
    let rang_at = std::time::Instant::now();
    rig.core.voice().ring("u2", "Luis").await;
    let outgoing = state(&rig).outgoing.unwrap();
    // Si la máquina tardó más que el timbre en llegar aquí, ya se rindió con
    // razón: sólo se puede decir que aún suena dentro de su plazo.
    if rang_at.elapsed() < RING_FOR {
        assert!(!outgoing.unanswered, "se rindió en el acto");
    }
    assert_eq!(outgoing.name, "Luis");
    assert_eq!(requests(&rig.server, "POST", "/api/v1/task-spaces/a/voice/ring").await, [json!({ "userId": "u2" })]);
    wait_until("no contestó", || state(&rig).outgoing.is_some_and(|ring| ring.unanswered)).await;

    rig.core.voice().ring("u2", "Luis").await;
    rig.core.stream().deliver(event("voice.ring.cancel", json!({ "spaceId": "a", "from": "u2" })));
    assert!(state(&rig).outgoing.unwrap().unanswered, "dijo que no");

    rig.core.voice().ring("u3", "Eva").await;
    rig.core.voice().leave().await;
    assert_eq!(requests(&rig.server, "DELETE", "/api/v1/task-spaces/a/voice/ring/u3").await.len(), 1, "salir le calla el teléfono");
    assert!(state(&rig).outgoing.is_none());
}

/// Si la persona a quien llamas aparece en la sala, contestó: entre como
/// entre, y aunque el servidor no diga nada (no tiene un «contestado» que
/// mandar). Si no entra, sigue diciendo «no contestó» a su hora.
///
/// Roturas que atrapa: que el `Joined` de quien llamabas no cierre el timbre
/// (el tono sigue y a los 20 s sale «no contestó» con la persona dentro, la
/// captura de command-and-control-588); que lo cierre el de cualquiera; que
/// un «no contestó» ya puesto se quede aunque entre después.
#[tokio::test]
async fn whoever_you_ring_answers_by_showing_up_in_the_room() {
    let rig = rig().await;
    let voice = rig.core.voice();
    voice.join_channel("a", None, None).await;

    voice.ring("u2", "Luis").await;
    voice.engine_event(VoiceEvent::Joined { identity: "u3".into(), name: "Eva".into() });
    assert!(state(&rig).outgoing.is_some(), "entró otra persona: sigue llamando");
    voice.engine_event(VoiceEvent::Joined { identity: "u2".into(), name: "Luis".into() });
    let now = state(&rig);
    assert!(now.outgoing.is_none(), "entró a quien llamabas: contestó");
    assert_eq!(cac_core::ring_tone_now(&now), None, "y el tono calla");
    assert!(now.people.iter().any(|peer| peer.identity == "u2"), "y está en la sala");

    // Llamar de nuevo y que el reloj se rinda: si entra tarde, también contestó.
    voice.engine_event(VoiceEvent::Left { identity: "u2".into() });
    voice.ring("u2", "Luis").await;
    wait_until("no contestó, sin entrar", || state(&rig).outgoing.is_some_and(|ring| ring.unanswered)).await;
    voice.engine_event(VoiceEvent::Joined { identity: "u2".into(), name: "Luis".into() });
    assert!(state(&rig).outgoing.is_none(), "entró tarde: ya no es «no contestó»");

    // Llamar a quien ya está dentro (la lista se abrió antes de que entrara):
    // ni suena ni sale «no contestó».
    voice.ring("u2", "Luis").await;
    assert!(state(&rig).outgoing.is_none(), "ya está en la sala");
    assert!(requests(&rig.server, "POST", "/api/v1/task-spaces/a/voice/ring").await.len() == 2, "y no se le llama");
}

/// El servidor dice que contestó (pidió el pase para entrar) antes de que se
/// le vea en la sala, o aunque el `Joined` no llegue nunca.
///
/// Roturas que atrapa: no escuchar el «contestado» del servidor; que cierre el
/// timbre el «contestado» de otra persona, o de otra sala (un canal distinto,
/// o una reunión que cuelga del mismo canal).
#[tokio::test]
async fn the_server_saying_answered_stops_the_ring() {
    let rig = rig().await;
    let voice = rig.core.voice();
    voice.join_channel("a", None, None).await;
    voice.ring("u2", "Luis").await;
    let answered = |data: Value| rig.core.stream().deliver(event("voice.ring.answered", data));
    answered(json!({ "spaceId": "a", "userId": "u3" }));
    assert!(state(&rig).outgoing.is_some(), "entró otra persona");
    answered(json!({ "spaceId": "b", "userId": "u2" }));
    assert!(state(&rig).outgoing.is_some(), "entró a otro canal");
    answered(json!({ "spaceId": "a", "inviteId": "m1", "userId": "u2" }));
    assert!(state(&rig).outgoing.is_some(), "entró a una reunión del canal, no a esta sala");
    answered(json!({ "spaceId": "a", "userId": "u2" }));
    let now = state(&rig);
    assert!(now.outgoing.is_none(), "contestó, aunque aún no se le vea en la sala");
    assert_eq!(cac_core::ring_tone_now(&now), None);
}

/// Entraste a la sala desde otro dispositivo tuyo: la tarjeta de te llaman se
/// quita aquí también, sin esperar a que caduque. Sólo la de esa sala.
///
/// Roturas que atrapa: no escuchar `voice.ring.answered` (el escritorio de al
/// lado sigue sonando los 20 s); que entrar a un canal calle el timbre de una
/// reunión que cuelga de él, o al revés; que calle el de otro canal.
#[tokio::test]
async fn entering_on_another_device_silences_this_one() {
    let rig = rig().await;
    let expires = (chrono::Utc::now() + chrono::Duration::seconds(30)).to_rfc3339();
    let channel = event("voice.ring", json!({ "ringId": "r-a", "spaceId": "a", "orgId": "o1", "spaceName": "Canal", "from": { "id": "u2", "name": "Luis" }, "expiresAt": expires }));
    let meeting = event("voice.ring", json!({ "ringId": "r-m", "spaceId": "a", "orgId": "o1", "spaceName": "Canal", "from": { "id": "u2", "name": "Luis" }, "expiresAt": expires, "inviteId": "m1", "title": "Con el cliente" }));

    rig.core.stream().deliver(channel);
    rig.core.stream().deliver(event("voice.ring.answered", json!({ "spaceId": "b" })));
    assert!(state(&rig).incoming.is_some(), "entraste a otro canal");
    rig.core.stream().deliver(event("voice.ring.answered", json!({ "spaceId": "a", "inviteId": "m1" })));
    assert!(state(&rig).incoming.is_some(), "entraste a la reunión, no al canal");
    rig.core.stream().deliver(event("voice.ring.answered", json!({ "spaceId": "a" })));
    assert!(state(&rig).incoming.is_none(), "entraste a ese canal en otro dispositivo");

    rig.core.stream().deliver(meeting);
    rig.core.stream().deliver(event("voice.ring.answered", json!({ "spaceId": "a" })));
    assert!(state(&rig).incoming.is_some(), "entraste al canal, no a la reunión");
    rig.core.stream().deliver(event("voice.ring.answered", json!({ "spaceId": "a", "inviteId": "m1" })));
    assert!(state(&rig).incoming.is_none(), "entraste a esa reunión en otro dispositivo");
}

/// Te llaman: la tarjeta sale, se va sola a su hora, y no sale si ya estás en
/// esa sala. Aceptar entra (aunque sea otra organización); rechazar se lo
/// dice a quien llamaba.
///
/// Roturas que atrapa: una tarjeta que te invita a donde ya estás; una que no
/// caduca si nadie cancela; aceptar sin entrar; rechazar sin avisar; colgar
/// el timbre de otro.
#[tokio::test]
async fn being_rung() {
    let rig = rig().await;
    let ring = |space: &str, from: &str, secs: i64| {
        let expires = (chrono::Utc::now() + chrono::Duration::milliseconds(secs)).to_rfc3339();
        event("voice.ring", json!({ "ringId": format!("r-{space}-{from}"), "spaceId": space, "orgId": "o1", "spaceName": "Canal", "from": { "id": from, "name": "Luis" }, "expiresAt": expires }))
    };
    let rung_at = std::time::Instant::now();
    rig.core.stream().deliver(ring("a", "u2", 150));
    // Dentro de su plazo, la tarjeta está; pasado (una máquina lenta), ya
    // caducó con razón.
    let incoming = state(&rig).incoming;
    if rung_at.elapsed() < Duration::from_millis(150) {
        assert_eq!(incoming.map(|ring| ring.from.id).as_deref(), Some("u2"));
    }
    wait_until("caduca", || state(&rig).incoming.is_none()).await;

    rig.core.stream().deliver(ring("a", "u2", 5_000));
    rig.core.stream().deliver(event("voice.ring.cancel", json!({ "spaceId": "a", "from": "u3" })));
    assert!(state(&rig).incoming.is_some(), "la cancelación de otro no la calla");
    rig.core.stream().deliver(event("voice.ring.cancel", json!({ "spaceId": "a", "from": "u2" })));
    assert!(state(&rig).incoming.is_none(), "colgó quien llamaba");

    rig.core.stream().deliver(ring("b", "u2", 5_000));
    rig.core.voice().decline_ring(state(&rig).incoming.unwrap()).await;
    assert_eq!(requests(&rig.server, "POST", "/api/v1/task-spaces/b/voice/ring/u2/decline").await.len(), 1);
    assert!(state(&rig).incoming.is_none());

    rig.core.stream().deliver(ring("a", "u2", 5_000));
    rig.core.voice().accept_ring(state(&rig).incoming.unwrap()).await;
    let now = state(&rig);
    assert_eq!((now.phase, now.space_id.as_deref(), now.incoming.is_none()), (VoicePhase::In, Some("a"), true));

    rig.core.stream().deliver(ring("a", "u3", 5_000));
    assert!(state(&rig).incoming.is_none(), "ya estás en esa sala");

    // A una reunión: aceptar lleva a la reunión, no al canal del que cuelga.
    let expires = (chrono::Utc::now() + chrono::Duration::seconds(5)).to_rfc3339();
    rig.core.stream().deliver(event("voice.ring", json!({ "ringId": "r-meet", "spaceId": "a", "orgId": "o1", "spaceName": "Canal", "from": { "id": "u2", "name": "Luis" }, "expiresAt": expires, "inviteId": "m1", "title": "Con el cliente" })));
    assert!(state(&rig).incoming.is_some(), "estar en el canal no es estar en su reunión");
    rig.core.voice().accept_ring(state(&rig).incoming.unwrap()).await;
    let now = state(&rig);
    assert_eq!((now.meet_id.as_deref(), now.space_id.as_deref()), (Some("m1"), None));
    rig.core.stream().deliver(event("voice.ring", json!({ "ringId": "r-again", "spaceId": "a", "orgId": "o1", "spaceName": "Canal", "from": { "id": "u3", "name": "Eva" }, "expiresAt": expires, "inviteId": "m1", "title": "Con el cliente" })));
    assert!(state(&rig).incoming.is_none(), "ya estás en esa reunión");
}

/// En una llamada no suena ningún aviso: se metería en lo que oyes.
/// Rotura que atrapa: que el tono de un mensaje suene en mitad de la llamada.
#[tokio::test]
async fn notices_keep_quiet_in_a_call() {
    let rig = rig().await;
    assert!(rig.core.notice_sound_allowed());
    rig.core.voice().join_channel("a", None, None).await;
    assert!(!rig.core.notice_sound_allowed());
    rig.core.voice().leave().await;
    assert!(rig.core.notice_sound_allowed());
}

/// La supresión de ruido se recuerda y va con cada entrada; cambiarla en una
/// llamada se aplica ya.
/// Roturas que atrapa: olvidarla al reiniciar; no pasarla al entrar.
#[tokio::test]
async fn noise_suppression_is_remembered() {
    let rig = rig().await;
    rig.core.voice().set_noise_suppression(false);
    let again = Core::new(Config::new(rig.server.uri()), rig.storage.clone(), Arc::new(Quiet)).unwrap();
    assert!(!again.voice().state().noise_suppression, "al volver a abrir la app");
    rig.core.voice().join_channel("a", None, None).await;
    assert_eq!(rooms(&rig), ["join wss://sfu t-a noise=false"]);
    rig.core.voice().set_noise_suppression(true);
    assert_eq!(rig.engine.calls().last().unwrap(), "noise true");
}

/// Apunta si la sala se abrió alguna vez, aunque fuera un instante.
#[derive(Default)]
struct Watcher(std::sync::atomic::AtomicBool);

impl cac_core::Listener for Watcher {
    fn session_changed(&self, _session: Option<Session>) {}
    fn voice_changed(&self, state: VoiceState) {
        if state.stage_open || state.phase != VoicePhase::Out {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

/// Sin motor (la nativa en macOS y Windows, hoy) entrar lo dice en el acto:
/// ni abre la sala ni pide el pase.
///
/// Roturas que atrapa: quedarse conectando para siempre; abrir la sala y
/// pedir el pase para cerrarla al segundo, que era el parpadeo de «Entrar a
/// voz» en Windows (command-and-control-585); perder de qué canal es.
#[tokio::test]
async fn without_an_engine_it_says_so_without_opening_the_room() {
    let server = MockServer::start().await;
    Mock::given(method("POST")).and(path_regex(r"/voice/token$")).respond_with(ok(token("a"))).expect(0).mount(&server).await;
    let opened = Arc::new(Watcher::default());
    let core = Core::new(Config::new(server.uri()), Arc::new(MemoryStorage::default()), opened.clone()).unwrap();
    let ana = serde_json::from_value(json!({ "id": "u1", "username": "ana" })).unwrap();
    core.sign_in(ana, "access".into(), "refresh".into()).unwrap();
    let voice = core.voice();
    voice.join_channel("a", None, None).await;
    let now = voice.state();
    assert_eq!(now.phase, VoicePhase::Out);
    let error = now.error.unwrap();
    assert_eq!((error.code.as_str(), error.space_id.as_deref()), ("voice-not-in-this-app", Some("a")));
    voice.join_meeting("m1").await;
    assert_eq!(voice.state().error.unwrap().code, "voice-not-in-this-app");
    assert!(!opened.0.load(std::sync::atomic::Ordering::SeqCst), "abrió la sala sin motor con el que entrar");
    server.verify().await;
}

/// Sin micrófono (no hay, el sistema lo niega o no abre) se entra a
/// escuchar: dentro, con el micrófono cerrado y el motivo a la vista, y
/// pulsar el micrófono no finge abrirlo.
///
/// Roturas que atrapa: abrir el micrófono al terminar de entrar aunque el
/// motor dijo que no hay (la sala enseñaría «se te oye»); perder el motivo;
/// dejar que el botón lo «abra»; arrastrar «sólo escuchar» a la siguiente
/// llamada.
#[tokio::test]
async fn without_a_microphone_you_join_to_listen() {
    let rig = rig().await;
    *rig.engine.no_mic.lock().unwrap() = Some((rig.core.clone(), "voice-no-mic".into()));
    rig.core.voice().join_channel("a", None, None).await;
    let now = state(&rig);
    assert_eq!(now.phase, VoicePhase::In);
    assert!(now.error.is_none(), "entrar a escuchar no es un fallo");
    assert_eq!(now.listen_only.as_deref(), Some("voice-no-mic"));
    assert!(!now.mic, "sin micrófono la sala dice que se te oye");
    assert_eq!(now.muted.get("u1"), Some(&true), "tu recuadro no sale silenciado");
    rig.core.voice().toggle_mic();
    assert!(!state(&rig).mic, "el botón abrió un micrófono que no hay");
    assert!(!rig.engine.calls().iter().any(|call| call == "mic true"), "se le pidió al motor abrir el micrófono");

    *rig.engine.no_mic.lock().unwrap() = None;
    rig.core.voice().join_channel("b", None, None).await;
    let now = state(&rig);
    assert!(now.listen_only.is_none() && now.mic, "la siguiente llamada sigue sólo a escuchar");
}

/// Al entrar o salir uno mismo se vuelve a preguntar quién hay, sin esperar
/// a la siguiente vuelta: la lista del canal tiene que enseñarte dentro, o ya
/// fuera.
/// Rotura que atrapa: esperar quince segundos para verte en tu propio canal.
#[tokio::test]
async fn joining_or_leaving_asks_again_who_is_there() {
    let rig = rig_polling_every(Duration::from_secs(60)).await;
    let _watch = rig.core.voice().watch_occupancy();
    wait_until("la primera pregunta", || state(&rig).occupancy.contains_key("a")).await;
    let before = asked(&rig.server).await;
    rig.core.voice().join_channel("a", None, None).await;
    until_asked(&rig.server, before + 1, "al entrar").await;
    let joined = asked(&rig.server).await;
    assert_eq!(joined, before + 1, "al entrar, una vez");
    rig.core.voice().leave().await;
    until_asked(&rig.server, joined + 1, "al salir").await;
}

/// Si el servidor no da el pase, se dice por qué y de qué canal, y no se
/// queda «conectando».
/// Rotura que atrapa: tragarse el rechazo (la sala se cerraría sin decir
/// nada, como un botón que no hace caso).
#[tokio::test]
async fn a_refused_entry_says_why() {
    let rig = rig().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/task-spaces/x/voice/token"))
        .respond_with(ResponseTemplate::new(501).set_body_json(json!({ "success": false, "error": "voice-unconfigured", "message": "Voice is not configured" })))
        .mount(&rig.server)
        .await;
    rig.core.voice().join_channel("x", None, None).await;
    let now = state(&rig);
    assert_eq!(now.phase, VoicePhase::Out);
    let error = now.error.unwrap();
    assert_eq!((error.code.as_str(), error.space_id.as_deref()), ("voice-unconfigured", Some("x")));
    assert_eq!(cac_core::voice_error_phrase(&error, cac_core::Locale::Es), "La voz no está montada en este servidor.");
    assert!(rig.engine.calls().is_empty(), "sin pase no se llama al motor");
}

/// A quién se ofrece llamar: la gente de la organización menos tú y quien ya
/// está dentro.
/// Rotura que atrapa: ofrecer llamar a quien te está oyendo, o a ti.
#[tokio::test]
async fn you_can_ring_whoever_is_not_inside() {
    let rig = rig().await;
    let people = json!([{ "id": "u1", "username": "ana" }, { "id": "u2", "username": "luis" }, { "id": "u3", "username": "eva", "name": "Eva Paz" }]);
    Mock::given(method("GET")).and(path("/api/v1/users/search")).respond_with(ok(people)).mount(&rig.server).await;
    rig.core.comms().load_people().await;
    rig.core.voice().join_channel("a", None, None).await;
    rig.core.voice().engine_event(VoiceEvent::Joined { identity: "u2".into(), name: "Luis".into() });
    let ids: Vec<String> = rig.core.voice().invitable().into_iter().map(|person| person.id).collect();
    assert_eq!(ids, ["u3"]);
}

/// El micrófono y el altavoz elegidos se recuerdan en esta máquina, cada uno
/// por su lado.
/// Roturas que atrapa: olvidarlos al reiniciar; que elegir el altavoz borre
/// el micrófono.
#[tokio::test]
async fn chosen_devices_are_remembered() {
    let rig = rig().await;
    rig.core.voice().choose_device(false, Some("alsa:mic".into()));
    rig.core.voice().choose_device(true, Some("alsa:speaker".into()));
    let again = Core::new(Config::new(rig.server.uri()), rig.storage.clone(), Arc::new(Quiet)).unwrap();
    let choices = again.voice().device_choices();
    assert_eq!((choices.input.as_deref(), choices.output.as_deref()), (Some("alsa:mic"), Some("alsa:speaker")));
    again.voice().choose_device(false, None);
    assert_eq!(again.voice().device_choices().output.as_deref(), Some("alsa:speaker"));
    assert_eq!(again.voice().device_choices().input, None);
}

/// Entrar con la sala abierta mira el vídeo, minimizar deja de recibirlo y
/// volver lo pide otra vez; fuera de una sala no se le pide nada al motor.
///
/// Roturas que atrapa: no pedirlo al entrar (la sala en negro); minimizar
/// sin avisar al motor (se sigue recibiendo y convirtiendo vídeo que nadie
/// ve); volver sin pedirlo; avisar con la llamada ya colgada.
#[tokio::test]
async fn minimizing_stops_the_video() {
    let rig = rig().await;
    let voice = rig.core.voice();
    voice.join_channel("a", None, None).await;
    voice.close_stage();
    voice.open_stage();
    voice.leave().await;
    voice.close_stage();
    assert_eq!(*rig.engine.video.lock().unwrap(), [true, false, true]);
}

/// Lo que cuenta el motor del vídeo llega al estado: cámaras, pantallas por
/// orden, y quien se va se lleva lo suyo y el foco si era suyo.
///
/// Roturas que atrapa: no escuchar el evento de vídeo; dejar la pantalla o
/// la cámara de quien se fue; un foco que apunta a alguien que ya no está;
/// colgar y que la siguiente sala empiece con las pantallas de la anterior.
#[tokio::test]
async fn video_follows_what_the_engine_tells() {
    let rig = rig().await;
    let voice = rig.core.voice();
    voice.join_channel("a", None, None).await;
    for (identity, name) in [("u2", "Luis"), ("u3", "Eva")] {
        voice.engine_event(VoiceEvent::Joined { identity: identity.into(), name: name.into() });
    }
    voice.engine_event(VoiceEvent::Video { identity: "u2".into(), source: VideoSource::Camera, enabled: true });
    voice.engine_event(VoiceEvent::Video { identity: "u2".into(), source: VideoSource::Screen, enabled: true });
    voice.engine_event(VoiceEvent::Video { identity: "u3".into(), source: VideoSource::Screen, enabled: true });
    voice.toggle_focus("u2", VideoSource::Camera);
    let now = state(&rig);
    assert_eq!((now.cameras.clone(), now.screens.clone()), (vec!["u2".to_string()], vec!["u2".to_string(), "u3".to_string()]));
    assert_eq!(now.focus, Some(VoiceFocus { identity: "u2".into(), source: VideoSource::Camera }));

    voice.engine_event(VoiceEvent::Left { identity: "u2".into() });
    let now = state(&rig);
    assert!(now.cameras.is_empty(), "su cámara se fue con él");
    assert_eq!(now.screens, ["u3"], "su pantalla también, y pasa la siguiente");
    assert_eq!(now.focus, None, "el foco era suyo");

    voice.leave().await;
    assert!(state(&rig).screens.is_empty(), "nada de esta sala para la siguiente");
}

/// Pulsar un recuadro lo lleva al escenario y pulsarlo otra vez lo devuelve;
/// un recuadro sin vídeo no se lleva.
///
/// Roturas que atrapa: el segundo clic que no devuelve; llevar al escenario
/// una cámara apagada; la tira de caras que no se abre o que sobrevive al
/// escenario.
#[tokio::test]
async fn clicking_a_tile_takes_it_to_the_stage_and_back() {
    let rig = rig().await;
    let voice = rig.core.voice();
    voice.join_channel("a", None, None).await;
    voice.engine_event(VoiceEvent::Joined { identity: "u2".into(), name: "Luis".into() });
    voice.toggle_focus("u2", VideoSource::Camera);
    assert_eq!(state(&rig).focus, None, "sin cámara no hay nada que llevar");
    voice.engine_event(VoiceEvent::Video { identity: "u2".into(), source: VideoSource::Camera, enabled: true });
    voice.toggle_focus("u2", VideoSource::Camera);
    assert!(state(&rig).focus.is_some());
    voice.show_faces();
    assert!(state(&rig).faces_out);
    voice.toggle_focus("u2", VideoSource::Camera);
    let now = state(&rig);
    assert_eq!((now.focus, now.faces_out), (None, false));
}

/// Lo que se le pidió al motor después de entrar, sin lo del audio.
fn after_join(rig: &Rig) -> Vec<String> {
    rig.engine.calls().into_iter().filter(|call| !call.starts_with("join ") && !call.starts_with("mic ") && !call.starts_with("deaf ")).collect()
}

fn own(identity: &str, source: VideoSource, enabled: bool) -> VoiceEvent {
    VoiceEvent::Video { identity: identity.into(), source, enabled }
}

/// Encender la cámara espera al motor: el botón arranca, y sólo su evento lo
/// enciende y te pone en tu recuadro. Apagar es inmediato.
///
/// Roturas que atrapa: el botón encendido antes de que la cámara publique
/// (optimista, como el micro); tu recuadro con vídeo antes de que haya;
/// pulsar apagar sin decírselo al motor; tu recuadro con vídeo después de
/// apagar.
#[tokio::test]
async fn the_camera_is_on_only_when_the_engine_says_so() {
    let rig = rig().await;
    let voice = rig.core.voice();
    voice.join_channel("a", None, None).await;
    voice.toggle_camera();
    let now = state(&rig);
    assert_eq!(now.camera, Publishing::Starting);
    assert!(!voice_tiles(&now, Locale::Es)[0].camera, "sin vídeo todavía");
    assert_eq!(after_join(&rig), ["camera true"]);

    voice.engine_event(own("u1", VideoSource::Camera, true));
    let now = state(&rig);
    assert_eq!(now.camera, Publishing::On);
    assert!(voice_tiles(&now, Locale::Es)[0].camera, "tu cámara sale en tu recuadro");

    voice.toggle_camera();
    let now = state(&rig);
    assert_eq!(now.camera, Publishing::Off);
    assert!(!voice_tiles(&now, Locale::Es)[0].camera);
    assert_eq!(after_join(&rig), ["camera true", "camera false"]);
}

/// Un fallo al encender deja el botón como estaba y dice por qué; un fallo
/// con la cámara ya publicando no la apaga por su cuenta. Y el «apagado»
/// tardío de un intento anterior no apaga el que está arrancando.
///
/// Roturas que atrapa: quedarse girando para siempre tras un fallo; perder
/// la frase; apagar el botón por un aviso que no dice que paró; que apagar y
/// encender seguidos deje el botón apagado con la cámara arrancando.
#[tokio::test]
async fn a_failure_puts_the_button_back_and_says_why() {
    let rig = rig().await;
    let voice = rig.core.voice();
    voice.join_channel("a", None, None).await;
    voice.toggle_camera();
    voice.engine_event(VoiceEvent::VideoFailed { source: VideoSource::Camera, code: "voice-camera-busy".into() });
    let now = state(&rig);
    assert_eq!(now.camera, Publishing::Off);
    assert_eq!(now.error.map(|e| e.code).as_deref(), Some("voice-camera-busy"));

    voice.toggle_share();
    voice.engine_event(own("u1", VideoSource::Screen, true));
    voice.engine_event(VoiceEvent::VideoFailed { source: VideoSource::Screen, code: "voice-screen-thread-died".into() });
    assert_eq!(state(&rig).sharing, Publishing::On, "si paró, lo dirá su propio evento");

    voice.toggle_camera();
    voice.engine_event(own("u1", VideoSource::Camera, true));
    voice.toggle_camera();
    voice.toggle_camera();
    voice.engine_event(own("u1", VideoSource::Camera, false));
    assert_eq!(state(&rig).camera, Publishing::Starting, "ese apagado era del intento anterior");
    voice.engine_event(own("u1", VideoSource::Camera, true));
    assert_eq!(state(&rig).camera, Publishing::On);
}

/// Cerrar el selector de Apple sin elegir apaga el botón sin aviso: no es un
/// fallo.
///
/// Roturas que atrapa: quedarse girando tras cancelar; enseñar «no se pudo
/// compartir» a quien sólo cambió de idea.
#[tokio::test]
async fn closing_the_system_picker_turns_sharing_off_quietly() {
    let rig = rig().await;
    let voice = rig.core.voice();
    voice.join_channel("a", None, None).await;
    voice.toggle_share();
    assert_eq!(state(&rig).sharing, Publishing::Starting);
    voice.engine_event(VoiceEvent::VideoFailed { source: VideoSource::Screen, code: cac_core::voice::SHARE_CANCELLED.into() });
    let now = state(&rig);
    assert_eq!(now.sharing, Publishing::Off);
    assert_eq!(now.error.map(|e| e.code), None, "cancelar no es un fallo");
    assert_eq!(cac_core::voice::SHARE_CANCELLED, "voice-share-cancelled", "la etiqueta que manda el motor");
}

/// Sin dónde elegir se comparte directo (lo único que hay, o lo que elija el
/// sistema); con varias fuentes se abre el selector y elegir manda ésa.
/// Pulsar compartiendo para.
///
/// Roturas que atrapa: abrir el selector con una sola fuente; compartir
/// cualquiera con varias; elegir y mandar otra; un clic tardío que comparte
/// tras cancelar; no parar al pulsar otra vez.
#[tokio::test]
async fn one_source_shares_at_once_and_several_ask() {
    let rig = rig().await;
    let voice = rig.core.voice();
    voice.join_channel("a", None, None).await;

    voice.toggle_share();
    assert_eq!(state(&rig).sharing, Publishing::Starting);
    voice.toggle_share();
    *rig.engine.sources.lock().unwrap() = ScreenSources { screens: vec![source("s1")], windows: vec![] };
    voice.toggle_share();
    assert_eq!(after_join(&rig), ["share system", "stop share", "share s1"]);
    voice.toggle_share();

    let several = ScreenSources { screens: vec![source("s1")], windows: vec![source("w7")] };
    *rig.engine.sources.lock().unwrap() = several.clone();
    voice.toggle_share();
    let now = state(&rig);
    assert_eq!((now.picking, now.sharing), (Some(several), Publishing::Off), "el selector, y nada pedido todavía");
    voice.cancel_pick();
    voice.pick_screen(source("w7"));
    assert_eq!(after_join(&rig).len(), 4, "cancelado no comparte");

    voice.toggle_share();
    voice.pick_screen(source("w7"));
    let now = state(&rig);
    assert_eq!((now.picking, now.sharing), (None, Publishing::Starting));
    assert_eq!(after_join(&rig).last().unwrap(), "share w7");
}

/// Tu pantalla va al escenario como cualquiera, por orden de llegada: no le
/// quitas el sitio a quien ya compartía, ni otra que llega después te lo
/// quita a ti. Y el escenario sabe que es tuya.
///
/// Roturas que atrapa: tu pantalla fuera del escenario; colarte delante de
/// quien compartía; que otra te quite el sitio; el escenario sin saber que
/// es tuya (no saldría «Estás compartiendo»).
#[tokio::test]
async fn your_screen_takes_its_turn_on_the_stage() {
    let rig = rig().await;
    let voice = rig.core.voice();
    voice.join_channel("a", None, None).await;
    voice.engine_event(VoiceEvent::Joined { identity: "u2".into(), name: "Luis".into() });
    voice.engine_event(VoiceEvent::Joined { identity: "u3".into(), name: "Eva".into() });
    voice.toggle_share();
    voice.engine_event(own("u1", VideoSource::Screen, true));
    voice.engine_event(own("u2", VideoSource::Screen, true));
    let VoiceLayout::Stage { on_stage, .. } = cac_core::voice_layout(&state(&rig), Locale::Es) else { panic!("tu pantalla va al escenario") };
    assert_eq!((on_stage.identity.as_str(), on_stage.me), ("u1", true));

    voice.toggle_share();
    let VoiceLayout::Stage { on_stage, .. } = cac_core::voice_layout(&state(&rig), Locale::Es) else { panic!() };
    assert_eq!((on_stage.identity.as_str(), on_stage.me), ("u2", false), "al parar, pasa la siguiente");

    voice.toggle_share();
    voice.engine_event(own("u1", VideoSource::Screen, true));
    let VoiceLayout::Stage { on_stage, .. } = cac_core::voice_layout(&state(&rig), Locale::Es) else { panic!() };
    assert_eq!(on_stage.identity, "u2", "quien ya compartía se queda el escenario");
}

/// Colgar, o que la sala te suelte, apaga cámara, pantalla y selector; y
/// fuera de una sala los botones no piden nada.
///
/// Roturas que atrapa: la cámara encendida en el botón de la llamada
/// siguiente; el selector abierto sin sala; pedirle al motor que publique
/// sin estar dentro.
#[tokio::test]
async fn leaving_turns_everything_off() {
    let rig = rig().await;
    let voice = rig.core.voice();
    voice.join_channel("a", None, None).await;
    voice.toggle_camera();
    voice.engine_event(own("u1", VideoSource::Camera, true));
    *rig.engine.sources.lock().unwrap() = ScreenSources { screens: vec![source("s1"), source("s2")], windows: vec![] };
    voice.toggle_share();
    voice.leave().await;
    let now = state(&rig);
    assert_eq!((now.camera, now.sharing, now.picking.is_some(), now.cameras.len()), (Publishing::Off, Publishing::Off, false, 0));

    let before = rig.engine.calls().len();
    voice.toggle_camera();
    voice.toggle_share();
    assert_eq!(rig.engine.calls().len(), before, "fuera no se publica nada");
    assert_eq!(state(&rig).camera, Publishing::Off);

    voice.join_channel("a", None, None).await;
    voice.toggle_camera();
    voice.engine_event(own("u1", VideoSource::Camera, true));
    voice.engine_event(VoiceEvent::Disconnected { reason: "SignalClose".into() });
    assert_eq!(state(&rig).camera, Publishing::Off);
}

/// La cámara elegida se recuerda por su nombre y no pisa ni el micrófono ni
/// el altavoz; lo guardado antes de que existiera la cámara se sigue
/// leyendo.
///
/// Roturas que atrapa: olvidarla al reiniciar; que elegirla borre el
/// micrófono; perder las elecciones de siempre al añadir el campo nuevo.
#[tokio::test]
async fn the_chosen_camera_is_remembered() {
    let rig = rig().await;
    rig.storage.set("voice-devices", r#"{"input":"alsa:mic","output":null}"#).unwrap();
    assert_eq!(rig.core.voice().device_choices().input.as_deref(), Some("alsa:mic"), "lo guardado antes de la cámara");
    rig.core.voice().choose_camera(Some("Integrated Camera".into()));
    let again = Core::new(Config::new(rig.server.uri()), rig.storage.clone(), Arc::new(Quiet)).unwrap();
    let choices = again.voice().device_choices();
    assert_eq!((choices.camera.as_deref(), choices.input.as_deref()), (Some("Integrated Camera"), Some("alsa:mic")));
}

fn knocked(state: &VoiceState) -> Vec<String> {
    state.knocks.iter().map(|knock| knock.guest.id.clone()).collect()
}

/// La sala de espera de una reunión: al entrar se pide quién esperaba ya;
/// `call:knock` con «waiting» añade (y avisa si te toca), con otro estado
/// quita; admitir y rechazar llaman a su ruta y quitan, y un 409
/// `guest-not-waiting` (otro decidió antes) quita sin error.
///
/// Roturas que atrapa: no pedir la lista al entrar (quien llegó antes se
/// queda fuera sin que nadie lo vea); apuntar dos veces al mismo; que una
/// llegada pise a la anterior (dos llegadas antes de un pintado darían un
/// solo aviso); no quitar
/// a quien otro ya dejó pasar; avisar de la reunión de otro que no es la
/// tuya; tratar el 409 como fallo; perder la espera de tu reunión al colgar.
#[tokio::test]
async fn the_waiting_room() {
    let rig = rig().await;
    let guest = |id: &str, name: &str| json!({ "id": id, "name": name, "createdAt": "2026-12-05T10:00:00Z" });
    Mock::given(method("GET")).and(path("/api/v1/call-invites/m1/guests")).respond_with(ok(json!([guest("g1", "Marta")]))).mount(&rig.server).await;
    Mock::given(method("POST")).and(path("/api/v1/call-invites/m1/guests/g1/admit")).respond_with(ok(json!(null))).mount(&rig.server).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/call-invites/m1/guests/g2/reject"))
        .respond_with(ResponseTemplate::new(409).set_body_json(json!({ "success": false, "error": "guest-not-waiting", "message": "That person is no longer waiting" })))
        .mount(&rig.server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/call-invites/m1/guests/g3/admit"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({ "success": false, "error": "internal", "message": "boom" })))
        .mount(&rig.server)
        .await;

    rig.core.voice().join_meeting("m1").await;
    let now = state(&rig);
    assert_eq!(now.lobbies.len(), 1, "quien esperaba antes de entrar");
    assert_eq!(now.lobbies[0].guests[0].name, "Marta");
    assert_eq!(now.lobbies[0].title, "Con el cliente");
    assert!(now.knocks.is_empty(), "lo cargado no es una llegada");

    let knock = |invite: &str, by: &str, id: &str, status: &str| {
        event("call:knock", json!({ "inviteId": invite, "title": "Otra", "createdBy": by, "guest": guest(id, "Pepe"), "status": status }))
    };
    rig.core.stream().deliver(knock("m1", "u9", "g2", "waiting"));
    rig.core.stream().deliver(knock("m1", "u9", "g2", "waiting"));
    let now = state(&rig);
    assert_eq!(now.lobbies[0].guests.len(), 2, "uno por persona");
    assert_eq!(knocked(&now), ["g2"], "estás en esa reunión, y una vez por persona");

    rig.core.stream().deliver(knock("m7", "u9", "g7", "waiting"));
    assert_eq!(knocked(&state(&rig)), ["g2"], "la reunión de otro no te avisa");
    rig.core.stream().deliver(knock("m8", "u1", "g8", "waiting"));
    assert_eq!(knocked(&state(&rig)), ["g2", "g8"], "la que creaste te avisa aunque no estés, y no pisa la anterior");
    assert_eq!(cac_core::lobbies_for(&state(&rig), "u1").iter().map(|l| l.invite_id.as_str()).collect::<Vec<_>>(), ["m1", "m8"]);

    rig.core.stream().deliver(knock("m7", "u9", "g7", "admitted"));
    assert!(state(&rig).lobbies.iter().all(|lobby| lobby.invite_id != "m7"), "otro ya decidió");

    rig.core.voice().admit_guest("m1", "g1").await.unwrap();
    assert_eq!(requests(&rig.server, "POST", "/api/v1/call-invites/m1/guests/g1/admit").await.len(), 1);
    rig.core.voice().reject_guest("m1", "g2").await.expect("un 409 guest-not-waiting no es un fallo");
    assert!(state(&rig).lobbies.iter().all(|lobby| lobby.invite_id != "m1"), "admitido y rechazado ya no esperan");

    rig.core.stream().deliver(knock("m1", "u9", "g3", "waiting"));
    assert!(rig.core.voice().admit_guest("m1", "g3").await.is_err(), "otro fallo sí se dice");
    assert!(state(&rig).lobbies.iter().any(|lobby| lobby.guests.iter().any(|g| g.id == "g3")), "y quien espera sigue ahí");

    rig.core.voice().leave().await;
    assert!(state(&rig).lobbies.iter().any(|lobby| lobby.invite_id == "m8"), "colgar no se lleva la espera de tu reunión");
}

/// El chat de la llamada: al entrar se pide, `call:message` de esta llamada
/// lo vuelve a pedir (sin duplicar) y cuenta lo que no es tuyo mientras el
/// panel está cerrado, el de otra llamada no hace nada, escribir y retirar
/// llaman a su ruta, y colgar lo vacía.
///
/// Roturas que atrapa: no pedir el chat al entrar; atender el aviso de otra
/// llamada; duplicar al repetirse el aviso; contar el historial o lo tuyo como
/// no leído; no vaciar el chat al colgar; escribir sin recargar.
#[tokio::test]
async fn the_call_chat() {
    let rig = rig().await;
    let message = |id: &str, by: &str, body: &str| json!({ "id": id, "sessionId": "cs1", "authorUserId": by, "authorName": by, "body": body, "createdAt": "2026-12-05T10:00:00Z" });
    let first = json!([message("c1", "u2", "hola")]);
    let later = json!([message("c1", "u2", "hola"), message("c2", "u2", "¿me oyen?"), message("c3", "u1", "sí")]);
    Mock::given(method("GET")).and(path("/api/v1/call-sessions/cs1/messages")).respond_with(ok(first)).up_to_n_times(1).mount(&rig.server).await;
    Mock::given(method("GET")).and(path("/api/v1/call-sessions/cs1/messages")).respond_with(ok(later)).mount(&rig.server).await;
    Mock::given(method("POST")).and(path("/api/v1/call-sessions/cs1/messages")).respond_with(ok(json!(null))).mount(&rig.server).await;
    Mock::given(method("DELETE")).and(path("/api/v1/call-sessions/cs1/messages/c3")).respond_with(ok(json!(null))).mount(&rig.server).await;
    async fn reads(rig: &Rig) -> usize {
        requests(&rig.server, "GET", "/api/v1/call-sessions/cs1/messages").await.len()
    }

    rig.core.voice().join_meeting("m1").await;
    let now = state(&rig);
    assert_eq!(now.chat.messages.len(), 1, "se pide al entrar");
    assert_eq!(now.chat.unread, 0, "el historial no es una novedad");

    rig.core.stream().deliver(event("call:message", json!({ "sessionId": "otra" })));
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(reads(&rig).await, 1, "el aviso de otra llamada no se atiende");

    rig.core.stream().deliver(event("call:message", json!({ "sessionId": "cs1" })));
    wait_until("el chat nuevo", || state(&rig).chat.messages.len() == 3).await;
    rig.core.stream().deliver(event("call:message", json!({ "sessionId": "cs1" })));
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(reads(&rig).await >= 3, "se volvió a pedir");
    let now = state(&rig);
    assert_eq!(now.chat.messages.len(), 3, "repetir el aviso no duplica");
    assert_eq!(now.chat.unread, 1, "uno de otro; el tuyo y el historial no");

    rig.core.voice().set_chat_open(true);
    assert_eq!(state(&rig).chat.unread, 0, "abrir el panel lo deja leído");

    rig.core.voice().send_chat("  buenas  ").await.unwrap();
    assert_eq!(requests(&rig.server, "POST", "/api/v1/call-sessions/cs1/messages").await, [json!({ "body": "buenas" })]);
    rig.core.voice().send_chat("   ").await.unwrap();
    assert_eq!(requests(&rig.server, "POST", "/api/v1/call-sessions/cs1/messages").await.len(), 1, "lo vacío no se manda");
    rig.core.voice().withdraw_chat("c3").await.unwrap();
    assert_eq!(requests(&rig.server, "DELETE", "/api/v1/call-sessions/cs1/messages/c3").await.len(), 1);

    rig.core.voice().leave().await;
    assert!(state(&rig).chat.messages.is_empty(), "colgar vacía el chat");
}

/// Reaccionar se ve al momento y, si el servidor dice que no, vuelve atrás.
///
/// Roturas que atrapa: esperar al servidor para pintarla; no deshacerla al
/// fallar; mandar un emoji que el servidor no acepta.
#[tokio::test]
async fn a_call_chat_reaction_is_instant_and_undone_on_failure() {
    let rig = rig().await;
    let hello = json!([{ "id": "c1", "sessionId": "cs1", "authorUserId": "u2", "authorName": "Luis", "body": "hola", "createdAt": "2026-12-05T10:00:00Z" }]);
    Mock::given(method("GET")).and(path("/api/v1/call-sessions/cs1/messages")).respond_with(ok(hello)).mount(&rig.server).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/call-sessions/cs1/messages/c1/reactions"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({ "success": false, "error": "internal", "message": "boom" })))
        .up_to_n_times(1)
        .mount(&rig.server)
        .await;
    Mock::given(method("POST")).and(path("/api/v1/call-sessions/cs1/messages/c1/reactions")).respond_with(ok(json!(null))).mount(&rig.server).await;
    rig.core.voice().join_meeting("m1").await;

    assert!(rig.core.voice().react_chat("c1", "👍", true).await.is_err());
    assert!(state(&rig).chat.messages[0].reactions.is_empty(), "el servidor dijo que no");
    rig.core.voice().react_chat("c1", "👍", true).await.unwrap();
    let mine = &state(&rig).chat.messages[0].reactions;
    assert_eq!((mine[0].emoji.as_str(), mine[0].count, mine[0].mine), ("👍", 1, true));
    rig.core.voice().react_chat("c1", "💩", true).await.unwrap();
    assert_eq!(requests(&rig.server, "POST", "/api/v1/call-sessions/cs1/messages/c1/reactions").await.len(), 2, "un emoji fuera del juego no sale");
}

/// Dos cargas del chat que vuelven en orden inverso: gana la más nueva, y lo
/// que ésta trajo no vuelve a contar como no leído en la siguiente.
///
/// Rotura que atrapa: aplicar cualquier respuesta que llegue. La vieja borra
/// `c2` del panel y, cuando la siguiente lo trae de vuelta, el globo lo suma
/// otra vez.
#[tokio::test(flavor = "multi_thread")]
async fn an_older_call_chat_answer_does_not_overwrite_a_newer_one() {
    let rig = rig_through_gate().await;
    let message = |id: &str| json!({ "id": id, "sessionId": "cs1", "authorUserId": "u2", "authorName": "Luis", "body": id, "createdAt": "2026-12-05T10:00:00Z" });
    let route = "/api/v1/call-sessions/cs1/messages";
    Mock::given(method("GET")).and(path(route)).respond_with(ok(json!([message("c1")]))).up_to_n_times(1).mount(&rig.server).await;
    let old = Gate::default();
    Mock::given(method("GET")).and(path(route)).respond_with(old.hold(ok(json!([message("c1")])))).up_to_n_times(1).mount(&rig.server).await;
    Mock::given(method("GET")).and(path(route)).respond_with(ok(json!([message("c1"), message("c2")]))).mount(&rig.server).await;
    rig.core.voice().join_meeting("m1").await;
    assert_eq!(state(&rig).chat.messages.len(), 1);

    let stale = tokio::spawn({
        let core = rig.core.clone();
        async move { core.voice().load_chat().await }
    });
    wait_until("la carga vieja va de camino", || old.held() == 1).await;
    rig.core.voice().load_chat().await;
    assert_eq!(state(&rig).chat.unread, 1);
    old.open();
    stale.await.unwrap();
    assert_eq!(state(&rig).chat.messages.len(), 2, "la respuesta vieja no pisa la nueva");

    rig.core.voice().load_chat().await;
    assert_eq!(state(&rig).chat.unread, 1, "c2 no cuenta dos veces");
}

/// Quien llama a la puerta mientras la lista va de camino sigue en la sala
/// cuando llega la respuesta, calculada antes de que él llegara; quien ya
/// estaba y el servidor ya no tiene (se decidió durante un corte) se va.
///
/// Rotura que atrapa: aplicar la respuesta tal cual, que borra de la sala a
/// quien acaba de llegar aunque siga esperando, sin que nadie lo vuelva a
/// ver hasta otra reconexión.
#[tokio::test(flavor = "multi_thread")]
async fn a_knock_during_the_lobby_request_is_kept() {
    let rig = rig_through_gate().await;
    let guest = |id: &str, name: &str| json!({ "id": id, "name": name, "createdAt": "2026-12-05T10:00:00Z" });
    let route = "/api/v1/call-invites/m1/guests";
    Mock::given(method("GET")).and(path(route)).respond_with(ok(json!([guest("g1", "Marta"), guest("g2", "Luis")]))).up_to_n_times(1).mount(&rig.server).await;
    let late = Gate::default();
    Mock::given(method("GET")).and(path(route)).respond_with(late.hold(ok(json!([guest("g1", "Marta")])))).mount(&rig.server).await;
    rig.core.voice().join_meeting("m1").await;
    assert_eq!(state(&rig).lobbies[0].guests.len(), 2);

    let asking = tokio::spawn({
        let core = rig.core.clone();
        async move { core.voice().load_lobby().await }
    });
    wait_until("la lista va de camino", || late.held() == 1).await;
    rig.core.stream().deliver(event("call:knock", json!({ "inviteId": "m1", "title": "Con el cliente", "createdBy": "u9", "guest": guest("g3", "Pepe"), "status": "waiting" })));
    late.open();
    asking.await.unwrap();

    let ids: Vec<String> = state(&rig).lobbies[0].guests.iter().map(|guest| guest.id.clone()).collect();
    assert_eq!(ids, ["g1", "g3"], "quien llegó durante la petición sigue; quien se decidió en el corte se va");
}

/// Dentro de un canal se pregunta si se puede grabar; empezar no enciende el
/// chip (lo hace el metadata de la sala); si otra persona se adelantó (409)
/// se dice quién; parar usa la grabación en curso.
///
/// Roturas que atrapa: no preguntar la política al entrar (sin botón nunca);
/// pintar el chip al pulsar; tratar el 409 como un fallo en rojo; perder
/// quién se adelantó; parar sin tener la grabación del metadata.
#[tokio::test]
async fn recording_asks_first_never_lights_the_chip_itself_and_names_who_got_there_first() {
    let rig = rig().await;
    Mock::given(method("GET")).and(path("/api/v1/task-spaces/a/recordings/policy")).respond_with(ok(json!({ "enabled": true, "active": null }))).up_to_n_times(1).mount(&rig.server).await;
    rig.core.voice().join_channel("a", None, None).await;
    assert!(state(&rig).recording_enabled, "el botón existe porque el servidor lo ofrece");

    Mock::given(method("POST")).and(path("/api/v1/task-spaces/a/recordings")).respond_with(ok(json!({ "id": "r1" }))).up_to_n_times(1).mount(&rig.server).await;
    rig.core.voice().start_recording().await.unwrap();
    assert!(state(&rig).recording.is_none(), "el chip lo enciende el metadata de la sala, no el botón");
    assert!(!state(&rig).recording_busy);

    Mock::given(method("GET")).and(path("/api/v1/task-spaces/a/recordings/policy")).respond_with(ok(json!({ "enabled": true, "active": { "id": "r0", "startedBy": "u2" } }))).mount(&rig.server).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/task-spaces/a/recordings"))
        .respond_with(ResponseTemplate::new(409).set_body_json(json!({ "success": false, "error": "already-recording", "message": "ya" })))
        .mount(&rig.server)
        .await;
    rig.core.voice().start_recording().await.unwrap();
    let now = state(&rig);
    assert_eq!(now.recording_note.map(|note| note.by), Some("u2".to_string()), "quién se adelantó");
    assert!(now.recording_error.is_none(), "no es un fallo");

    rig.core.voice().engine_event(VoiceEvent::Recording { active: true, id: "r0".into(), by: "u2".into(), since: String::new() });
    Mock::given(method("POST")).and(path("/api/v1/recordings/r0/stop")).respond_with(ok(json!({}))).mount(&rig.server).await;
    rig.core.voice().stop_recording().await.unwrap();
    assert_eq!(requests(&rig.server, "POST", "/api/v1/recordings/r0/stop").await.len(), 1);
    assert!(state(&rig).recording.is_some(), "tampoco al parar se apaga el chip: lo apaga el metadata");
}

/// Una reunión se graba por su propia sala, y un fallo del servidor queda
/// dicho; sin sala no se pide nada.
///
/// Roturas que atrapa: grabar una reunión por el canal del que cuelga; tragarse
/// el código de un rechazo; olvidar la política al colgar (el botón de la
/// llamada siguiente).
#[tokio::test]
async fn a_meeting_is_recorded_by_its_own_room_and_a_refusal_is_kept() {
    let rig = rig().await;
    Mock::given(method("GET")).and(path("/api/v1/call-invites/m1/recordings/policy")).respond_with(ok(json!({ "enabled": true }))).mount(&rig.server).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/call-invites/m1/recordings"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({ "success": false, "error": "recordings-disabled", "message": "no" })))
        .mount(&rig.server)
        .await;
    rig.core.voice().start_recording().await.unwrap();
    assert!(requests(&rig.server, "POST", "/api/v1/call-invites/m1/recordings").await.is_empty(), "fuera de una sala no se pide nada");

    rig.core.voice().join_meeting("m1").await;
    assert!(state(&rig).recording_enabled);
    assert!(rig.core.voice().start_recording().await.is_err());
    assert_eq!(state(&rig).recording_error.as_deref(), Some("recordings-disabled"));

    rig.core.voice().leave().await;
    assert!(!state(&rig).recording_enabled && state(&rig).recording_error.is_none());
}

/// Un `call:status` de la sala en la que estás vuelve a preguntar la
/// política; uno de otra sala sólo avisa a quien lista grabaciones.
///
/// Rotura que atrapa: no subir `recordings_rev` (la lista de «procesando…»
/// nunca se refresca); refrescar la política por el estado de otro canal.
#[tokio::test]
async fn a_call_status_refreshes_this_room_and_tells_the_recordings_list() {
    let rig = rig().await;
    Mock::given(method("GET")).and(path("/api/v1/task-spaces/a/recordings/policy")).respond_with(ok(json!({ "enabled": true }))).mount(&rig.server).await;
    rig.core.voice().join_channel("a", None, None).await;
    let before = state(&rig).recordings_rev;
    let asked = || async { requests(&rig.server, "GET", "/api/v1/task-spaces/a/recordings/policy").await.len() };
    let at_join = asked().await;

    rig.core.stream().deliver(event("call:status", json!({ "spaceId": "b", "recording": null })));
    assert_eq!(state(&rig).recordings_rev, before + 1);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(asked().await, at_join, "otro canal no es esta sala");

    rig.core.stream().deliver(event("call:status", json!({ "spaceId": "a", "recording": null })));
    wait_until("la política de esta sala se vuelve a pedir", || state(&rig).recordings_rev == before + 2).await;
    for _ in 0..100 {
        if asked().await > at_join {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no volvió a preguntar la política de esta sala");
}

/// «Reportar audio» manda la tarjeta a la lista de fallos, interna, con su
/// clave para que mandarla tres veces sea una tarjeta.
///
/// Roturas que atrapa: ficharla visible a clientes; perder la clave de
/// idempotencia; mandar otra lista; no incluir lo que enseñó el diálogo.
#[tokio::test]
async fn an_audio_report_is_filed_internal_and_keyed() {
    let rig = rig().await;
    Mock::given(method("POST")).and(path("/api/v1/task-lists/ca0bfd49-0909-43eb-8135-bc8ecd0f282c/tasks")).respond_with(ok(json!({ "id": "t1" }))).mount(&rig.server).await;
    rig.core.voice().join_channel("a", None, None).await;
    let draft = rig.core.voice().audio_draft("no se me oye", "cac-desktop test", &["línea".to_string()]);
    assert!(draft.verdict.contains("No se pudo leer"), "el motor de mentira no da diagnóstico");
    rig.core.voice().file_audio_report(&draft).await.unwrap();
    let sent = requests(&rig.server, "POST", "/api/v1/task-lists/ca0bfd49-0909-43eb-8135-bc8ecd0f282c/tasks").await;
    assert_eq!(sent.len(), 1);
    assert_eq!((sent[0]["visibility"].as_str(), sent[0]["idempotencyKey"].as_str(), sent[0]["priority"].as_str()), (Some("internal"), Some(draft.key.as_str()), Some("high")));
    assert_eq!(sent[0]["description"].as_str(), Some(draft.body.as_str()));
}

/// `meeting:reminder` pone la tarjeta «Empieza ahora»; «Entrar» la cierra y
/// entra a la voz de su sala; sin sala sólo se descarta; un aviso sin id no
/// enseña nada.
///
/// Roturas que atrapa: no leer el evento; entrar sin cerrar la tarjeta (se
/// quedaría pegada); entrar a la sala equivocada; tratar un aviso sin sala
/// como una entrada (pediría un pase a un canal vacío).
#[tokio::test]
async fn a_meeting_reminder_starts_the_meeting() {
    let rig = rig().await;
    let reminder = |id: &str, space: &str| event("meeting:reminder", json!({ "meetingId": id, "title": "Lunes", "spaceId": space, "spaceName": "Canal b", "orgId": "o1" }));
    rig.core.stream().deliver(event("meeting:reminder", json!({ "title": "sin id" })));
    assert!(state(&rig).meeting_start.is_none());

    rig.core.stream().deliver(reminder("mt1", "b"));
    assert_eq!(state(&rig).meeting_start.unwrap().title, "Lunes");
    let started = rig.core.voice().start_meeting_now().await.unwrap();
    assert_eq!(started.space_id, "b");
    let now = state(&rig);
    assert!(now.meeting_start.is_none());
    assert_eq!(now.space_id.as_deref(), Some("b"));
    assert_eq!(requests(&rig.server, "POST", "/api/v1/task-spaces/b/voice/token").await.len(), 1);

    rig.core.stream().deliver(reminder("mt2", ""));
    assert!(rig.core.voice().start_meeting_now().await.is_none());
    assert!(state(&rig).meeting_start.is_none());
    rig.core.stream().deliver(reminder("mt3", "b"));
    rig.core.voice().dismiss_meeting_start();
    assert!(state(&rig).meeting_start.is_none());
}

/// «Empieza ahora» se quita del estado al vencer, no sólo del pintado; una
/// tarjeta nueva de la misma reunión no la quita el reloj de la anterior.
///
/// Roturas que atrapa: dejarla puesta para siempre (sigue tapando la app y
/// la reunión semanal no vuelve a avisar); que el reloj de la anterior
/// borre la tarjeta que acaba de llegar.
#[tokio::test]
async fn a_meeting_start_card_goes_away_when_it_expires() {
    let rig = rig().await;
    let card = |fires: &str, expires: chrono::DateTime<chrono::Utc>| {
        event("meeting:reminder", json!({ "meetingId": "mt1", "title": "Lunes", "spaceId": "b", "orgId": "o1", "firesAt": fires, "expiresAt": expires.to_rfc3339() }))
    };
    let soon = chrono::Utc::now() + chrono::Duration::milliseconds(150);
    rig.core.stream().deliver(card("2026-12-07T15:00:00Z", soon));
    assert!(state(&rig).meeting_start.is_some());
    wait_until("se va sola al vencer", || state(&rig).meeting_start.is_none()).await;

    rig.core.stream().deliver(card("2026-12-14T15:00:00Z", chrono::Utc::now() + chrono::Duration::milliseconds(100)));
    rig.core.stream().deliver(card("2026-12-21T15:00:00Z", chrono::Utc::now() + chrono::Duration::hours(1)));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(state(&rig).meeting_start.map(|start| start.fires_at), Some("2026-12-21T15:00:00Z".to_string()), "el reloj de la anterior no la quita");
}

/// Invitar desde la llamada crea el enlace con `moveCall`, entra a la
/// reunión y cuenta a quienes se llevó; fuera de una llamada de canal no
/// crea nada. Sacar a alguien sólo vale con invitados y en una reunión.
///
/// Roturas que atrapa: crear sin `moveCall` (los demás se quedarían solos);
/// no entrar a la reunión; contar al invitado o a uno mismo; sacar a un
/// compañero; sacar a alguien fuera de una reunión.
#[tokio::test]
async fn inviting_from_a_call_moves_it_and_a_guest_can_be_removed() {
    let rig = rig().await;
    let created = json!({ "id": "m1", "orgId": "o1", "spaceId": "a", "title": "Con el cliente", "expiresAt": "2026-12-06T10:00:00Z", "link": "tok" });
    Mock::given(method("POST")).and(path("/api/v1/call-invites")).respond_with(ok(created)).mount(&rig.server).await;
    Mock::given(method("POST")).and(path("/api/v1/call-invites/m1/participants/guest:g1/remove")).respond_with(ok(json!(null))).mount(&rig.server).await;

    assert!(rig.core.voice().invite_from_call("Con el cliente", 24).await.is_err(), "sin llamada");
    assert!(rig.core.voice().remove_guest("guest:g1").await.is_err(), "sin reunión");

    rig.core.voice().join_channel("a", None, None).await;
    rig.core.voice().engine_event(VoiceEvent::Joined { identity: "u1".into(), name: "Ana".into() });
    rig.core.voice().engine_event(VoiceEvent::Joined { identity: "u2".into(), name: "Luis".into() });
    rig.core.voice().engine_event(VoiceEvent::Joined { identity: "guest:g9".into(), name: "Visita".into() });
    assert!(rig.core.voice().invite_from_call("   ", 24).await.is_err(), "sin título");
    let moved = rig.core.voice().invite_from_call(" Con el cliente ", 24).await.unwrap();
    assert_eq!((moved.invite.id.as_str(), moved.moved_with_me), ("m1", 1));
    let body = &requests(&rig.server, "POST", "/api/v1/call-invites").await[0];
    assert_eq!((body["moveCall"].clone(), body["spaceId"].clone(), body["title"].clone(), body["ttlHours"].clone()), (json!(true), json!("a"), json!("Con el cliente"), json!(24)));
    assert_eq!(state(&rig).meet_id.as_deref(), Some("m1"));

    assert!(rig.core.voice().remove_guest("u2").await.is_err(), "un compañero no es un invitado");
    rig.core.voice().remove_guest("guest:g1").await.unwrap();
    assert_eq!(requests(&rig.server, "POST", "/api/v1/call-invites/m1/participants/guest:g1/remove").await.len(), 1);
}

/// El enlace de invitado se pide a la reunión en la que estás y va a la web
/// con el pase tras el `#`.
///
/// Roturas que atrapa: pedirlo sin reunión; dejar el pase en la ruta (llegaría
/// al servidor); copiar el enlace de otra reunión.
#[tokio::test]
async fn the_guest_link_of_the_meeting_goes_to_the_web_with_the_pass_after_the_hash() {
    let rig = rig().await;
    let invite = json!({ "id": "m1", "orgId": "o1", "spaceId": "a", "title": "Con el cliente", "expiresAt": "2026-12-06T10:00:00Z", "link": "tok" });
    Mock::given(method("GET")).and(path("/api/v1/call-invites/m1")).respond_with(ok(invite)).mount(&rig.server).await;
    let meet = json!({ "url": "wss://sfu", "token": "t-meet", "room": "meet:m1", "orgId": "o1", "spaceId": "a", "inviteId": "m1", "title": "Con el cliente" });
    Mock::given(method("POST")).and(path("/api/v1/call-invites/m1/voice/token")).respond_with(ok(meet)).mount(&rig.server).await;
    Mock::given(method("GET")).and(path("/api/v1/call-invites/m1/guests")).respond_with(ok(json!([]))).mount(&rig.server).await;

    assert!(rig.core.voice().guest_link().await.is_err(), "sin reunión");
    rig.core.voice().join_meeting("m1").await;
    let link = rig.core.voice().guest_link().await.unwrap();
    assert!(link.ends_with("/app/join#tok"), "{link}");
}

/// Rechazar en un dispositivo calla la tarjeta en los demás
/// (`voice.ring.declined`, command-and-control-435): sólo la de esa persona y
/// esa sala, y la de una reunión no se confunde con la de su canal.
///
/// Roturas que atrapa: no escuchar el evento (el otro escritorio sigue
/// sonando); callar cualquier tarjeta sin mirar de quién es; callar la de la
/// reunión con el rechazo del canal; el rechazo que se manda por la ruta de
/// cancelar (no calla a los demás dispositivos).
#[tokio::test]
async fn declining_elsewhere_silences_this_card() {
    let rig = rig().await;
    let ring = |space: &str, from: &str, invite: Option<&str>| {
        let mut data = json!({ "ringId": format!("r-{space}-{from}"), "spaceId": space, "orgId": "o1", "spaceName": "Canal", "from": { "id": from, "name": "Luis" }, "expiresAt": (chrono::Utc::now() + chrono::Duration::seconds(30)).to_rfc3339() });
        if let Some(invite) = invite {
            data["inviteId"] = json!(invite);
            data["title"] = json!("Revisión");
        }
        event("voice.ring", data)
    };
    rig.core.stream().deliver(ring("a", "u2", None));
    rig.core.stream().deliver(event("voice.ring.declined", json!({ "spaceId": "a", "from": "u3" })));
    assert!(state(&rig).incoming.is_some(), "el rechazo de otra persona no la calla");
    rig.core.stream().deliver(event("voice.ring.declined", json!({ "spaceId": "b", "from": "u2" })));
    assert!(state(&rig).incoming.is_some(), "ni el de otra sala");
    rig.core.stream().deliver(event("voice.ring.declined", json!({ "spaceId": "a", "from": "u2", "inviteId": "m1" })));
    assert!(state(&rig).incoming.is_some(), "ni el de una reunión, si la tarjeta es del canal");
    rig.core.stream().deliver(event("voice.ring.declined", json!({ "spaceId": "a", "from": "u2" })));
    assert!(state(&rig).incoming.is_none(), "rechazaste desde otro dispositivo");

    rig.core.stream().deliver(ring("a", "u2", Some("m1")));
    rig.core.stream().deliver(event("voice.ring.declined", json!({ "spaceId": "a", "from": "u2" })));
    assert!(state(&rig).incoming.is_some(), "el rechazo del canal no calla la reunión");
    rig.core.stream().deliver(event("voice.ring.declined", json!({ "spaceId": "a", "from": "u2", "inviteId": "m1" })));
    assert!(state(&rig).incoming.is_none());
}

/// Rotura que atrapa: salir de cac y seguir dentro de la llamada, con el
/// micrófono abierto y nadie en la pantalla.
#[tokio::test]
async fn signing_out_hangs_up_the_call() {
    let rig = rig().await;
    rig.core.voice().join_channel("a", None, None).await;
    assert_eq!(state(&rig).phase, VoicePhase::In);
    rig.core.logout().await;
    wait_until("el motor cuelga", || rig.engine.calls().last().map(String::as_str) == Some("leave")).await;
    assert_eq!(state(&rig), VoiceState::default());
}

fn guest_entry() -> GuestEntry {
    GuestEntry { url: "wss://sfu".into(), token: "t-guest".into(), identity: "guest:g1".into(), pass: "pass-1".into(), title: "With a client".into(), invite_token: "link-1".into(), mic: true, camera: false }
}

async fn public_chat(rig: &Rig) {
    let said = json!([
        { "id": "c1", "sessionId": "cs1", "authorGuestId": "g1", "authorName": "Marta", "body": "mine", "createdAt": "2026-12-05T10:00:00Z" },
        { "id": "c2", "sessionId": "cs1", "authorUserId": "u2", "authorName": "Luis", "body": "theirs", "createdAt": "2026-12-05T10:00:00Z" },
    ]);
    Mock::given(method("POST")).and(path("/api/v1/public/calls/chat")).respond_with(ok(json!([]))).up_to_n_times(1).mount(&rig.server).await;
    Mock::given(method("POST")).and(path("/api/v1/public/calls/chat")).respond_with(ok(said)).mount(&rig.server).await;
    Mock::given(method("POST")).and(path("/api/v1/public/calls/chat/send")).respond_with(ok(json!(null))).mount(&rig.server).await;
}

/// Someone from outside comes in with what the public door gave them: nothing
/// is asked with a session, and what they chose before coming in holds from
/// the first moment.
///
/// Breakages it catches: asking the pass of a member; coming in with the
/// microphone open after closing it; leaving the camera off; sending a token.
#[tokio::test]
async fn a_guest_comes_in_as_they_chose_and_without_a_session() {
    let rig = rig().await;
    public_chat(&rig).await;
    let before = rig.server.received_requests().await.unwrap().len();
    rig.core.voice().join_as_guest(GuestEntry { mic: false, camera: true, ..guest_entry() }).await;

    let now = state(&rig);
    assert_eq!((now.phase, now.visitor, now.mic, now.camera), (VoicePhase::In, true, false, Publishing::Starting));
    assert_eq!((now.title.as_deref(), now.meet_id, now.space_id), (Some("With a client"), None, None));
    assert_eq!(rooms(&rig), ["join wss://sfu t-guest noise=true"]);
    assert_eq!(audio(&rig), ["deaf false", "mic false"]);
    let asked: Vec<_> = rig.server.received_requests().await.unwrap().split_off(before);
    assert!(!asked.is_empty(), "the chat is asked for");
    for request in asked {
        assert!(request.url.path().starts_with("/api/v1/public/"), "{}", request.url);
        assert!(!request.headers.contains_key("authorization"), "{}", request.url);
    }
}

/// The chat of a guest: with the link and the pass, asked for again only while
/// the panel is open, and what they wrote is not news.
///
/// Breakages it catches: going on asking after closing the panel or hanging
/// up; counting one's own as unread; sending it as a member.
#[tokio::test]
async fn a_guest_reads_and_writes_the_chat_with_their_pass() {
    let rig = rig().await;
    public_chat(&rig).await;
    async fn reads(rig: &Rig) -> usize {
        requests(&rig.server, "POST", "/api/v1/public/calls/chat").await.len()
    }
    rig.core.voice().join_as_guest(guest_entry()).await;
    assert!(state(&rig).guest_chat);
    assert_eq!(reads(&rig).await, 1, "closed, it is asked for once");

    rig.core.voice().load_chat().await;
    assert_eq!(state(&rig).chat.unread, 1, "only the one from the other");

    rig.core.voice().set_chat_open(true);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(reads(&rig).await >= 4, "open, it is asked for on its own");
    rig.core.voice().set_chat_open(false);
    tokio::time::sleep(Duration::from_millis(60)).await;
    let closed = reads(&rig).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(reads(&rig).await, closed, "closed, it stops");

    rig.core.voice().send_chat(" hello ").await.unwrap();
    assert_eq!(requests(&rig.server, "POST", "/api/v1/public/calls/chat/send").await, [json!({ "token": "link-1", "pass": "pass-1", "body": "hello" })]);

    rig.core.voice().set_chat_open(true);
    rig.core.voice().leave().await;
    tokio::time::sleep(Duration::from_millis(60)).await;
    let left = reads(&rig).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(reads(&rig).await, left, "outside, it stops");
}

/// When a guest is cut off, the screen of after still knows which call it was;
/// hanging up forgets it, and a member who comes in later is not a guest.
///
/// Breakages it catches: emptying everything on a cut; a member reading the
/// chat with the pass of whoever was before.
#[tokio::test]
async fn a_guest_who_is_cut_off_keeps_the_call_it_was() {
    let rig = rig().await;
    public_chat(&rig).await;
    rig.core.voice().join_as_guest(guest_entry()).await;
    rig.core.voice().engine_event(VoiceEvent::Disconnected { reason: "ParticipantRemoved".into() });
    let now = state(&rig);
    assert_eq!((now.phase, now.visitor, now.guest_chat), (VoicePhase::Out, true, false));
    assert_eq!(now.title.as_deref(), Some("With a client"));
    assert_eq!(now.error.unwrap().code, "voice-removed");

    Mock::given(method("GET")).and(path("/api/v1/call-sessions/cs1/messages")).respond_with(ok(json!([]))).mount(&rig.server).await;
    let before = requests(&rig.server, "POST", "/api/v1/public/calls/chat").await.len();
    rig.core.voice().join_meeting("m1").await;
    assert!(!state(&rig).visitor);
    assert_eq!(requests(&rig.server, "GET", "/api/v1/call-sessions/cs1/messages").await.len(), 1);
    assert_eq!(requests(&rig.server, "POST", "/api/v1/public/calls/chat").await.len(), before);

    rig.core.voice().join_as_guest(guest_entry()).await;
    rig.core.voice().leave().await;
    assert!(!state(&rig).visitor, "hanging up is not being cut off");
}

/// A screen that keeps its own organization says which one it looks at. What
/// there was of the one before is not painted, and letting go stops asking.
///
/// Breakages it catches: asking for the organization of the core instead; not
/// asking right away on a change; counting a change as the first to watch.
#[tokio::test]
async fn the_occupancy_is_of_the_organization_one_says() {
    let rig = rig_polling_every(Duration::from_secs(60)).await;
    let voice = rig.core.voice();
    voice.watch_org("o2");
    wait_until("the occupancy of o2", || state(&rig).occupancy.contains_key("a")).await;
    voice.watch_org("o3");
    until_asked(&rig.server, 2, "o3 without waiting for the next round").await;
    let organizations: Vec<_> = rig.server.received_requests().await.unwrap().into_iter().filter(|r| r.url.path().ends_with("voice-presence")).map(|r| r.url.query().unwrap().to_string()).collect();
    assert_eq!(organizations, ["orgId=o2", "orgId=o3"]);

    let quick = rig_polling_every(Duration::from_millis(20)).await;
    let voice = quick.core.voice();
    voice.watch_org("o2");
    voice.watch_org("o2");
    voice.stop_watching();
    let so_far = asked(&quick.server).await;
    until_asked(&quick.server, so_far + 2, "one still looks").await;
    voice.stop_watching();
    tokio::time::sleep(Duration::from_millis(60)).await;
    let stopped = asked(&quick.server).await;
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(asked(&quick.server).await, stopped);
}

/// Changing organization while the one before is on its way: what arrives late
/// does not go over what there is of the new one.
///
/// Breakage it catches: keeping whatever arrives last.
#[tokio::test(flavor = "multi_thread")]
async fn the_occupancy_of_another_organization_arrives_late() {
    let rig = rig_with(Duration::from_secs(60), true).await;
    let gate = Gate::default();
    rig.server.reset().await;
    let of = |id: &str| json!({ id: [{ "identity": "u2", "name": "Luis" }] });
    Mock::given(method("GET")).and(path("/api/v1/chat/voice-presence")).and(query_param("orgId", "o1")).respond_with(gate.hold(ok(of("old")))).mount(&rig.server).await;
    Mock::given(method("GET")).and(path("/api/v1/chat/voice-presence")).and(query_param("orgId", "o2")).respond_with(ok(of("new"))).mount(&rig.server).await;

    let voice = rig.core.voice();
    let late = tokio::spawn(async move { voice.refresh_occupancy().await });
    gated::until("the one of o1, held", || gate.held() == 1).await;
    rig.core.voice().watch_org("o2");
    wait_until("the occupancy of o2", || state(&rig).occupancy.contains_key("new")).await;
    gate.open();
    late.await.unwrap();
    assert_eq!(state(&rig).occupancy.into_keys().collect::<Vec<_>>(), ["new"]);
}

/// A question that fails says nothing and takes nobody away.
///
/// Breakage it catches: painting every channel empty with each blink of the
/// network.
#[tokio::test]
async fn an_occupancy_that_does_not_arrive_keeps_the_last_one() {
    let rig = rig_polling_every(Duration::from_millis(20)).await;
    rig.core.voice().watch_org("o1");
    wait_until("the occupancy", || state(&rig).occupancy.contains_key("a")).await;
    rig.server.reset().await;
    until_asked(&rig.server, 2, "asked again, and refused").await;
    assert!(state(&rig).occupancy.contains_key("a"));
    assert!(state(&rig).error.is_none());
}

/// The desktop screen loads again over a call that goes on: it is found small,
/// and nobody of the screen of before keeps watching.
///
/// Breakages it catches: hanging up; taking the whole screen; asking forever
/// for who is no longer looking.
#[tokio::test]
async fn a_screen_that_loads_again_finds_the_call_small() {
    let rig = rig_polling_every(Duration::from_millis(20)).await;
    let voice = rig.core.voice();
    voice.join_channel("a", None, None).await;
    voice.watch_org("o1");
    voice.screen_opened();
    let now = state(&rig);
    assert_eq!((now.phase, now.stage_open, now.space_id.as_deref()), (VoicePhase::In, false, Some("a")));
    tokio::time::sleep(Duration::from_millis(60)).await;
    let stopped = asked(&rig.server).await;
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(asked(&rig.server).await, stopped);
}
