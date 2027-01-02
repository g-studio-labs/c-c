//! El stream de eventos del servidor, y si hay conexión.
//!
//! Vino de `app/src-tauri/src/sse.rs`, que lo abría con el token que le pasaba
//! la pantalla y le devolvía cada evento tal cual. Aquí el token es el de la
//! sesión del core (en una cabecera, nunca en la URL, para que no acabe en un
//! log de accesos), un 401 se arregla renovando sin que nadie de fuera tenga
//! que enterarse, y los eventos de tarea ponen al día «Mi trabajo» y la tarea
//! abierta antes de salir hacia la plataforma.

use std::sync::atomic::Ordering;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::Core;
use crate::rt::Instant;
use crate::transport::{open_events, Chunks};

/// En qué está la conexión con el servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "lowercase")]
pub enum Connection {
    /// Nadie pidió el stream, o se paró.
    #[default]
    Idle,
    Connecting,
    Open,
    /// Se cayó y se está reintentando. Es lo que enseña el aviso de «sin
    /// conexión».
    Down,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct ConnectionState {
    pub status: Connection,
    /// Por qué se cayó, para un log: no es texto para enseñar.
    pub detail: Option<String>,
    /// El corte dura: es cuando se avisa. Reconectar es normal y rápido, y
    /// un aviso en cada vuelta sería ruido; lo que hay que decir es que la
    /// pantalla lleva un rato sin ponerse al día sola (`Config::stream_grace`).
    #[serde(default)]
    pub lasting: bool,
    /// Peticiones seguidas que no llegaron (`ConnectionBanner.tsx`): una sola
    /// ya se reintenta sola, así que el aviso es desde `REQUESTS_FAILING_FROM`.
    #[serde(default)]
    pub failures: u32,
    /// El último motivo, para el aviso.
    #[serde(default)]
    pub last_error: Option<String>,
}

/// Desde cuántas peticiones seguidas caídas se avisa (`selectDegraded`).
pub const REQUESTS_FAILING_FROM: u32 = 2;

impl ConnectionState {
    /// Las peticiones están fallando, aunque el stream esté vivo.
    pub fn requests_failing(&self) -> bool {
        self.failures >= REQUESTS_FAILING_FROM
    }

    /// Whether to show the «no connection» notice.
    pub fn needs_notice(&self) -> bool {
        self.lasting || self.requests_failing()
    }
}

/// Un evento del servidor, tal como llegó.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct ServerEvent {
    /// `task:move`, `report:new`…; `message` si vino sin nombre.
    pub event: String,
    /// Casi siempre JSON, sin leer.
    pub data: String,
}

/// Un trozo del stream → un evento. Las líneas de comentario (`:`) no cuentan,
/// y varias líneas `data:` se unen con saltos, como dice la norma.
pub fn parse_frame(frame: &str) -> Option<ServerEvent> {
    let mut event = String::new();
    let mut data: Vec<&str> = Vec::new();

    for line in frame.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with(':') {
            continue;
        }
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line, ""),
        };
        match field {
            "event" => event = value.to_string(),
            "data" => data.push(value),
            _ => {}
        }
    }

    if event.is_empty() && data.is_empty() {
        return None;
    }
    Some(ServerEvent {
        event: if event.is_empty() { "message".into() } else { event },
        data: data.join("\n"),
    })
}

/// Dónde acaba el primer evento completo (tras `\n\n` o `\r\n\r\n`).
fn frame_end(bytes: &[u8]) -> Option<usize> {
    let find = |needle: &[u8]| bytes.windows(needle.len()).position(|w| w == needle).map(|i| i + needle.len());
    match (find(b"\n\n"), find(b"\r\n\r\n")) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// Lo que va llegando del stream, hasta que hay eventos enteros.
///
/// Guarda **bytes**, no texto: la red parte por donde quiere, y un trozo puede
/// acabar en mitad de una «ó». Pasar cada trozo a texto por separado (como
/// hacía `sse.rs`) cambia esa letra por «�» en el título de una tarea.
#[derive(Default)]
pub struct FrameBuffer {
    bytes: Vec<u8>,
}

impl FrameBuffer {
    /// Añade un trozo y devuelve los eventos que con él quedaron completos.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<ServerEvent> {
        self.bytes.extend_from_slice(chunk);
        let mut events = Vec::new();
        while let Some(end) = frame_end(&self.bytes) {
            let frame: Vec<u8> = self.bytes.drain(..end).collect();
            if let Some(event) = parse_frame(&String::from_utf8_lossy(&frame)) {
                events.push(event);
            }
        }
        events
    }
}

/// Cuánto se espera antes del intento número `attempt`: el doble cada vez,
/// hasta treinta veces la base (30 s con la base de un segundo).
pub fn backoff(base: Duration, attempt: u32) -> Duration {
    (base * (1 << attempt.min(5))).min(base * 30)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TaskEvent {
    task_id: Option<String>,
}

/// El stream de este core.
pub struct Stream {
    core: Core,
}

impl Core {
    pub fn stream(&self) -> Stream {
        Stream { core: self.seated() }
    }
}

impl Core {
    /// Apunta cómo salió una petición. Sólo avisa a la pantalla al cruzar el
    /// umbral, en un sentido o en otro: cada petición buena no es un cambio.
    pub(crate) fn note_request(&self, error: Option<String>) {
        let person = self.person();
        let state = {
            let mut held = person.connection.lock().expect("connection lock");
            let before = held.requests_failing();
            match error {
                Some(error) => {
                    held.failures = held.failures.saturating_add(1);
                    held.last_error = Some(error);
                }
                None => {
                    held.failures = 0;
                    held.last_error = None;
                }
            }
            (held.requests_failing() != before).then(|| held.clone())
        };
        if let Some(state) = state {
            self.tell(|to| to.connection_changed(state));
        }
    }
}

impl Stream {
    pub fn state(&self) -> ConnectionState {
        self.core.own().connection.lock().expect("connection lock").clone()
    }

    fn set(&self, status: Connection, detail: Option<String>) {
        self.set_since(status, detail, None);
    }

    /// Lo mismo, sabiendo desde cuándo falta el stream.
    fn set_since(&self, status: Connection, detail: Option<String>, down_since: Option<Instant>) {
        let grace = self.core.inner.config.stream_grace;
        let lasting = down_since.is_some_and(|since| since.elapsed() >= grace);
        let state = {
            let mut held = self.core.own().connection.lock().expect("connection lock");
            let state = ConnectionState { status, detail, lasting, failures: held.failures, last_error: held.last_error.clone() };
            *held = state.clone();
            state
        };
        self.core.tell(|to| to.connection_changed(state));
    }

    /// Si `turn` sigue siendo el stream vigente. Cada `start` y cada `stop`
    /// suben el contador, y el que se quedó atrás se retira solo: así no hay
    /// que cortar a nadie a media espera.
    fn current(&self, turn: u64) -> bool {
        *self.core.own().stream_turn.borrow() == turn
    }

    /// Waits for `work` only while `turn` is the current one: `None` as soon
    /// as it is not, and dropping `work` lets the connection go. Without it a
    /// stream that was stopped stayed open until its next ping. Never around a
    /// refresh: cut halfway, the new pair would be lost.
    async fn while_current<T>(&self, turn: u64, work: impl std::future::Future<Output = T>) -> Option<T> {
        let mut turns = self.core.own().stream_turn.subscribe();
        tokio::select! {
            biased;
            _ = turns.wait_for(|now| *now != turn) => None,
            done = work => Some(done),
        }
    }

    fn next_turn(&self) -> u64 {
        let mut turn = 0;
        self.core.own().stream_turn.send_modify(|now| {
            *now += 1;
            turn = *now;
        });
        turn
    }

    /// Whoever was in left.
    pub(crate) fn retire(&self) {
        self.next_turn();
    }

    /// Abre el stream y lo mantiene abierto hasta `stop` o hasta que no haya
    /// sesión. Llamarlo otra vez sustituye al anterior.
    pub fn start(&self) {
        let turn = self.next_turn();
        let stream = self.core.stream();
        crate::rt::spawn(async move { stream.run(turn).await });
    }

    pub fn stop(&self) {
        // Es lo que un teléfono llama al pasar a segundo plano.
        self.core.flush_drafts();
        self.next_turn();
        self.set(Connection::Idle, None);
    }

    /// Con el stream en marcha nada más va a volver a pedir las organizaciones
    /// que fallaron: se piden solas, cada vez esperando más, hasta que llegan
    /// o se para el stream.
    pub(crate) fn heal_orgs(&self) {
        if self.state().status == Connection::Idle || self.core.own().healing_orgs.swap(true, Ordering::SeqCst) {
            return;
        }
        let stream = self.core.stream();
        let turn = *self.core.own().stream_turn.borrow();
        crate::rt::spawn(async move {
            let core = stream.core.clone();
            let base = core.inner.config.stream_backoff;
            let mut attempt = 0;
            loop {
                let slept = stream.while_current(turn, crate::rt::sleep(backoff(base, attempt))).await;
                if slept.is_none() || core.is_gone() {
                    break;
                }
                let orgs = core.orgs().state();
                // Las está pidiendo otro: a ver cómo le va.
                if orgs.loading {
                    continue;
                }
                if orgs.error.is_none() {
                    break;
                }
                core.orgs().load().await;
                if core.orgs().state().error.is_none() {
                    core.load_current_org().await;
                    break;
                }
                attempt = attempt.saturating_add(1);
            }
            core.own().healing_orgs.store(false, Ordering::SeqCst);
        });
    }

    async fn run(&self, turn: u64) {
        let url = format!("{}/api/v1/events", self.core.base_url());
        let base = self.core.inner.config.stream_backoff;
        let mut attempt: u32 = 0;
        let mut was_down = false;
        // Desde cuándo no hay stream, para saber si el corte ya dura.
        let mut down_since: Option<Instant> = None;

        while self.current(turn) {
            let Some(token) = self.core.access_token() else {
                self.set(Connection::Idle, None);
                return;
            };
            self.set_since(Connection::Connecting, None, down_since);

            let inner = &self.core.inner;
            let opening = open_events(&inner.http, &url, &token, inner.config.request_timeout);
            let Some(answer) = self.while_current(turn, opening).await else { return };

            match answer {
                Ok(response) if response.status().is_success() => {
                    attempt = 0;
                    self.set(Connection::Open, None);
                    if was_down {
                        self.catch_up();
                    }
                    let Some(why) = self.read(response, turn).await else {
                        return; // otro stream tomó el relevo
                    };
                    down_since = Some(Instant::now());
                    self.set_since(Connection::Down, Some(why), down_since);
                }
                Ok(response) => {
                    let status = response.status().as_u16();
                    let since = *down_since.get_or_insert_with(Instant::now);
                    self.set_since(Connection::Down, Some(format!("server returned {status}")), Some(since));
                    if status == 401 {
                        // Si la renovación da la sesión por terminada, el core
                        // la olvida y con ello para este stream: la vuelta
                        // siguiente ya no es la vigente.
                        let renewed = self.core.refresh(Some(token)).await.is_some();
                        // Con token nuevo se vuelve ya, una vez; si el
                        // servidor lo rechaza otra vez, con espera.
                        if renewed && attempt == 0 {
                            attempt = 1;
                            was_down = true;
                            continue;
                        }
                    }
                }
                Err(error) => {
                    let since = *down_since.get_or_insert_with(Instant::now);
                    self.set_since(Connection::Down, Some(error), Some(since));
                }
            }

            was_down = true;
            if self.while_current(turn, crate::rt::sleep(backoff(base, attempt))).await.is_none() {
                return;
            }
            attempt = attempt.saturating_add(1);
        }
    }

    /// Lee hasta que el stream acaba, se queda callado demasiado, o deja de
    /// ser el vigente (`None`).
    async fn read(&self, response: reqwest::Response, turn: u64) -> Option<String> {
        let silence = self.core.inner.config.stream_silence;
        let mut chunks = Chunks::of(response);
        let mut buffer = FrameBuffer::default();
        loop {
            let next = self.while_current(turn, crate::rt::timeout(silence, chunks.next())).await?;
            let chunk = match next {
                // El servidor manda un ping cada 25 s. Tanto silencio es una
                // conexión muerta aunque el socket parezca abierto: soltarla
                // aquí es lo que fuerza un socket nuevo en el siguiente intento.
                Err(_) => return Some(format!("no data for {}s", silence.as_secs())),
                Ok(Ok(None)) => return Some("stream ended".into()),
                Ok(Err(error)) => return Some(error.to_string()),
                Ok(Ok(Some(chunk))) => chunk,
            };
            for event in buffer.push(chunk.as_ref()) {
                self.dispatch(event);
            }
        }
    }

    /// Lo que pasó mientras no había stream no llegó: al volver se pide de
    /// nuevo lo que hay en pantalla.
    fn catch_up(&self) {
        let core = self.core.clone();
        crate::rt::spawn(async move {
            // Arrancar sin red deja sin traer las organizaciones y lo suyo:
            // no hay nada «en pantalla» que repetir, se pide todo.
            if core.orgs().state().error.is_some() {
                core.orgs().load().await;
                core.load_current_org().await;
            } else {
                let work = core.my_work();
                let state = work.state();
                if state.loaded_key.is_some() || state.error.is_some() {
                    work.load(state.org_id).await;
                }
            }
            core.tasks().refresh().await;
            // El documento abierto también: lo que se escriba en él no se
            // toca (`Docs::refresh`).
            core.docs().refresh().await;
        });
        self.catch_up_comms(true);
        // Y los servidores, si se están mirando: su estado no llega por
        // evento.
        let core = self.core.clone();
        crate::rt::spawn(async move {
            core.platform().catch_up().await;
        });
        // Y el resumen: lo cambiado durante el corte no llegó por evento.
        let core = self.core.clone();
        crate::rt::spawn(async move { core.overview().refresh().await });
        // A brief built during the gap only came as an event.
        let core = self.core.clone();
        crate::rt::spawn(async move { core.my_work().reload_brief().await });
        // Y quien llamó a la puerta de la reunión en la que estás.
        let core = self.core.clone();
        crate::rt::spawn(async move { core.voice().load_lobby().await });
        // Y lo que se dijo en el chat de la llamada mientras no estaba.
        let core = self.core.clone();
        crate::rt::spawn(async move { core.voice().load_chat().await });
    }

    /// The part of it that is Communication, the bell and «Por atender».
    /// Without a cut (the window came back to the front) the requests and the
    /// wall are left alone: their events did arrive.
    pub(crate) fn catch_up_comms(&self, after_cut: bool) {
        // Los contadores aparte, para que no esperen a «Mi trabajo».
        let core = self.core.clone();
        crate::rt::spawn(async move { core.counters().refresh().await });
        // Y las últimas líneas de los canales: lo que se dijo durante el
        // corte no llegó por evento.
        let core = self.core.clone();
        crate::rt::spawn(async move { core.comms().load().await });
        // Y la conversación que se tiene delante: el stream no repite lo que
        // se dijo mientras no estaba.
        let core = self.core.clone();
        crate::rt::spawn(async move { core.chat().refresh().await });
        // Y la bandeja, si se ha mirado.
        let core = self.core.clone();
        crate::rt::spawn(async move { core.inbox().refresh().await });
        if self.core.inner.config.page {
            let core = self.core.clone();
            crate::rt::spawn(async move { core.page_retry().await });
        }
        if !after_cut {
            return;
        }
        // Y los pedidos de los agentes: un pedido nuevo sólo llega por evento.
        let core = self.core.clone();
        crate::rt::spawn(async move { core.requests().refresh().await });
        // Y el muro: lo publicado durante el corte tampoco llegó.
        let core = self.core.clone();
        crate::rt::spawn(async move { core.wall().refresh().await });
    }

    /// Un evento que llegó por otro camino que este stream: un push al
    /// teléfono (el timbre lo manda también así), o una prueba. Se reparte
    /// igual que si hubiera llegado aquí.
    pub fn deliver(&self, event: ServerEvent) {
        self.dispatch(event);
    }

    fn dispatch(&self, event: ServerEvent) {
        if event.event == "ping" {
            // The ping is the clock that runs while the app is open: a day
            // that turns overnight is seen here, not at the next click.
            let today = chrono::Local::now().date_naive();
            if self.core.my_work().day_turned(today) {
                let core = self.core.clone();
                crate::rt::spawn(async move { core.my_work().new_day(today).await });
            }
            return;
        }
        if event.event == "brief:ready" {
            let core = self.core.clone();
            crate::rt::spawn(async move { core.my_work().reload_brief().await });
        }
        if let Some(kind) = event.event.strip_prefix("task:") {
            let task_id = serde_json::from_str::<TaskEvent>(&event.data).ok().and_then(|e| e.task_id);
            if let Some(task_id) = task_id {
                if kind == "delete" {
                    self.core.my_work().forget(&task_id);
                    self.core.tasks().task_deleted(&task_id);
                } else {
                    self.core.my_work().task_event(&task_id, kind == "new");
                    let core = self.core.clone();
                    crate::rt::spawn(async move { core.tasks().task_event(&task_id).await });
                }
            }
        }
        self.core.orgs().server_event(&event);
        self.comms_event(&event);
        self.core.alert_event(&event);
        self.core.overview().server_event(&event);
        self.core.voice().server_event(&event);
        self.core.platform().deploy_event(&event);
        self.core.platform().backup_event(&event);
        self.core.platform().activity_event(&event);
        self.core.tell(|to| to.server_event(event));
    }

    /// What an event moves in Communication, the bell and «Por atender». The
    /// Tauri app hands over here what its own stream hears: the rest of it is
    /// not the core's there.
    pub(crate) fn comms_event(&self, event: &ServerEvent) {
        if self.core.inner.config.page && event.event.starts_with("dm-group:") {
            return;
        }
        self.core.counters().server_event(event);
        self.core.comms().server_event(event);
        // Después de la lista: es ella quien apunta hasta dónde leyó el otro.
        self.core.chat().server_event(event);
        // Después de la lista: decide con la conversación que se tiene delante
        // y con lo que se sigue.
        self.core.notices().server_event(event);
        self.core.inbox().server_event(event);
        self.core.requests().server_event(event);
        self.core.wall().server_event(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_named_event_is_read() {
        let event = parse_frame("event: task:move\ndata: {\"listId\":\"l1\"}\n").unwrap();
        assert_eq!((event.event.as_str(), event.data.as_str()), ("task:move", "{\"listId\":\"l1\"}"));
    }

    #[test]
    fn an_unnamed_event_is_a_message_and_comments_do_not_count() {
        let event = parse_frame(": keep-alive\ndata: hello\n").unwrap();
        assert_eq!((event.event.as_str(), event.data.as_str()), ("message", "hello"));
        assert!(parse_frame(": just a comment\n").is_none());
    }

    #[test]
    fn several_data_lines_are_joined() {
        assert_eq!(parse_frame("event: x\ndata: a\ndata: b\n").unwrap().data, "a\nb");
    }

    /// Los eventos llegan partidos; sólo sale el que está entero.
    ///
    /// Rotura que atrapa: entregar medio JSON a quien escucha.
    #[test]
    fn only_whole_events_come_out() {
        let mut buffer = FrameBuffer::default();
        assert!(buffer.push(b"event: ping\ndata: {\"ts\":1}").is_empty());
        let events = buffer.push(b"\n\nevent: next\n");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "{\"ts\":1}");
        assert_eq!(buffer.push(b"data: 2\r\n\r\n")[0].event, "next");
    }

    /// Una letra con acento partida entre dos trozos de red llega entera.
    ///
    /// Rotura que atrapa: pasar cada trozo a texto por su cuenta, que deja
    /// «revisi��n» en el título de una tarea.
    #[test]
    fn a_letter_split_across_chunks_arrives_whole() {
        let frame = "event: task:update\ndata: revisión\n\n".as_bytes();
        let cut = frame.iter().position(|byte| *byte == 0xC3).unwrap() + 1; // en mitad de la «ó»
        let mut buffer = FrameBuffer::default();
        assert!(buffer.push(&frame[..cut]).is_empty());
        assert_eq!(buffer.push(&frame[cut..])[0].data, "revisión");
    }

    /// La espera crece y tiene techo.
    ///
    /// Rotura que atrapa: reintentar sin pausa contra un servidor caído, o
    /// esperar cada vez más sin límite.
    #[test]
    fn the_wait_grows_and_has_a_ceiling() {
        let base = Duration::from_secs(1);
        let waits: Vec<u64> = (0..8).map(|attempt| backoff(base, attempt).as_secs()).collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30, 30]);
    }
}

#[cfg(test)]
mod request_health_tests {
    use super::*;

    /// Una petición caída aislada ya se reintenta sola y no es aviso; dos
    /// seguidas sí.
    ///
    /// Roturas que atrapa: bajar el umbral a 1 (aviso por cada parpadeo) o
    /// subirlo (un servidor caído que nadie ve).
    #[test]
    fn two_failed_requests_in_a_row_raise_the_notice_and_one_does_not() {
        let mut state = ConnectionState::default();
        assert!(!state.requests_failing());
        state.failures = 1;
        assert!(!state.requests_failing());
        state.failures = 2;
        assert!(state.requests_failing());
    }

    /// Breakages it catches: a notice that only looks at the stream, with the
    /// requests failing behind an open one; or that sounds at the first drop.
    #[test]
    fn the_notice_shows_for_a_lasting_cut_or_for_failing_requests() {
        let state = |lasting, failures| ConnectionState { lasting, failures, ..ConnectionState::default() }.needs_notice();
        assert!(!state(false, REQUESTS_FAILING_FROM - 1));
        assert!(state(true, 0));
        assert!(state(false, REQUESTS_FAILING_FROM));
    }
}
