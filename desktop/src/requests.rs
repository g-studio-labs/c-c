//! «Por atender»: lo que los agentes esperan de quien mira, con sus botones
//! (`AgentRequests.tsx` y `RequestCard.tsx`, command-and-control-504).
//!
//! Qué se manda por cada botón, cómo quedó uno cerrado y qué falta para
//! poder mandarlo lo decide el core (`cac_core::build_answer`,
//! `request_outcome`); aquí se pinta y se pulsa. Lo propio de esta pantalla
//! es lo que se está escribiendo en cada tarjeta y qué modo tiene abierto
//! (editar, rechazar, «no funciona»).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use cac_core::{because_line, class_is_shadow, class_label, AgentRequest, AnswerDraft, InboxTarget, LinkSegment, MisroutedReason, QuestionSource, RequestContextLink, SEAL_CHECKED, SEAL_FAILED, SEAL_STALE, RequestFile, RequestFileSlot, RequestFilter, RequestKind, RequestScope, RequestStatus, RequestStatusFilter};
use cac_mcp::host::Opened;
use cac_mcp::text_file::Refusal;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable as _, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{error_text, locale, tr};
use crate::theme::Leading as _;

/// Cuánto se espera tras la última tecla antes de buscar.
const SEARCH_AFTER: std::time::Duration = std::time::Duration::from_millis(300);
/// A cuántos píxeles del final visible se pide ya la página siguiente.
const LOAD_BEFORE: f32 = 240.;

/// El texto de un pedido es texto, no markdown: lo que parezca marcado
/// (`*`, `_`, `#`, una lista) se pinta tal cual, y un salto de línea es un
/// salto.
fn escape_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        match ch {
            '\n' => out.push_str("\\\n"),
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#' | '~' | '|' | '&' | '!' | '-' | '+' | '.' | '(' | ')' | '{' | '}' | '=' | '"' | '$' | '%' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

/// Lo abierto en una tarjeta, además de sus botones.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Mode {
    #[default]
    Idle,
    /// «Editar y aprobar»: el borrador en un campo.
    Edit,
    /// «Rechazar»: el motivo, obligatorio.
    Reject,
    /// «No funciona» se pulsó sin nota: ahora la nota es obligatoria.
    Fails,
    /// «No debió llegarme»: se elige la razón y se marca.
    Misrouted,
    /// «No lo voy a correr»: the reason, required.
    Decline,
}

/// Lo que se sabe de una ruta de esta máquina que nombra un pedido: si se
/// puede copiar su contenido (command-and-control-567). Se mira una vez, fuera
/// del hilo de la ventana, con las reglas de adjuntar (`cac_mcp::text_file`).
#[derive(Clone, PartialEq, Eq)]
enum LocalFile {
    Checking,
    Copyable(String),
    Refused(Refusal),
}

/// Un fichero adjunto con más líneas se enseña plegado.
const FOLDED_LINES: usize = 12;

/// Qué se pulsó en un adjunto cuyo contenido hubo que pedir.
enum FileWanted {
    Copy,
    /// Desplegarlo: el id del bloque en pantalla.
    Show(String),
}

/// La clave del contenido de un adjunto: el pedido, su versión y el índice.
fn file_key(code: &str, version: i64, n: usize) -> String {
    format!("{code}#{version}#{n}")
}

/// Lo escrito en una tarjeta. Vive mientras el pedido siga abierto: la lista
/// se vuelve a pedir con cada evento, y lo escrito no se pierde por eso.
struct Card {
    mode: Mode,
    text: Entity<TextareaState>,
    note: Entity<TextareaState>,
    /// La nota de «No debió llegarme»: propia, para que marcar no se lleve ni
    /// llene la de la respuesta.
    misroute_note: Entity<TextareaState>,
    reason: Entity<TextareaState>,
    output: Entity<TextareaState>,
    /// Why a command will not be run.
    decline: Entity<TextareaState>,
    /// «Preguntar».
    question: Entity<TextareaState>,
    /// La razón elegida de «No debió llegarme»; sin elegir no se puede marcar.
    misroute: Option<MisroutedReason>,
    /// La captura adjunta a un pedido de prueba: su ruta y su nombre.
    shot: Option<(String, String)>,
    /// La captura está subiendo.
    shooting: bool,
}

pub struct RequestsView {
    cards: HashMap<String, Card>,
    busy: HashSet<String>,
    /// Por qué no se pudo contestar, por pedido.
    problems: HashMap<String, String>,
    /// El último ID copiado: su botón dice que ya está.
    copied: Option<String>,
    /// Las rutas que nombran los pedidos, por ruta tal como se escribió.
    local_files: HashMap<String, LocalFile>,
    /// Los ficheros adjuntos desplegados (por su id en pantalla).
    unfolded: HashSet<String>,
    /// El contenido de los adjuntos, que la lista no trae: se pide al detalle
    /// la primera vez que hace falta, por `file_key` (rehacer el pedido sube
    /// la versión y lo vuelve a pedir).
    file_contents: HashMap<String, String>,
    /// «Lo que hicieron solos», desplegado.
    solos_open: bool,
    /// Lo que se dice tras pulsar algo que esta app todavía no tiene.
    said: Option<String>,
    /// La búsqueda: se manda un rato después de dejar de escribir, no con
    /// cada tecla (`search_turn` dice cuál es la última).
    search: Entity<InputState>,
    search_turn: u64,
    scroll: ScrollHandle,
    /// El pedido resaltado al que todavía no se ha llevado la vista.
    scroll_to: Option<String>,
    /// El resaltado ya atendido: se atiende una sola vez, la primera vez que su
    /// pedido aparece en la lista.
    shown_highlight: Option<String>,
    /// Las tarjetas en el orden en que quedaron pintadas, para saber si la
    /// lista cambió.
    order: Vec<String>,
    /// Dónde quedó pintada cada tarjeta en el último cuadro, que cada una
    /// anota al pintarse (el `ScrollHandle` de esta versión no da las de sus
    /// hijos).
    tops: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// La primera tarjeta que se veía y a cuántos píxeles del borde de arriba,
    /// anotada cuando la lista cambió. La corrige esa misma tarjeta al pintarse
    /// en su sitio nuevo.
    anchor: Rc<RefCell<Option<(String, Pixels)>>>,
    _subscriptions: Vec<Subscription>,
}

impl RequestsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr(cx, "work:requests.searchPlaceholder")));
        let typing = cx.subscribe(&search, |view: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                view.search_soon(cx);
            }
        });
        Self {
            cards: HashMap::new(),
            busy: HashSet::new(),
            problems: HashMap::new(),
            copied: None,
            local_files: HashMap::new(),
            unfolded: HashSet::new(),
            file_contents: HashMap::new(),
            solos_open: false,
            said: None,
            search,
            search_turn: 0,
            scroll: ScrollHandle::new(),
            scroll_to: None,
            shown_highlight: None,
            order: Vec::new(),
            tops: Rc::default(),
            anchor: Rc::default(),
            _subscriptions: vec![typing],
        }
    }

    /// Lo escrito en la búsqueda va al servidor cuando se deja de escribir.
    fn search_soon(&mut self, cx: &mut Context<Self>) {
        self.search_turn += 1;
        let turn = self.search_turn;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEARCH_AFTER).await;
            this.update(cx, |view, cx| {
                if view.search_turn != turn {
                    return;
                }
                let text = view.search.read(cx).value().to_string();
                let filter = RequestFilter { text, ..Backend::snapshot(cx).read(cx).requests.filter.clone() };
                Self::filter(filter, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Cambiar un filtro vuelve a la primera página de lo filtrado.
    fn filter(filter: RequestFilter, cx: &mut Context<Self>) {
        Backend::run(cx, move |core| async move { core.requests().set_filter(filter).await });
    }

    fn render_filters(&self, filter: &RequestFilter, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        let kinds: Vec<AnyElement> = RequestKind::ALL
            .iter()
            .filter_map(|&kind| {
                let wire = kind.wire()?;
                let on = filter.kinds.contains(&kind);
                let current = filter.clone();
                let button = Button::new(SharedString::from(format!("requests-kind-{wire}"))).small().label(kind.label(locale(cx))).on_click(cx.listener(move |_, _, _, cx| {
                    let mut next = current.clone();
                    if on {
                        next.kinds.retain(|picked| *picked != kind);
                    } else {
                        next.kinds.push(kind);
                    }
                    Self::filter(next, cx);
                }));
                Some(if on { button.secondary() } else { button.ghost() }.into_any_element())
            })
            .collect();
        let statuses: Vec<AnyElement> = [
            (RequestStatusFilter::All, "all"),
            (RequestStatusFilter::Open, "open"),
            (RequestStatusFilter::Resolved, "resolved"),
            (RequestStatusFilter::Withdrawn, "withdrawn"),
        ]
        .into_iter()
        .map(|(status, key)| {
            let current = filter.clone();
            let button = Button::new(SharedString::from(format!("requests-status-{key}")))
                .small()
                .label(tr(cx, &format!("work:requests.statusFilter.{key}")))
                .on_click(cx.listener(move |_, _, _, cx| Self::filter(RequestFilter { status, ..current.clone() }, cx)));
            if filter.status == status { button.secondary() } else { button.ghost() }.into_any_element()
        })
        .collect();
        let group = |id: &'static str, label: String, chips: Vec<AnyElement>| {
            div()
                .id(id)
                .flex()
                .flex_wrap()
                .items_center()
                .gap_0p5()
                .p_0p5()
                .rounded(px(8.))
                .border_1()
                .border_color(border)
                .aria_label(label)
                .children(chips)
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(Input::new(&self.search).id("requests-search"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(group("requests-kinds", tr(cx, "work:requests.filterKind"), kinds))
                    .child(group("requests-statuses", tr(cx, "work:requests.filterStatus"), statuses)),
            )
    }

    /// El final de una lista: dice si está cargando o por qué falló, y
    /// cuando entra en vista (o queda cerca) pide la página siguiente. Lo
    /// pinta cada cuadro, también al deslizar; que no salgan dos peticiones
    /// lo cuida el core.
    fn render_end(&self, id: &'static str, paging: cac_core::RequestPaging, active: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, danger) = (theme.muted_foreground, theme.danger);
        let wants = active && paging.more && !paging.loading && !paging.failed;
        let scroll = self.scroll.clone();
        div()
            .id(id)
            .relative()
            .min_h(px(1.))
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let area = scroll.bounds();
                        if wants && area.size.height > px(0.) && bounds.top() <= area.bottom() + px(LOAD_BEFORE) {
                            Backend::run(cx, |core| async move { core.requests().load_more().await });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .when(active && paging.loading, |this| {
                this.child(div().id(SharedString::from(format!("{id}-loading"))).leading_sm().text_color(muted).child(tr(cx, "work:requests.loadingMore")).test_support())
            })
            .when(active && paging.failed, |this| {
                this.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().id(SharedString::from(format!("{id}-error"))).leading_sm().text_color(danger).child(tr(cx, "work:requests.errLoadMore")).test_support())
                        .child(Button::new(SharedString::from(format!("{id}-retry"))).small().outline().label(tr(cx, "work:requests.retry")).on_click(cx.listener(|_, _, _, cx| {
                            Backend::run(cx, |core| async move { core.requests().load_more().await });
                        }))),
                )
            })
            .test_support()
            .into_any_element()
    }

    fn card(&mut self, code: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.cards.contains_key(code) {
            return;
        }
        let field = |placeholder: String, window: &mut Window, cx: &mut Context<Self>| cx.new(|cx| TextareaState::new(window, cx).placeholder(placeholder).auto_grow(2, 10));
        let text = field(tr(cx, "work:requests.finalText"), window, cx);
        let note = field(tr(cx, "work:requests.noteOptional"), window, cx);
        let misroute_note = field(tr(cx, "work:requests.noteOptional"), window, cx);
        let reason = field(tr(cx, "work:requests.rejectReason"), window, cx);
        let output = field(tr(cx, "work:requests.outputOptional"), window, cx);
        let decline = field(tr(cx, "work:requests.declineReason"), window, cx);
        let question = field(tr(cx, "work:requests.ask.first"), window, cx);
        for input in [&text, &note, &misroute_note, &reason, &output, &decline, &question] {
            // Los botones que piden texto se encienden al escribirlo.
            self._subscriptions.push(cx.subscribe(input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }));
        }
        self.cards.insert(code.to_string(), Card { mode: Mode::Idle, text, note, misroute_note, reason, output, decline, question, misroute: None, shot: None, shooting: false });
    }

    fn value(field: &Entity<TextareaState>, cx: &App) -> String {
        field.read(cx).value().to_string()
    }

    fn set_mode(&mut self, code: &str, mode: Mode, cx: &mut Context<Self>) {
        if let Some(card) = self.cards.get_mut(code) {
            card.mode = mode;
        }
        self.problems.remove(code);
        cx.notify();
    }

    /// «Editar y aprobar»: el campo empieza con el borrador.
    fn start_edit(&mut self, request: &AgentRequest, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.cards.get(&request.code) else { return };
        let draft = request.body.draft.clone();
        card.text.update(cx, |field, cx| {
            field.set_value(draft, window, cx);
            field.focus(window, cx);
        });
        self.set_mode(&request.code, Mode::Edit, cx);
    }

    /// Elige una imagen y la sube a la tarea del pedido: va con la respuesta
    /// de «Funciona» o «No funciona».
    fn pick_screenshot(&mut self, request: &AgentRequest, window: &mut Window, cx: &mut Context<Self>) {
        if self.cards.get(&request.code).is_none_or(|card| card.shooting) {
            return;
        }
        let (code, task_id) = (request.code.clone(), request.task.id.clone());
        let chosen = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            this.update(cx, |this, cx| this.attach_screenshot(code, task_id, path, cx)).ok();
        })
        .detach();
    }

    fn attach_screenshot(&mut self, code: String, task_id: String, path: std::path::PathBuf, cx: &mut Context<Self>) {
        let Some(card) = self.cards.get_mut(&code) else { return };
        card.shooting = true;
        self.problems.remove(&code);
        cx.notify();
        let answer = Backend::ask(cx, move |core| async move {
            let (name, read) = crate::editor::read_incoming(crate::editor::Incoming::Path(path));
            match read {
                Ok(bytes) => core.requests().attach_screenshot(&task_id, &name, bytes).await.map_err(Some),
                Err(error) => Err(error),
            }
        });
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                if let Some(card) = this.cards.get_mut(&code) {
                    card.shooting = false;
                    match result {
                        Ok(shot) => card.shot = Some((shot.url, shot.file_name)),
                        Err(_) => {
                            this.problems.insert(code, tr(cx, "work:requests.errScreenshot"));
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn send(&mut self, code: String, draft: AnswerDraft, cx: &mut Context<Self>) {
        // Lo que no se puede mandar ni se intenta: el botón ya está apagado,
        // esto es por si llega un clic igual.
        if cac_core::build_answer(&draft).is_none() || !self.busy.insert(code.clone()) {
            return;
        }
        self.problems.remove(&code);
        cx.notify();
        let asked = code.clone();
        let answer = Backend::ask(cx, move |core| async move { core.requests().answer(&asked, draft).await });
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.busy.remove(&code);
                match result {
                    Ok(_) => {
                        this.cards.remove(&code);
                    }
                    Err(error) => {
                        let said = error_text(cx, &error, "work:requests.errAnswer");
                        this.problems.insert(code, said);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// «Enviar»: the question goes out and the field is left clean. It answers nothing.
    fn ask(&mut self, code: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.cards.get(&code) else { return };
        let question = Self::value(&card.question, cx).trim().to_string();
        if question.is_empty() || !self.busy.insert(code.clone()) {
            return;
        }
        self.problems.remove(&code);
        cx.notify();
        let asked = code.clone();
        let done = Backend::ask(cx, move |core| async move { core.requests().ask(&asked, &question).await });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = done.await else { return };
            this.update_in(cx, |this, window, cx| {
                this.busy.remove(&code);
                match result {
                    Ok(_) => {
                        if let Some(card) = this.cards.get(&code) {
                            card.question.update(cx, |field, cx| field.set_value("", window, cx));
                        }
                    }
                    Err(error) => {
                        let said = error_text(cx, &error, "work:requests.ask.error");
                        this.problems.insert(code, said);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The two answers to «maybe no longer needed».
    fn settle_doubt(&mut self, code: String, keep: bool, cx: &mut Context<Self>) {
        if !self.busy.insert(code.clone()) {
            return;
        }
        self.problems.remove(&code);
        cx.notify();
        let asked = code.clone();
        let done = Backend::ask(cx, move |core| async move {
            match keep {
                true => core.requests().still_needed(&asked).await,
                false => core.requests().no_longer_needed(&asked).await,
            }
        });
        cx.spawn(async move |this, cx| {
            let Ok(result) = done.await else { return };
            this.update(cx, |this, cx| {
                this.busy.remove(&code);
                if let Err(error) = result {
                    let said = error_text(cx, &error, "work:requests.errAnswer");
                    this.problems.insert(code, said);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn reopen(&mut self, code: String, cx: &mut Context<Self>) {
        if !self.busy.insert(code.clone()) {
            return;
        }
        self.problems.remove(&code);
        cx.notify();
        let asked = code.clone();
        let done = Backend::ask(cx, move |core| async move { core.requests().reopen(&asked).await });
        cx.spawn(async move |this, cx| {
            let Ok(result) = done.await else { return };
            this.update(cx, |this, cx| {
                this.busy.remove(&code);
                if let Err(error) = result {
                    let said = error_text(cx, &error, "work:requests.errAnswer");
                    this.problems.insert(code, said);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn toggle(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.unfolded.remove(key) {
            self.unfolded.insert(key.to_string());
        }
        cx.notify();
    }

    /// «Marcar»: dice por qué no debió llegarle. Con su propia nota (opcional). Sale bien → el pedido sigue donde estaba, con su marca.
    fn mark_misrouted(&mut self, code: String, cx: &mut Context<Self>) {
        let Some(card) = self.cards.get(&code) else { return };
        let (Some(reason), note) = (card.misroute, Self::value(&card.misroute_note, cx)) else { return };
        if !self.busy.insert(code.clone()) {
            return;
        }
        self.problems.remove(&code);
        cx.notify();
        let asked = code.clone();
        let done = Backend::ask(cx, move |core| async move { core.requests().mark_misrouted(&asked, reason, &note).await });
        cx.spawn(async move |this, cx| {
            let Ok(result) = done.await else { return };
            this.update(cx, |this, cx| {
                this.busy.remove(&code);
                match result {
                    Ok(_) => {
                        if let Some(card) = this.cards.get_mut(&code) {
                            card.mode = Mode::Idle;
                            card.misroute = None;
                        }
                    }
                    Err(error) => {
                        let said = error_text(cx, &error, "work:requests.misrouted.errMark");
                        this.problems.insert(code, said);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Un enlace del pedido: una ruta de la app, a su sitio aquí en la
    /// organización del pedido; lo demás (una dirección de cac o de fuera,
    /// una ruta que esta app no tiene) lo decide `links::open`.
    fn open_link(&mut self, url: String, org_id: String, cx: &mut Context<Self>) {
        if !url.starts_with('/') || url.starts_with("//") || cac_core::link_target(&url) == InboxTarget::NotHere {
            crate::links::open(&url, cx);
            return;
        }
        Backend::run(cx, move |core| async move {
            core.inbox().open(&url, &org_id).await;
        });
    }

    /// Lo que llega no mueve lo que se lee: si la lista cambia (un pedido
    /// nuevo entra por encima, se contesta uno, se abre «Resueltos»), la primera
    /// tarjeta que se veía se queda a la misma altura. Se anota antes de que se
    /// pinte la lista nueva y esa tarjeta, al pintarse, corrige lo que se
    /// desliza (`AgentRequests.tsx` lo hace con el anclaje del navegador).
    fn keep_reading(&mut self, shown: Vec<String>) {
        let changed = self.order != shown;
        let area = self.scroll.bounds();
        let mut anchor = self.anchor.borrow_mut();
        // Si la tarjeta anotada se fue (se contestó), no hay a quién corregir.
        if anchor.as_ref().is_some_and(|(code, _)| !shown.contains(code)) {
            *anchor = None;
        }
        if self.scroll_to.is_some() {
            *anchor = None;
        } else if changed && anchor.is_none() && area.size.height > px(0.) {
            let tops = self.tops.borrow();
            *anchor = self.order.iter().find_map(|code| {
                let card = tops.get(code)?;
                (card.bottom() > area.top()).then(|| (code.clone(), card.top() - area.top()))
            });
        }
        drop(anchor);
        self.order = shown;
    }

    /// Un enlace dentro de un texto del pedido: la web, al navegador; una
    /// pantalla de la app, dentro; una ruta, con el sistema, y si no existe se
    /// dice.
    fn follow(&mut self, target: LinkSegment, org_id: String, cx: &mut Context<Self>) {
        match target {
            LinkSegment::Url(url) => crate::links::open(&url, cx),
            LinkSegment::AppRoute { route, .. } => self.open_link(route, org_id, cx),
            LinkSegment::Path { path, .. } => {
                // Mirar si existe puede tardar (una ruta de red): fuera del hilo de la ventana.
                let shown = path.clone();
                cx.spawn(async move |this, cx| {
                    let result = cx.background_executor().spawn(async move { open_path(&path) }).await;
                    this.update(cx, |this, cx| {
                        let Some(line) = crate::files::failure_line(&result, &shown, locale(cx)) else { return };
                        this.said = Some(line);
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
            LinkSegment::Text(_) => {}
        }
    }

    /// Texto corriente que se puede seleccionar con el ratón y copiar (cursor
    /// de texto, doble clic para una palabra, Ctrl/⌘+C).
    fn selectable(id: String, text: String) -> AnyElement {
        div().id(SharedString::from(id.clone())).cursor_text().child(gpui_kit::base::SelectableText::new(SharedString::from(format!("{id}-text")), text)).test_support().into_any_element()
    }

    /// Un texto del pedido, seleccionable, con sus enlaces pintados y
    /// pulsables. Sin enlaces, texto corriente; con ellos, markdown pintado
    /// por `TextView` (que sí deja seleccionar) donde cada enlace apunta a
    /// `cac-link:N`, el índice del segmento que se sigue al pulsarlo.
    fn rich(&self, id: String, text: &str, org_id: &str, cx: &mut Context<Self>) -> AnyElement {
        // El markdown se come la sangría del principio (y con cuatro espacios la
        // pinta como bloque de código): se saca y se devuelve como margen.
        let body = text.trim_start();
        let indent: usize = text[..text.len() - body.len()].chars().map(|ch| if ch == '\t' { 4 } else { 1 }).sum();
        if indent > 0 && !body.is_empty() {
            let inner = self.rich(id, body, org_id, cx);
            return div().pl(px(indent as f32 * 7.)).child(inner).into_any_element();
        }
        let segments = cac_core::link_segments(text);
        if segments.iter().all(|segment| matches!(segment, LinkSegment::Text(_))) {
            return Self::selectable(id, text.to_string()).into_any_element();
        }
        let (mut painted, mut targets) = (String::new(), Vec::new());
        for segment in segments {
            match &segment {
                LinkSegment::Text(text) => painted.push_str(&escape_markdown(text)),
                LinkSegment::Url(shown) | LinkSegment::Path { shown, .. } | LinkSegment::AppRoute { shown, .. } => {
                    // Dentro del texto de un enlace el pintor no deshace las barras: sólo se
                    // protegen los corchetes.
                    painted.push_str(&format!("[{}](cac-link:{})", shown.replace('[', "(").replace(']', ")"), targets.len()));
                    targets.push(segment.clone());
                }
            }
        }
        let paths: Vec<bool> = targets.iter().map(|target| matches!(target, LinkSegment::Path { .. })).collect();
        let (view, org_id) = (cx.entity().downgrade(), org_id.to_string());
        let hint = tr(cx, "work:requests.openPath");
        let at = |url: &str| url.strip_prefix("cac-link:").and_then(|n| n.parse::<usize>().ok());
        let follow = move |url: &SharedString, _: &ClickEvent, _: &mut Window, cx: &mut App| {
            if let Some(target) = at(url).and_then(|n| targets.get(n)).cloned() {
                let org_id = org_id.clone();
                view.update(cx, |this, cx| this.follow(target, org_id, cx)).ok();
            }
        };
        let view_text = crate::diagrams::markdown(SharedString::from(format!("{id}-text")), painted)
            .style(crate::theme::md_body_style(cx))
            .on_link_click(follow)
            .link_tooltip(move |url, window, cx| {
                if at(url).and_then(|n| paths.get(n).copied()).unwrap_or(false) {
                    gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(window, cx)
                } else {
                    gpui_kit::component::tooltip::Tooltip::new(url.clone()).build(window, cx)
                }
            });
        div().id(SharedString::from(id)).min_w_0().max_w_full().leading_sm().child(view_text).test_support().into_any_element()
    }

    fn copy(&mut self, text: String, code: Option<String>, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.copied = code;
        cx.notify();
    }

    /// Mira una vez si una ruta se puede copiar; mientras, no se ofrece nada.
    fn check_local_file(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.local_files.contains_key(path) {
            return;
        }
        self.local_files.insert(path.to_string(), LocalFile::Checking);
        let asked = path.to_string();
        cx.spawn(async move |this, cx| {
            let looked = asked.clone();
            let result = cx.background_executor().spawn(async move { cac_mcp::text_file::check(&looked) }).await;
            this.update(cx, |this, cx| {
                let state = match result {
                    Ok(_) => LocalFile::Copyable(file_name(&asked)),
                    Err(why) => LocalFile::Refused(why),
                };
                this.local_files.insert(asked, state);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// «Copiar apply.sql» de una ruta: se lee al pulsar (pudo cambiar desde
    /// que se miró), y si ya no se puede, se dice por qué.
    fn copy_local_file(&mut self, path: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let read = path.clone();
            let result = cx.background_executor().spawn(async move { cac_mcp::text_file::read(&read) }).await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(file) => {
                        this.copy(file.content, None, cx);
                        this.said = Some(cac_core::text_with(locale(cx), "work:requests.fileCopied", &[("name", &file.name)]));
                    }
                    Err(why) => {
                        this.said = Some(refusal_line(&file_name(&path), &why, cx));
                        this.local_files.insert(path, LocalFile::Refused(why));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Debajo de un texto que nombra ficheros de esta máquina: por cada uno,
    /// «Copiar <nombre>» a la vista (jose: de un botonazo, sin pedírselo al
    /// agente) y «Mostrar en la carpeta» aparte; o por qué no se puede copiar.
    /// Una carpeta no lleva nada: pulsarla ya la abre.
    fn path_actions(&mut self, id: &str, texts: &[&str], cx: &mut Context<Self>) -> Option<AnyElement> {
        let mut paths: Vec<String> = Vec::new();
        for text in texts {
            for segment in cac_core::link_segments(text) {
                if let LinkSegment::Path { path, .. } = segment {
                    if !paths.contains(&path) {
                        paths.push(path);
                    }
                }
            }
        }
        let mut rows: Vec<AnyElement> = Vec::new();
        for (n, path) in paths.into_iter().enumerate() {
            self.check_local_file(&path, cx);
            let state = self.local_files.get(&path).cloned().unwrap_or(LocalFile::Checking);
            let copy: AnyElement = match state {
                LocalFile::Checking | LocalFile::Refused(Refusal::NotAFile) => continue,
                LocalFile::Copyable(name) => {
                    let target = path.clone();
                    Button::new(SharedString::from(format!("{id}-copy-path-{n}")))
                        .outline()
                        .small()
                        .icon(Icon::new(Lucide::Copy))
                        .label(cac_core::text_with(locale(cx), "work:requests.copyFile", &[("name", &name)]))
                        .on_click(cx.listener(move |this, _, _, cx| this.copy_local_file(target.clone(), cx)))
                        .into_any_element()
                }
                LocalFile::Refused(why) => {
                    let line = refusal_line(&file_name(&path), &why, cx);
                    div()
                        .id(SharedString::from(format!("{id}-cannot-copy-{n}")))
                        .aria_label(line.clone())
                        .leading_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(line)
                        .test_support()
                        .into_any_element()
                }
            };
            let shown = path.clone();
            let reveal_button = Button::new(SharedString::from(format!("{id}-reveal-path-{n}")))
                .ghost()
                .small()
                .icon(Icon::new(Lucide::FolderOpen))
                .tooltip(tr(cx, "work:requests.revealPath"))
                .on_click(cx.listener(move |this, _, _, cx| this.reveal_in_folder(shown.clone(), cx)));
            rows.push(div().flex().flex_wrap().items_center().gap_2().child(copy).child(reveal_button).into_any_element());
        }
        (!rows.is_empty()).then(|| div().id(SharedString::from(format!("{id}-paths"))).flex().flex_col().gap_1().children(rows).into_any_element())
    }

    fn reveal_in_folder(&mut self, path: String, cx: &mut Context<Self>) {
        let shown = path.clone();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { reveal(&path) }).await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(()) => return,
                    Err(cac_mcp::host::RevealError::Failed(_)) => this.said = Some(tr(cx, "common:last.openLinkFailed")),
                    Err(_) => this.said = Some(cac_core::text_with(locale(cx), "work:requests.pathMissing", &[("path", &shown)])),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Un fichero adjunto: «Copiar <nombre>» a la vista y su contenido en mono,
    /// plegado si es largo. El contenido es texto: ni enlaces ni nada que se
    /// pulse (lo escribió un agente). La lista no trae el contenido: copiar o
    /// desplegar lo pide al detalle del pedido.
    fn file_block(&mut self, request: &AgentRequest, n: usize, file: &RequestFile, cx: &mut Context<Self>) -> AnyElement {
        let code = request.code.clone();
        let id = format!("request-file-{code}-{n}");
        let key = file_key(&code, request.version, n);
        let content = if file.has_content() { Some(file.content.clone()) } else { self.file_contents.get(&key).cloned() };
        let unfolded = self.unfolded.contains(&id);
        let name = file.name.clone();
        let copy = {
            let (content, name, code) = (content.clone(), name.clone(), code.clone());
            Button::new(SharedString::from(format!("{id}-copy")))
                .outline()
                .small()
                .icon(Icon::new(Lucide::Copy))
                .label(cac_core::text_with(locale(cx), "work:requests.copyFile", &[("name", &file.name)]))
                .on_click(cx.listener(move |this, _, _, cx| match &content {
                    Some(content) => this.copy_file(content.clone(), &name, cx),
                    None => this.fetch_file(code.clone(), n, name.clone(), FileWanted::Copy, cx),
                }))
        };
        let Some(content) = content else {
            // Sin contenido todavía: «Ver el contenido» lo trae y lo despliega.
            let show = {
                let (code, name, id) = (code.clone(), name.clone(), id.clone());
                Button::new(SharedString::from(format!("{id}-fold")))
                    .ghost()
                    .small()
                    .label(tr(cx, "work:requests.showFile"))
                    .on_click(cx.listener(move |this, _, _, cx| this.fetch_file(code.clone(), n, name.clone(), FileWanted::Show(id.clone()), cx)))
            };
            return div().flex().flex_wrap().items_center().gap_2().child(copy).child(show).into_any_element();
        };
        let total = content.lines().count();
        let shown = if total > FOLDED_LINES && !unfolded { content.lines().take(FOLDED_LINES).collect::<Vec<_>>().join("\n") } else { content.clone() };
        let toggle = (total > FOLDED_LINES).then(|| {
            let key = id.clone();
            let label = if unfolded { tr(cx, "work:requests.fold") } else { cac_core::text_with(locale(cx), "work:requests.unfold", &[("count", &total.to_string())]) };
            Button::new(SharedString::from(format!("{id}-fold")))
                .ghost()
                .small()
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.unfolded.remove(&key) {
                        this.unfolded.insert(key.clone());
                    }
                    cx.notify();
                }))
        });
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().flex().flex_wrap().items_center().gap_2().child(copy).children(toggle))
            .child(self.block(format!("{id}-content"), shown, true, None, cx).test_support())
            .into_any_element()
    }

    fn copy_file(&mut self, content: String, name: &str, cx: &mut Context<Self>) {
        self.copy(content, None, cx);
        self.said = Some(cac_core::text_with(locale(cx), "work:requests.fileCopied", &[("name", name)]));
    }

    /// Pide al detalle del pedido el contenido de sus ficheros, lo guarda y
    /// hace lo que se pulsó: copiar el que se pidió o desplegarlo.
    fn fetch_file(&mut self, code: String, n: usize, name: String, wanted: FileWanted, cx: &mut Context<Self>) {
        let asked = code.clone();
        let files = Backend::ask(cx, move |core| async move { core.requests().files_of(&asked).await });
        cx.spawn(async move |this, cx| {
            let Ok(result) = files.await else { return };
            this.update(cx, |this, cx| {
                // El detalle trae los ficheros en el mismo orden que la lista:
                // se guardan todos, con la versión que trae (si se rehízo, la
                // lista nueva los encuentra), y el nombre confirma el pulsado.
                let Ok(detail) = result else {
                    this.said = Some(cac_core::text_with(locale(cx), "work:requests.fileFailed", &[("name", &name)]));
                    cx.notify();
                    return;
                };
                for (i, file) in detail.files.iter().enumerate().filter(|(_, file)| file.has_content()) {
                    this.file_contents.insert(file_key(&code, detail.version, i), file.content.clone());
                }
                let files = detail.files;
                let found = files.into_iter().nth(n).filter(|file| file.name == name && file.has_content());
                match found {
                    Some(file) => {
                        match wanted {
                            FileWanted::Copy => this.copy_file(file.content, &name, cx),
                            FileWanted::Show(id) => {
                                this.unfolded.insert(id);
                            }
                        }
                    }
                    None => this.said = Some(cac_core::text_with(locale(cx), "work:requests.fileFailed", &[("name", &name)])),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Los adjuntos de un sitio de la tarjeta, o nada.
    fn files_in(&mut self, request: &AgentRequest, slot: RequestFileSlot, cx: &mut Context<Self>) -> Vec<AnyElement> {
        request.body.files.iter().enumerate().filter(|(_, file)| file.slot() == slot).map(|(n, file)| self.file_block(request, n, file, cx)).collect()
    }

    fn render_card(&mut self, request: &AgentRequest, highlighted: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let open = request.status == RequestStatus::Open;
        let can_mark = Backend::snapshot(cx).read(cx).requests.can_mark_misrouted(request);
        if (open && request.can_answer) || can_mark {
            self.card(&request.code, window, cx);
        }
        let language = locale(cx);
        let theme = cx.theme().clone();
        let (border, muted, primary, mono) = (theme.border, theme.muted_foreground, theme.primary, theme.mono_font_family.clone());
        let code = request.code.clone();
        let (policy_mode, shows_class, because) = {
            let state = &Backend::snapshot(cx).read(cx).requests;
            (state.policy_mode, state.shows_class(request), because_line(request, state.rule_of(request), language))
        };
        let copied = self.copied.as_deref() == Some(code.as_str());
        let task_request = request.clone();
        let age = cac_core::time_ago(&request.created_at, &chrono::Utc::now(), language);
        let mut asked = cac_core::text_with(language, "work:requests.askedBy", &[("name", &request.requested_by.name)]);
        if request.via == "mcp" {
            asked = format!("{asked} {}", tr(cx, "work:requests.viaAgent"));
        }
        let asked = format!("{asked} · {}", cac_core::text_with(language, "work:requests.waitsOn", &[("name", &request.requested_of.name)]));
        let copy_label = cac_core::text_with(language, "work:requests.copyId", &[("code", &code)]);
        let copy_code = code.clone();

        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .id(SharedString::from(format!("request-kind-{code}")))
                    .px_2()
                    .py_0p5()
                    .rounded(px(6.))
                    .bg(theme.secondary)
                    .text_color(theme.secondary_foreground)
                    .leading_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .child(request.kind.label(language))
                    .test_support(),
            )
            .children(shows_class.then(|| {
                let shadow = class_is_shadow(policy_mode, request);
                let label = format!("{} · {}", request.class, class_label(request.class, language));
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .id(SharedString::from(format!("request-class-{code}")))
                            .px_2()
                            .py_0p5()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(border)
                            .leading_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .aria_label(label.clone())
                            .child(label)
                            .test_support(),
                    )
                    .when(shadow, |this| {
                        let hint = tr(cx, "work:requests.class.shadowHint");
                        this.child(
                            div()
                                .id(SharedString::from(format!("request-shadow-{code}")))
                                .px_2()
                                .py_0p5()
                                .rounded(px(6.))
                                .bg(theme.warning.opacity(0.15))
                                .text_color(theme.warning)
                                .leading_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(window, cx))
                                .child(tr(cx, "work:requests.class.shadow"))
                                .test_support(),
                        )
                    })
            }))
            .children(request.seal.as_ref().filter(|seal| open && seal.state == SEAL_CHECKED).map(|_| {
                let key = format!("request-sources-{code}");
                let hint = tr(cx, "work:requests.seal.chipHint");
                let label = tr(cx, "work:requests.seal.chip");
                div()
                    .id(SharedString::from(format!("request-seal-{code}")))
                    .px_2()
                    .py_0p5()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(theme.info)
                    .text_color(theme.info)
                    .leading_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(window, cx))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(&key, cx)))
                    .aria_label(label.clone())
                    .child(label)
                    .test_support()
            }))
            .child(
                div()
                    .id(SharedString::from(format!("request-task-{code}")))
                    .min_w_0()
                    .truncate()
                    .leading_xs()
                    .text_color(muted)
                    .cursor_pointer()
                    .hover(|style| style.underline())
                    .tooltip({
                        let hint = tr(cx, "work:requests.openTask");
                        move |window, cx| gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(window, cx)
                    })
                    .on_click(move |_, _, cx| {
                        let request = task_request.clone();
                        Backend::run(cx, move |core| async move {
                            core.requests().open_task(&request).await;
                        });
                    })
                    .child(request.task_line())
                    .test_support(),
            )
            .child(div().leading_xs().text_color(muted).child(format!("· {age}")))
            .child(
                Button::new(SharedString::from(format!("request-copy-{code}")))
                    .outline()
                    .xsmall()
                    .ml_auto()
                    .icon(Icon::new(if copied { Lucide::Check } else { Lucide::Copy }))
                    .child(div().font_family(mono.clone()).child(code.clone()))
                    .tooltip(copy_label)
                    .on_click(cx.listener(move |this, _, _, cx| this.copy(copy_code.clone(), Some(copy_code.clone()), cx))),
            );

        let (question, source) = request.question();
        let question_id = match source {
            QuestionSource::Summary => format!("request-summary-{code}"),
            QuestionSource::Body | QuestionSource::Context => format!("request-question-{code}"),
        };
        let headline = self.rich(question_id.clone(), question, &request.org_id, cx);
        let headline_paths = self.path_actions(&question_id, &[question], cx);
        let recommendation = request.recommendation().map(|text| self.said_line("recommendation", "work:requests.recommendation", primary, text, request, cx));
        let if_no = request.if_no().filter(|_| open).map(|text| self.said_line("ifno", "work:requests.ifNo", muted, text, request, cx));
        let seal = request.seal.as_ref().filter(|_| open).and_then(|seal| self.render_seal(request, seal, cx));
        let from_task = request.task_context.as_ref().filter(|_| open).map(|context| self.render_from_task(request, context, cx));
        let checked = self.render_checked(request, source, asked, because, cx);
        let (tops, anchor, scroll, noted) = (self.tops.clone(), self.anchor.clone(), self.scroll.clone(), code.clone());
        let mut column = div()
            .id(SharedString::from(format!("request-{code}")))
            .relative()
            .child(
                canvas(
                    move |bounds, window, _| {
                        tops.borrow_mut().insert(noted.clone(), bounds);
                        // Si esta es la tarjeta que se leía, y la lista nueva
                        // la dejó en otro sitio, se sube o baja lo que se desliza
                        // lo que se movió y se pinta otra vez.
                        let was = anchor.borrow().as_ref().filter(|(code, _)| *code == noted).map(|(_, was)| *was);
                        if let Some(was) = was {
                            anchor.borrow_mut().take();
                            let moved = (bounds.top() - scroll.bounds().top()) - was;
                            if moved.abs() > px(0.5) {
                                let offset = scroll.offset();
                                scroll.set_offset(point(offset.x, offset.y - moved));
                                window.refresh();
                            }
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded(px(10.))
            .border_1()
            .border_color(if highlighted { primary } else { border })
            .when(highlighted, |this| {
                this.shadow(vec![BoxShadow { color: primary, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(1.), inset: false }])
            })
            .bg(crate::theme::css_color("raised", cx))
            .leading_sm()
            .child(header)
            .child(div().whitespace_normal().text_size(rems(1.)).font_weight(FontWeight::SEMIBOLD).child(headline))
            .children(headline_paths)
            .children(recommendation)
            .children(if_no)
            .when(open && request.doubt == "task_done", |this| {
                let line = tr(cx, "work:requests.doubtTaskDone");
                this.child(
                    div()
                        .id(SharedString::from(format!("request-doubt-{code}")))
                        .flex()
                        .flex_col()
                        .px_3()
                        .py_2()
                        .rounded(px(6.))
                        .bg(theme.warning.opacity(0.15))
                        .leading_xs()
                        .aria_label(line.clone())
                        .child(div().text_color(theme.warning).child(line))
                        .child(div().text_color(muted).child(tr(cx, "work:requests.doubtNote")))
                        .when(request.can_answer, |this| {
                            let busy = self.busy.contains(&code);
                            let button = |name: &str, label: &str, keep: bool, cx: &mut Context<Self>| {
                                let asked = code.clone();
                                Button::new(SharedString::from(format!("request-{name}-{code}")))
                                    .outline()
                                    .small()
                                    .label(tr(cx, label))
                                    .disabled(busy)
                                    .on_click(cx.listener(move |this, _, _, cx| this.settle_doubt(asked.clone(), keep, cx)))
                            };
                            let gone = button("unneeded", "work:requests.noLongerNeeded", false, cx);
                            let still = button("needed", "work:requests.stillNeeded", true, cx);
                            this.child(div().flex().flex_wrap().gap_2().pt_1().child(gone).child(still))
                        })
                        .test_support(),
                )
            })
            .children(seal)
            .child(self.render_body(request, cx))
            .children(request.thread_comment.as_ref().filter(|_| open).map(|comment| self.render_comment(request, comment, cx)));
        column = if open {
            if request.can_answer {
                column
                    .when(request.answers_in_person(policy_mode), |this| {
                        this.child(
                            div()
                                .id(SharedString::from(format!("request-in-person-{code}")))
                                .px_3()
                                .py_2()
                                .rounded(px(6.))
                                .bg(theme.warning.opacity(0.15))
                                .text_color(theme.warning)
                                .leading_xs()
                                .child(tr(cx, "work:requests.inPerson"))
                                .test_support(),
                        )
                    })
                    .map(|this| {
                        let ask = self.ask_button(request, cx);
                        let controls = self.render_controls(request, ask, cx);
                        this.child(controls)
                    })
                    .children(self.render_thread(request, cx))
            } else {
                column.child(
                    div()
                        .id(SharedString::from(format!("request-not-yours-{code}")))
                        .leading_xs()
                        .text_color(muted)
                        .child(cac_core::text_with(language, "work:requests.notYours", &[("name", &request.requested_of.name)]))
                        .test_support(),
                )
            }
        } else {
            let reopen = (request.can_reopen() && can_mark).then(|| {
                let again = code.clone();
                div().flex().child(
                    Button::new(SharedString::from(format!("request-reopen-{code}")))
                        .outline()
                        .small()
                        .label(tr(cx, "work:requests.reopen"))
                        .disabled(self.busy.contains(&code))
                        .on_click(cx.listener(move |this, _, _, cx| this.reopen(again.clone(), cx))),
                )
            });
            column.child(self.render_outcome(request, cx)).children(reopen)
        };
        column = column.children(from_task).child(checked);
        if can_mark || (open && request.can_answer) {
            column = column.child(self.render_misrouted(request, cx));
        }
        if let Some(problem) = self.problems.get(&code) {
            column = column.child(div().id(SharedString::from(format!("request-problem-{code}"))).leading_xs().text_color(theme.danger).aria_label(problem.clone()).child(problem.clone()).test_support());
        }
        column.test_support().into_any_element()
    }

    fn decline_unsupported(code: &str, cx: &App) -> AnyElement {
        let line = tr(cx, "work:requests.declineUnsupported");
        div()
            .id(SharedString::from(format!("request-decline-unsupported-{code}")))
            .leading_xs()
            .text_color(cx.theme().muted_foreground)
            .aria_label(line.clone())
            .child(line)
            .test_support()
            .into_any_element()
    }

    /// What the person wrote on the thread. It answers nothing: the buttons stay.
    fn render_comment(&mut self, request: &AgentRequest, comment: &cac_core::RequestThreadComment, cx: &mut Context<Self>) -> AnyElement {
        let code = request.code.clone();
        let muted = cx.theme().muted_foreground;
        let title = match request.can_answer {
            true => tr(cx, "work:requests.thread.mine"),
            false => cac_core::text_with(locale(cx), "work:requests.thread.theirs", &[("name", &request.requested_of.name)]),
        };
        let excerpt = self.rich(format!("request-comment-excerpt-{code}"), &comment.excerpt, &request.org_id, cx);
        let link = (!comment.url.is_empty()).then(|| {
            let (url, org) = (comment.url.clone(), request.org_id.clone());
            div()
                .flex()
                .child(
                    div()
                        .id(SharedString::from(format!("request-comment-open-{code}")))
                        .leading_xs()
                        .text_color(cx.theme().link)
                        .cursor_pointer()
                        .hover(|style| style.underline())
                        .on_click(cx.listener(move |this, _, _, cx| this.open_link(url.clone(), org.clone(), cx)))
                        .child(tr(cx, "work:requests.thread.open"))
                        .test_support(),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .rounded(px(6.))
            .border_1()
            .border_color(cx.theme().info)
            .child(
                div()
                    .id(SharedString::from(format!("request-comment-{code}")))
                    .font_weight(FontWeight::MEDIUM)
                    .aria_label(title.clone())
                    .child(title)
                    .test_support(),
            )
            .child(div().whitespace_normal().child(excerpt))
            .child(div().leading_xs().text_color(muted).child(tr(cx, "work:requests.thread.note")))
            .children(link)
            .into_any_element()
    }

    /// «Recomiendo» and «Si dices que no»: a label and its line.
    fn said_line(&mut self, name: &str, label: &str, color: Hsla, text: &str, request: &AgentRequest, cx: &mut Context<Self>) -> AnyElement {
        let value = self.rich(format!("request-{name}-{}", request.code), text, &request.org_id, cx);
        div()
            .flex()
            .items_start()
            .gap_3()
            .child(div().flex_none().w(px(112.)).leading_xs().text_color(color).child(tr(cx, label)))
            .child(div().flex_1().min_w_0().whitespace_normal().child(value))
            .into_any_element()
    }

    /// One row of «De la tarea»: a title that opens when it has somewhere to.
    fn task_row(&mut self, id: String, label: &str, link: &RequestContextLink, org_id: &str, cx: &mut Context<Self>) -> AnyElement {
        let value = div().id(SharedString::from(id.clone())).flex_1().min_w_0().whitespace_normal().aria_label(link.title.clone());
        let value = if link.url.is_empty() {
            value.child(Self::selectable(format!("{id}-text"), link.title.clone()))
        } else {
            let (url, org) = (link.url.clone(), org_id.to_string());
            let hint = link.url.clone();
            value
                .cursor_pointer()
                .text_color(cx.theme().link)
                .hover(|style| style.underline())
                .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(window, cx))
                .on_click(cx.listener(move |this, _, _, cx| this.open_link(url.clone(), org.clone(), cx)))
                .child(link.title.clone())
        };
        div()
            .flex()
            .items_start()
            .gap_3()
            .child(div().flex_none().w(px(112.)).leading_xs().text_color(cx.theme().muted_foreground).child(tr(cx, label)))
            .child(value.test_support())
            .into_any_element()
    }

    /// What the server read from the task: where it stands and what is linked
    /// to it. The agent writes none of it.
    fn render_from_task(&mut self, request: &AgentRequest, context: &cac_core::RequestTaskContext, cx: &mut Context<Self>) -> AnyElement {
        let code = request.code.clone();
        let org = request.org_id.clone();
        let muted = cx.theme().muted_foreground;
        let mut rows: Vec<AnyElement> = Vec::new();
        if !context.has_links() {
            let line = tr(cx, "work:requests.fromTask.nothing");
            rows.push(div().id(SharedString::from(format!("request-from-nothing-{code}"))).leading_xs().text_color(muted).aria_label(line.clone()).child(line).test_support().into_any_element());
        }
        if !context.where_.is_empty() {
            let day = context.where_at.as_deref().and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok()).map(|at| cac_core::short_date(locale(cx), at.with_timezone(&chrono::Local).date_naive()));
            let title = match day {
                Some(day) => format!("{day} · {}", context.where_),
                None => context.where_.clone(),
            };
            let link = RequestContextLink { title, url: String::new() };
            rows.push(self.task_row(format!("request-from-where-{code}"), "work:requests.fromTask.where", &link, &org, cx));
        }
        for (name, label, links) in [
            ("requirement", "work:requests.fromTask.requirement", &context.requirements),
            ("page", "work:requests.fromTask.page", &context.pages),
            ("decision", "work:requests.fromTask.decision", &context.decisions),
            ("pr", "work:requests.fromTask.pr", &context.prs),
        ] {
            for (n, link) in links.iter().enumerate() {
                rows.push(self.task_row(format!("request-from-{name}-{code}-{n}"), label, link, &org, cx));
            }
        }
        let open_task = (!context.has_links()).then(|| {
            let asked = request.clone();
            div().flex().child(Button::new(SharedString::from(format!("request-from-open-{code}"))).ghost().small().label(tr(cx, "work:requests.openTask")).on_click(move |_, _, cx| {
                let asked = asked.clone();
                Backend::run(cx, move |core| async move {
                    core.requests().open_task(&asked).await;
                });
            }))
        });
        div()
            .id(SharedString::from(format!("request-from-{code}")))
            .flex()
            .flex_col()
            .gap_1()
            .pt_3()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(Self::field_label(tr(cx, "work:requests.fromTask.title"), cx))
            .children(rows)
            .children(open_task)
            .test_support()
            .into_any_element()
    }

    /// «Lo comprobado y por qué te llega», folded: everything the card does not
    /// need to be answered.
    fn render_checked(&mut self, request: &AgentRequest, source: QuestionSource, asked: String, because: Option<String>, cx: &mut Context<Self>) -> AnyElement {
        let code = request.code.clone();
        let key = format!("request-checked-{code}");
        let unfolded = self.unfolded.contains(&key);
        let (muted, foreground) = (cx.theme().muted_foreground, cx.theme().foreground);
        let label = tr(cx, "work:requests.checkedFold");
        let toggle = {
            let key = key.clone();
            div()
                .id(SharedString::from(key.clone()))
                .flex()
                .items_center()
                .gap_1()
                .leading_xs()
                .text_color(muted)
                .cursor_pointer()
                .hover(move |style| style.text_color(foreground))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.unfolded.remove(&key) {
                        this.unfolded.insert(key.clone());
                    }
                    cx.notify();
                }))
                .child(Icon::new(if unfolded { Lucide::ChevronDown } else { Lucide::ChevronRight }).size_4())
                .aria_label(label.clone())
                .child(label)
                .test_support()
        };
        let column = div().flex().flex_col().gap_2().child(toggle);
        if !unfolded {
            return column.into_any_element();
        }
        let context = request.context.clone().unwrap_or_default();
        let org = request.org_id.clone();
        let mut fields: Vec<AnyElement> = Vec::new();
        if source != QuestionSource::Summary && !request.summary.is_empty() {
            let id = format!("request-summary-{code}");
            let text = self.rich(id.clone(), &request.summary, &org, cx);
            let paths = self.path_actions(&id, &[&request.summary], cx);
            fields.push(Self::field(tr(cx, "work:requests.summary"), text, paths.into_iter().collect(), cx).into_any_element());
        }
        if source == QuestionSource::Context && !request.body.question.is_empty() && request.body.question != context.question {
            let id = format!("request-body-question-{code}");
            let text = self.rich(id.clone(), &request.body.question, &org, cx);
            let paths = self.path_actions(&id, &[&request.body.question], cx);
            fields.push(div().flex().flex_col().gap_1().child(text).children(paths).into_any_element());
        }
        // «If you say no» is up front for approving and running, and a decision
        // has each consequence in its option; any other kind keeps it here.
        let if_no = match request.kind {
            RequestKind::ApproveMessage | RequestKind::Run | RequestKind::Decide => String::new(),
            _ => context.if_no.clone(),
        };
        for (name, label, text) in [
            ("why", "work:requests.context.why", context.why),
            ("checked", "work:requests.context.checked", context.checked),
            ("ifYes", "work:requests.context.ifYes", context.if_yes),
            ("ifNo", "work:requests.context.ifNo", if_no),
            ("whyNotAgent", "work:requests.context.whyNotAgent", context.why_not_agent),
            ("links", "work:requests.context.links", context.links.join("\n")),
        ] {
            if text.is_empty() {
                continue;
            }
            let lines: Vec<AnyElement> = text.lines().enumerate().map(|(n, line)| self.rich(format!("request-context-{name}-{code}-line-{n}"), line, &org, cx)).collect();
            let block = div().id(SharedString::from(format!("request-context-{name}-{code}"))).flex().flex_col().children(lines).test_support();
            fields.push(Self::field(tr(cx, label), block, Vec::new(), cx).into_any_element());
        }
        let because = because.map(|line| {
            let text = format!("{} {line}", tr(cx, "work:requests.because.title"));
            div()
                .id(SharedString::from(format!("request-because-{code}")))
                .leading_xs()
                .text_color(muted)
                .aria_label(text.clone())
                .child(Self::selectable(format!("request-because-text-{code}"), text))
                .test_support()
        });
        column
            .child(div().id(SharedString::from(format!("request-context-{code}"))).flex().flex_col().gap_2().children(fields).child(div().leading_xs().text_color(muted).child(asked)).children(because).test_support())
            .into_any_element()
    }

    /// A moment as the card says it: the hour, with the day when it is not today.
    fn clock(iso: &str, cx: &App) -> String {
        let Ok(at) = chrono::DateTime::parse_from_rfc3339(iso) else { return String::new() };
        let at = at.with_timezone(&chrono::Local);
        let time = at.format("%H:%M").to_string();
        match at.date_naive() == chrono::Local::now().date_naive() {
            true => time,
            false => format!("{} {time}", cac_core::short_date(locale(cx), at.date_naive())),
        }
    }

    /// Where the agent looked, and what became of the check: a stale seal says
    /// what arrived, a checked one shows its sources when its chip is pressed,
    /// and without a seal they are in view.
    fn render_seal(&mut self, request: &AgentRequest, seal: &cac_core::RequestSeal, cx: &mut Context<Self>) -> Option<AnyElement> {
        let code = request.code.clone();
        let language = locale(cx);
        let theme = cx.theme().clone();
        let org = request.org_id.clone();
        if seal.state == SEAL_STALE {
            let change = seal.change.clone().unwrap_or_default();
            let title = tr(cx, if change.kind == "page" { "work:requests.seal.stalePage" } else { "work:requests.seal.staleComment" });
            let when = Self::clock(&change.at, cx);
            let who = match change.who.is_empty() {
                true => cac_core::text_with(language, "work:requests.seal.staleWhen", &[("when", &when)]),
                false => cac_core::text_with(language, "work:requests.seal.staleWho", &[("who", &change.who), ("when", &when)]),
            };
            let link = RequestContextLink { title: change.title.clone(), url: change.url.clone() };
            let place = self.link_line(format!("request-stale-link-{code}"), &link, &org, cx);
            let checked = seal.check.as_ref().map(|check| cac_core::text_with(language, "work:requests.seal.staleBefore", &[("when", &Self::clock(&check.at, cx))]));
            return Some(
                div()
                    .id(SharedString::from(format!("request-stale-{code}")))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_3()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(theme.warning)
                    .aria_label(title.clone())
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(theme.warning).child(title))
                    .child(div().flex().flex_wrap().gap_1().leading_xs().child(who).child(place))
                    .when(!change.excerpt.is_empty(), |this| this.child(div().leading_xs().child(Self::selectable(format!("request-stale-excerpt-{code}"), format!("«{}»", change.excerpt)))))
                    .children(checked.map(|line| div().leading_xs().text_color(theme.muted_foreground).child(line)))
                    .test_support()
                    .into_any_element(),
            );
        }
        let checked = seal.state == SEAL_CHECKED;
        if checked && !self.unfolded.contains(&format!("request-sources-{code}")) {
            return None;
        }
        let title = tr(cx, match seal.state.as_str() {
            SEAL_CHECKED => "work:requests.seal.checked",
            SEAL_FAILED => "work:requests.seal.failed",
            _ => "work:requests.seal.pending",
        });
        let row = |label: String| div().flex().items_start().gap_3().child(div().flex_none().w(px(112.)).leading_xs().text_color(theme.muted_foreground).child(label));
        let mut rows: Vec<AnyElement> = Vec::new();
        for (n, source) in seal.sources.iter().enumerate() {
            let link = RequestContextLink { title: source.name.clone(), url: source.url.clone() };
            let name = self.link_line(format!("request-source-{code}-{n}"), &link, &org, cx);
            let day = chrono::NaiveDate::parse_from_str(&source.date, "%Y-%m-%d").map(|day| cac_core::short_date(language, day)).unwrap_or_else(|_| source.date.clone());
            let value = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().flex().flex_wrap().items_center().gap_1().child(name).when(!day.is_empty(), |this| this.child(div().leading_xs().text_color(theme.muted_foreground).child(format!("· {day}")))))
                .when(!source.found.is_empty(), |this| this.child(Self::selectable(format!("request-source-found-{code}-{n}"), source.found.clone())));
            rows.push(row(tr(cx, &format!("work:requests.seal.kind.{}", source.kind))).child(value).into_any_element());
        }
        if let Some(check) = &seal.check {
            let key = if checked { "work:requests.seal.checkLine" } else { "work:requests.seal.failLine" };
            let mut line = cac_core::text_with(language, key, &[("when", &Self::clock(&check.at, cx))]);
            if !check.what.is_empty() {
                line = format!("{line} · {}", check.what);
            }
            rows.push(row(tr(cx, "work:requests.seal.checkedBy")).child(div().flex_1().min_w_0().child(Self::selectable(format!("request-source-check-{code}"), line))).into_any_element());
        }
        Some(
            div()
                .id(SharedString::from(format!("request-sources-{code}")))
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .rounded(px(8.))
                .border_1()
                .border_color(if checked { theme.info } else { theme.border })
                .aria_label(title.clone())
                .child(Self::field_label(title, cx))
                .children(rows)
                .test_support()
                .into_any_element(),
        )
    }

    /// A title that opens what it names, when it has somewhere to.
    fn link_line(&mut self, id: String, link: &RequestContextLink, org_id: &str, cx: &mut Context<Self>) -> AnyElement {
        let value = div().id(SharedString::from(id.clone())).min_w_0().whitespace_normal().aria_label(link.title.clone());
        if link.url.is_empty() {
            return value.child(Self::selectable(format!("{id}-text"), link.title.clone())).test_support().into_any_element();
        }
        let (url, org, hint) = (link.url.clone(), org_id.to_string(), link.url.clone());
        value
            .cursor_pointer()
            .text_color(cx.theme().link)
            .hover(|style| style.underline())
            .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(window, cx))
            .on_click(cx.listener(move |this, _, _, cx| this.open_link(url.clone(), org.clone(), cx)))
            .child(link.title.clone())
            .test_support()
            .into_any_element()
    }

    /// «Preguntar», while there is no thread yet: it opens the box.
    fn ask_button(&mut self, request: &AgentRequest, cx: &mut Context<Self>) -> Option<AnyElement> {
        let key = format!("request-ask-box-{}", request.code);
        if !request.questions.is_empty() || self.unfolded.contains(&key) {
            return None;
        }
        let info = cx.theme().info;
        let label = tr(cx, "work:requests.ask.button");
        Some(
            div()
                .id(SharedString::from(format!("request-ask-{}", request.code)))
                .px_3()
                .py_1()
                .rounded(px(8.))
                .border_1()
                .border_dashed()
                .border_color(info)
                .text_color(info)
                .leading_sm()
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.toggle(&key, cx)))
                .aria_label(label.clone())
                .child(label)
                .test_support()
                .into_any_element(),
        )
    }

    /// «Tu pregunta · no cuenta como respuesta»: what was asked, where it got,
    /// what came back, and the box for the next one.
    fn render_thread(&mut self, request: &AgentRequest, cx: &mut Context<Self>) -> Option<AnyElement> {
        let code = request.code.clone();
        if request.questions.is_empty() && !self.unfolded.contains(&format!("request-ask-box-{code}")) {
            return None;
        }
        let card = self.cards.get(&code)?;
        let field = card.question.clone();
        let empty = Self::value(&field, cx).trim().is_empty();
        let busy = self.busy.contains(&code);
        let language = locale(cx);
        let theme = cx.theme().clone();
        let org = request.org_id.clone();
        let mut messages: Vec<AnyElement> = Vec::new();
        for question in &request.questions {
            let id = &question.id;
            let name = match question.session_name.is_empty() {
                true => tr(cx, "work:requests.ask.someSession"),
                false => question.session_name.clone(),
            };
            let mut meta = vec![tr(cx, "work:requests.ask.you"), Self::clock(&question.asked_at, cx)];
            if matches!(question.state.as_str(), "pending" | "choose" | "offered" | "taken" | "orphaned") {
                meta.push(cac_core::text_with(language, &format!("work:requests.ask.state.{}", question.state), &[("name", &name)]));
            }
            if !question.by_creator && !question.session_name.is_empty() {
                meta.push(tr(cx, "work:requests.ask.otherSession"));
            }
            let meta = meta.join(" · ");
            let text = self.rich(format!("request-asked-{code}-{id}"), &question.text, &org, cx);
            messages.push(
                div()
                    .flex()
                    .justify_end()
                    .child(
                        div()
                            .id(SharedString::from(format!("request-question-meta-{code}-{id}")))
                            .max_w(relative(0.8))
                            .px_3()
                            .py_2()
                            .rounded(px(8.))
                            .bg(theme.secondary)
                            .aria_label(meta.clone())
                            .child(text)
                            .child(div().leading_xs().text_color(theme.muted_foreground).child(meta))
                            .test_support(),
                    )
                    .into_any_element(),
            );
            if let Some(reply) = &question.reply {
                let who = match reply.session_name.is_empty() {
                    true => tr(cx, "work:requests.ask.someSession"),
                    false => cac_core::text_with(language, "work:requests.ask.session", &[("name", &reply.session_name)]),
                };
                let meta = format!("{who} · {}", Self::clock(&reply.at, cx));
                let text = self.rich(format!("request-reply-{code}-{id}"), &reply.text, &org, cx);
                messages.push(
                    div()
                        .flex()
                        .child(div().max_w(relative(0.9)).px_3().py_2().rounded(px(8.)).border_1().border_color(theme.border).bg(theme.muted).child(text).child(div().leading_xs().text_color(theme.muted_foreground).child(meta)))
                        .into_any_element(),
                );
            }
        }
        let send_code = code.clone();
        Some(
            div()
                .id(SharedString::from(format!("request-thread-{code}")))
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded(px(8.))
                .border_1()
                .border_dashed()
                .border_color(theme.info)
                .child(Self::field_label(tr(cx, "work:requests.ask.title"), cx))
                .children(messages)
                .child(
                    div()
                        .flex()
                        .items_end()
                        .gap_2()
                        .child(div().flex_1().min_w_0().child(Self::textarea(format!("request-ask-text-{code}"), &field, false, cx).test_support()))
                        .child(Button::new(SharedString::from(format!("request-ask-send-{code}"))).outline().small().label(tr(cx, "work:requests.ask.send")).disabled(busy || empty).on_click(cx.listener(move |this, _, window, cx| this.ask(send_code.clone(), window, cx)))),
                )
                .test_support()
                .into_any_element(),
        )
    }

    /// «No debió llegarme»: la marca, o el botón que la pide con sus cinco
    /// razones. Un pedido ya marcado dice por qué, y no se marca dos veces.
    fn render_misrouted(&mut self, request: &AgentRequest, cx: &mut Context<Self>) -> AnyElement {
        let language = locale(cx);
        let code = request.code.clone();
        let muted = cx.theme().muted_foreground;
        if let Some(marked) = &request.misrouted {
            let reason = MisroutedReason::from_wire(&marked.reason).map(|reason| reason.label(language)).unwrap_or_else(|| marked.reason.clone());
            let line = cac_core::text_with(language, "work:requests.misrouted.marked", &[("reason", &reason)]);
            return div().id(SharedString::from(format!("request-misrouted-{code}"))).leading_xs().text_color(muted).aria_label(line.clone()).child(line).test_support().into_any_element();
        }
        let Some(card) = self.cards.get(&code) else { return div().into_any_element() };
        let (mode, chosen, note, busy) = (card.mode, card.misroute, card.misroute_note.clone(), self.busy.contains(&code));
        if mode != Mode::Misrouted {
            let open_code = code.clone();
            return div()
                .flex()
                .child(
                    Button::new(SharedString::from(format!("request-misroute-{code}")))
                        .ghost()
                        .small()
                        .label(tr(cx, "work:requests.misrouted.button"))
                        .on_click(cx.listener(move |this, _, _, cx| this.set_mode(&open_code, Mode::Misrouted, cx))),
                )
                .into_any_element();
        }
        let reasons = MisroutedReason::ALL.into_iter().map(|reason| {
            let pick_code = code.clone();
            Button::new(SharedString::from(format!("request-misroute-{}-{code}", reason.wire())))
                .outline()
                .small()
                .selected(chosen == Some(reason))
                .label(reason.label(language))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(card) = this.cards.get_mut(&pick_code) {
                        card.misroute = Some(reason);
                    }
                    cx.notify();
                }))
        });
        let (send_code, cancel_code) = (code.clone(), code.clone());
        div()
            .id(SharedString::from(format!("request-misroute-box-{code}")))
            .flex()
            .flex_col()
            .gap_2()
            .child(Self::field_label(tr(cx, "work:requests.misrouted.title"), cx))
            .child(div().flex().flex_wrap().gap_1p5().children(reasons))
            .child(Self::textarea(format!("request-misroute-note-{code}"), &note, false, cx).test_support())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        Button::new(SharedString::from(format!("request-misroute-send-{code}")))
                            .primary()
                            .small()
                            .label(tr(cx, "work:requests.misrouted.send"))
                            .disabled(busy || chosen.is_none())
                            .on_click(cx.listener(move |this, _, _, cx| this.mark_misrouted(send_code.clone(), cx))),
                    )
                    .child(Button::new(SharedString::from(format!("request-misroute-cancel-{code}"))).ghost().small().label(tr(cx, "work:requests.cancel")).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(card) = this.cards.get_mut(&cancel_code) {
                            card.misroute = None;
                        }
                        this.set_mode(&cancel_code, Mode::Idle, cx)
                    }))),
            )
            .test_support()
            .into_any_element()
    }

    /// «Lo que hicieron solos»: lo que los agentes hicieron sin preguntar (clase
    /// 2) estos días, con su respaldo y cómo deshacerlo a la vista y el mismo
    /// botón de copiar que tienen los ficheros de un pedido. Plegado.
    fn render_solos(&mut self, state: &cac_core::RequestsState, cx: &mut Context<Self>) -> Option<AnyElement> {
        if state.policy_mode == cac_core::PolicyMode::Off {
            return None;
        }
        let language = locale(cx);
        let theme = cx.theme().clone();
        let (muted, border, foreground, open) = (theme.muted_foreground, theme.border, theme.foreground, self.solos_open);
        let count = cac_core::text_count(language, "work:requests.autoActions.count", state.actions.len() as i64);
        let toggle = div()
            .id("requests-solos-toggle")
            .flex()
            .items_center()
            .gap_2()
            .leading_sm()
            .font_weight(FontWeight::MEDIUM)
            .text_color(muted)
            .cursor_pointer()
            .hover(move |style| style.text_color(foreground))
            .on_click(cx.listener(|this, _, _, cx| {
                this.solos_open = !this.solos_open;
                cx.notify();
            }))
            .child(Icon::new(if open { Lucide::ChevronDown } else { Lucide::ChevronRight }).size_4())
            .aria_label(format!("{} · {count}", tr(cx, "work:requests.autoActions.title")))
            .child(format!("{} · {count}", tr(cx, "work:requests.autoActions.title")))
            .test_support();
        let items: Vec<AnyElement> = if !open {
            Vec::new()
        } else if state.actions.is_empty() {
            vec![div().id("requests-solos-empty").leading_xs().text_color(muted).child(tr(cx, "work:requests.autoActions.empty")).test_support().into_any_element()]
        } else {
            state
                .actions
                .iter()
                .map(|action| {
                    let id = &action.id;
                    let when = cac_core::time_ago(&action.created_at, &chrono::Utc::now(), language);
                    let by = cac_core::text_with(language, "work:requests.autoActions.by", &[("name", &action.by.name), ("when", &when)]);
                    let mut proofs = Vec::new();
                    for (key, label, text) in [("backup", "work:requests.autoActions.backup", &action.backup), ("revert", "work:requests.autoActions.revert", &action.revert), ("verified", "work:requests.autoActions.verified", &action.verified)] {
                        if text.is_empty() {
                            continue;
                        }
                        let copy = text.clone();
                        proofs.push(
                            div()
                                .flex()
                                .items_start()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(Self::field(tr(cx, label), Self::selectable(format!("request-solo-{key}-{id}"), text.clone()), Vec::new(), cx)),
                                )
                                .child(
                                    Button::new(SharedString::from(format!("request-solo-copy-{key}-{id}")))
                                        .outline()
                                        .xsmall()
                                        .icon(Icon::new(Lucide::Copy))
                                        .tooltip(tr(cx, "work:requests.autoActions.copy"))
                                        .on_click(cx.listener(move |this, _, _, cx| this.copy(copy.clone(), None, cx))),
                                )
                                .into_any_element(),
                        );
                    }
                    div()
                        .id(SharedString::from(format!("request-solo-{id}")))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .p_3()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(border)
                        .leading_sm()
                        .child(Self::selectable(format!("request-solo-summary-{id}"), action.summary.clone()))
                        .child(div().leading_xs().text_color(muted).child(format!("{} · {}", action.action, action.surface)))
                        .child(div().leading_xs().text_color(muted).child(by))
                        .children(proofs)
                        .test_support()
                        .into_any_element()
                })
                .collect()
        };
        Some(div().id("requests-solos").flex().flex_col().gap_2().child(toggle).children(items).test_support().into_any_element())
    }

    fn field_label(label: String, cx: &App) -> Div {
        div().leading_xs().font_weight(FontWeight::MEDIUM).text_color(cx.theme().muted_foreground).child(label)
    }

    /// Un bloque de texto en caja (el borrador, el comando, lo que salió). Con
    /// enlaces pintados si `org_id` viene: copiar sigue copiando el texto crudo,
    /// que no pasa por aquí.
    fn block(&self, id: String, text: String, mono: bool, org_id: Option<&str>, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = cx.theme().clone();
        let lines: Vec<AnyElement> = text
            .lines()
            .enumerate()
            .map(|(n, line)| {
                let content = match org_id {
                    Some(org) => self.rich(format!("{id}-line-{n}"), line, org, cx),
                    None => Self::selectable(format!("{id}-line-{n}"), line.to_string()).into_any_element(),
                };
                div().min_w_0().child(content).into_any_element()
            })
            .collect();
        div()
            .id(SharedString::from(id))
            .w_full()
            .min_w_0()
            .p_3()
            .rounded(px(6.))
            .bg(theme.muted)
            .when(mono, |this| this.font_family(theme.mono_font_family.clone()))
            .children(lines)
    }

    /// Un campo con su etiqueta, lo que lleva, y debajo los botones de sus
    /// ficheros (los que nombra por su ruta y los adjuntos de su sitio).
    fn field(label: String, content: impl IntoElement, below: Vec<AnyElement>, cx: &App) -> Div {
        div().flex().flex_col().gap_1().child(Self::field_label(label, cx)).child(content).children(below)
    }

    /// Lo que el agente dejó, según el tipo. Los ficheros adjuntos van junto a
    /// lo que se corre («apply») y bajo «Para deshacerlo» («undo»); en un tipo
    /// sin comando, al final.
    fn render_body(&mut self, request: &AgentRequest, cx: &mut Context<Self>) -> AnyElement {
        let code = request.code.clone();
        let body = request.body.clone();
        let primary = cx.theme().primary;
        let org = request.org_id.clone();
        let column = div().flex().flex_col().gap_2();
        let paths = |this: &mut Self, name: &str, texts: &[&str], cx: &mut Context<Self>| this.path_actions(&format!("request-{name}-{code}"), texts, cx).into_iter().collect::<Vec<_>>();
        let column = match request.kind {
            RequestKind::ApproveMessage => {
                let draft_block = self.block(format!("request-draft-{code}"), body.draft.clone(), false, Some(&org), cx);
                let destination: AnyElement = if body.destination_url.is_empty() {
                    Self::selectable(format!("request-destination-{code}"), body.destination.clone()).into_any_element()
                } else {
                    let (url, org) = (body.destination_url.clone(), request.org_id.clone());
                    div()
                        .id(SharedString::from(format!("request-destination-{code}")))
                        .text_color(primary)
                        .cursor_pointer()
                        .hover(|style| style.underline())
                        .on_click(cx.listener(move |this, _, _, cx| this.open_link(url.clone(), org.clone(), cx)))
                        .child(body.destination.clone())
                        .into_any_element()
                };
                let draft = body.draft.clone();
                let copy_draft = Button::new(SharedString::from(format!("request-copy-draft-{code}")))
                    .outline()
                    .small()
                    .icon(Icon::new(Lucide::Copy))
                    .tooltip(tr(cx, "work:requests.copyDraft"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.copy(draft.clone(), None, cx);
                        this.said = Some(tr(cx, "work:requests.draftCopied"));
                    }));
                let draft_paths = paths(self, "draft", &[&body.draft], cx);
                let label = div().flex().flex_wrap().items_center().gap_1().leading_xs().child(Self::field_label(tr(cx, "work:requests.draftTo"), cx)).child(destination);
                column.child(div().flex().flex_col().gap_1().child(label).child(div().flex().items_start().gap_2().child(draft_block.flex_1().test_support()).child(copy_draft)).children(draft_paths))
            }
            RequestKind::Test => {
                let steps: Vec<AnyElement> = body
                    .steps
                    .iter()
                    .enumerate()
                    .map(|(n, step)| div().flex().gap_1p5().child(div().flex_none().child(format!("{}.", n + 1))).child(div().min_w_0().child(self.rich(format!("request-step-{code}-{n}"), step, &org, cx))).into_any_element())
                    .collect();
                let steps_text: Vec<&str> = body.steps.iter().map(String::as_str).collect();
                let step_paths = paths(self, "steps", &steps_text, cx);
                let expected = self.rich(format!("request-expected-{code}"), &body.expected, &org, cx);
                let expected_paths = paths(self, "expected", &[&body.expected], cx);
                let (url, org) = (body.url.clone(), request.org_id.clone());
                column
                    .when(!body.url.is_empty(), |this| {
                        this.child(
                            div().child(
                                Button::new(SharedString::from(format!("request-open-screen-{code}")))
                                    .outline()
                                    .small()
                                    .icon(Icon::new(Lucide::ExternalLink))
                                    .label(tr(cx, "work:requests.openScreen"))
                                    .on_click(cx.listener(move |this, _, _, cx| this.open_link(url.clone(), org.clone(), cx))),
                            ),
                        )
                    })
                    .child(Self::field(tr(cx, "work:requests.steps"), div().flex().flex_col().gap_1().children(steps), step_paths, cx))
                    .child(Self::field(tr(cx, "work:requests.expected"), expected, expected_paths, cx))
            }
            // The question is the card's headline, and the options are the buttons.
            RequestKind::Decide => column,
            RequestKind::Run => {
                let command = body.command.clone();
                let (where_, expected, undo) = (
                    self.rich(format!("request-where-{code}"), &body.where_, &org, cx),
                    self.rich(format!("request-expected-{code}"), &body.expected, &org, cx),
                    self.rich(format!("request-undo-{code}"), &body.undo, &org, cx),
                );
                let where_paths = paths(self, "where", &[&body.where_], cx);
                let expected_paths = paths(self, "expected", &[&body.expected], cx);
                let mut command_below = paths(self, "command", &[&body.command], cx);
                command_below.extend(self.files_in(request, RequestFileSlot::Apply, cx));
                let mut undo_below = paths(self, "undo", &[&body.undo], cx);
                undo_below.extend(self.files_in(request, RequestFileSlot::Undo, cx));
                let has_undo = !body.undo.is_empty() || !undo_below.is_empty();
                let steps: Vec<AnyElement> = body
                    .steps
                    .iter()
                    .enumerate()
                    .map(|(n, step)| div().flex().gap_1p5().child(div().flex_none().child(format!("{}.", n + 1))).child(div().min_w_0().child(self.rich(format!("request-step-{code}-{n}"), step, &org, cx))).into_any_element())
                    .collect();
                let command_block = self.block(format!("request-command-{code}"), body.command.clone(), true, Some(&org), cx);
                let command_row = div().flex().items_start().gap_2().child(command_block.flex_1().test_support()).child(
                    Button::new(SharedString::from(format!("request-copy-command-{code}")))
                        .outline()
                        .small()
                        .icon(Icon::new(Lucide::Copy))
                        .tooltip(tr(cx, "work:requests.copyCommand"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.copy(command.clone(), None, cx);
                            this.said = Some(tr(cx, "work:requests.commandCopied"));
                        })),
                );
                column
                    .child(Self::field(tr(cx, "work:requests.where"), where_, where_paths, cx))
                    .map(|this| match steps.is_empty() {
                        true => this.child(Self::field(tr(cx, "work:requests.command"), command_row, command_below, cx)),
                        false => this.child(Self::field(tr(cx, "work:requests.steps"), div().flex().flex_col().gap_1().children(steps), command_below, cx)),
                    })
                    .child(Self::field(tr(cx, "work:requests.expected"), expected, expected_paths, cx))
                    .when(has_undo, |this| this.child(Self::field(tr(cx, "work:requests.undo"), div().when(!body.undo.is_empty(), |this| this.child(undo)), undo_below, cx)))
            }
            RequestKind::Obtain => {
                let (what, from) = (self.rich(format!("request-what-{code}"), &body.what, &org, cx), self.rich(format!("request-from-{code}"), &body.from, &org, cx));
                let what_paths = paths(self, "what", &[&body.what], cx);
                column.child(Self::field(tr(cx, "work:requests.what"), what, what_paths, cx)).child(Self::field(tr(cx, "work:requests.from"), from, Vec::new(), cx))
            }
            RequestKind::Unknown => column,
        };
        // Lo que el tipo no colocó: sin comando, lo de aplicar va con el resto.
        let mut rest = Vec::new();
        if request.kind != RequestKind::Run {
            rest.extend(self.files_in(request, RequestFileSlot::Apply, cx));
        }
        rest.extend(self.files_in(request, RequestFileSlot::Other, cx));
        let undo = if request.kind != RequestKind::Run { self.files_in(request, RequestFileSlot::Undo, cx) } else { Vec::new() };
        column
            .when(!rest.is_empty(), |this| this.child(Self::field(tr(cx, "work:requests.files"), div().flex().flex_col().gap_2().children(rest), Vec::new(), cx)))
            .when(!undo.is_empty(), |this| this.child(Self::field(tr(cx, "work:requests.undo"), div().flex().flex_col().gap_2().children(undo), Vec::new(), cx)))
            .into_any_element()
    }

    fn textarea(id: String, field: &Entity<TextareaState>, mono: bool, cx: &App) -> Stateful<Div> {
        div()
            .id(SharedString::from(id))
            .when(mono, |this| this.font_family(cx.theme().mono_font_family.clone()))
            .child(Textarea::new(field))
    }

    /// Los botones del tipo.
    fn render_controls(&mut self, request: &AgentRequest, ask: Option<AnyElement>, cx: &mut Context<Self>) -> AnyElement {
        let code = request.code.clone();
        let Some(card) = self.cards.get(&code) else { return div().into_any_element() };
        let (mode, text, note, reason, output, decline) = (card.mode, card.text.clone(), card.note.clone(), card.reason.clone(), card.output.clone(), card.decline.clone());
        let busy = self.busy.contains(&code);
        let note_typed = !Self::value(&note, cx).trim().is_empty();
        let row = || div().flex().flex_wrap().gap_2();
        let id = |name: &str| SharedString::from(format!("request-{name}-{code}"));
        let beside = |ask: Option<AnyElement>| ask.map(|ask| div().ml_auto().child(ask));
        let stale = request.seal_stale();
        // Cuando la nota es obligatoria se dice encima: el campo es el mismo,
        // y lo escrito antes de saberlo no se pierde.
        let note_box = |required: bool, cx: &mut Context<Self>| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .when(required, |this| this.child(div().id(SharedString::from(format!("request-note-required-{code}"))).child(Self::field_label(tr(cx, "work:requests.noteRequired"), cx)).test_support()))
                .child(Self::textarea(format!("request-note-{code}"), &note, false, cx).test_support())
        };
        match request.kind {
            RequestKind::ApproveMessage if mode == Mode::Edit => {
                let typed = Self::value(&text, cx);
                let original = request.body.draft.clone();
                let send_code = code.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(Self::textarea(format!("request-text-{code}"), &text, false, cx).test_support())
                    .child(
                        row()
                            .child(Button::new(id("approve-text")).primary().small().label(tr(cx, "work:requests.approveThis")).disabled(busy || typed.trim().is_empty() || (stale && typed.trim() == original.trim())).on_click(cx.listener(move |this, _, _, cx| {
                                let edited = Self::value(&text, cx);
                                this.send(send_code.clone(), AnswerDraft::Approve { edited: Some(edited), original: original.clone() }, cx)
                            })))
                            .child(Button::new(id("cancel")).ghost().small().label(tr(cx, "work:requests.cancel")).on_click(cx.listener({
                                let code = code.clone();
                                move |this, _, _, cx| this.set_mode(&code, Mode::Idle, cx)
                            }))),
                    )
                    .into_any_element()
            }
            RequestKind::ApproveMessage if mode == Mode::Reject => {
                let send_code = code.clone();
                let reason_typed = !Self::value(&reason, cx).trim().is_empty();
                let typed_reason = reason.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(Self::textarea(format!("request-reason-{code}"), &reason, false, cx).test_support())
                    .child(
                        row()
                            .child(Button::new(id("send-reject")).danger().small().label(tr(cx, "work:requests.sendReject")).disabled(busy || !reason_typed).on_click(cx.listener(move |this, _, _, cx| {
                                let reason = Self::value(&typed_reason, cx);
                                this.send(send_code.clone(), AnswerDraft::Reject { reason }, cx)
                            })))
                            .child(Button::new(id("cancel")).ghost().small().label(tr(cx, "work:requests.cancel")).on_click(cx.listener({
                                let code = code.clone();
                                move |this, _, _, cx| this.set_mode(&code, Mode::Idle, cx)
                            }))),
                    )
                    .into_any_element()
            }
            RequestKind::ApproveMessage => {
                let (approve_code, original, reject_code, edit_request) = (code.clone(), request.body.draft.clone(), code.clone(), request.clone());
                let buttons = row()
                    .child(Button::new(id("approve")).primary().small().label(tr(cx, "work:requests.approvePublish")).disabled(busy || stale).on_click(cx.listener(move |this, _, _, cx| {
                        this.send(approve_code.clone(), AnswerDraft::Approve { edited: None, original: original.clone() }, cx)
                    })))
                    .child(Button::new(id("edit")).outline().small().label(tr(cx, "work:requests.editApprove")).disabled(busy).on_click(cx.listener(move |this, _, window, cx| this.start_edit(&edit_request, window, cx))))
                    .child(Button::new(id("reject")).danger().small().label(tr(cx, "work:requests.reject")).disabled(busy).on_click(cx.listener(move |this, _, _, cx| this.set_mode(&reject_code, Mode::Reject, cx))))
                    .children(beside(ask));
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(buttons)
                    .when(stale, |this| this.child(div().leading_xs().text_color(cx.theme().muted_foreground).child(tr(cx, "work:requests.seal.staleHint"))))
                    .into_any_element()
            }
            RequestKind::Test => {
                let failing = mode == Mode::Fails;
                let (works_code, fails_code, works_note, fails_note) = (code.clone(), code.clone(), note.clone(), note.clone());
                let shot = self.cards.get(&code).and_then(|card| card.shot.clone());
                let (works_shot, fails_shot) = (shot.clone().map(|shot| shot.0).unwrap_or_default(), shot.clone().map(|shot| shot.0).unwrap_or_default());
                let shooting = self.cards.get(&code).is_some_and(|card| card.shooting);
                let shot_label = match &shot {
                    Some((_, name)) => cac_core::text_with(locale(cx), "work:requests.screenshotAttached", &[("name", name)]),
                    None => tr(cx, "work:requests.screenshot"),
                };
                let shot_request = request.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(note_box(failing, cx))
                    .child(row().child(Button::new(id("screenshot")).ghost().small().label(shot_label).disabled(shooting).on_click(cx.listener(move |this, _, window, cx| this.pick_screenshot(&shot_request, window, cx)))))
                    .child(
                        row()
                            .child(Button::new(id("works")).primary().small().label(tr(cx, "work:requests.works")).disabled(busy).on_click(cx.listener(move |this, _, _, cx| {
                                let note = Self::value(&works_note, cx);
                                this.send(works_code.clone(), AnswerDraft::Works { note, screenshot_url: works_shot.clone() }, cx)
                            })))
                            .child(Button::new(id("fails")).danger().small().label(tr(cx, "work:requests.fails")).disabled(busy || (failing && !note_typed)).on_click(cx.listener(move |this, _, _, cx| {
                                // «No funciona» pide decir qué se vio: el
                                // primer clic sin nota la pide; con ella, manda.
                                let note = Self::value(&fails_note, cx);
                                if note.trim().is_empty() {
                                    this.set_mode(&fails_code, Mode::Fails, cx);
                                    return;
                                }
                                this.send(fails_code.clone(), AnswerDraft::Fails { note, screenshot_url: fails_shot.clone() }, cx)
                            }))),
                    )
                    .children(beside(ask).map(|ask| div().flex().child(ask)))
                    .into_any_element()
            }
            RequestKind::Decide => {
                let options = request.body.options.iter().enumerate().map(|(n, option)| {
                    let (choose_code, label, chosen_note) = (code.clone(), option.label.clone(), note.clone());
                    let consequence = self.rich(format!("request-option-consequence-{code}-{n}"), &option.consequence, &request.org_id, cx);
                    // El texto va fuera del botón: arrastrar para seleccionarlo
                    // terminaría con un mouse-up sobre «Elegir» y elegiría sin querer.
                    let text = div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .items_start()
                        .py_1()
                        .child(
                            div().flex().items_center().gap_2().child(Self::selectable(format!("request-option-label-{code}-{n}"), option.label.clone())).when(option.recommended, |this| {
                                this.child(div().px_1p5().rounded(px(4.)).border_1().leading_xs().child(tr(cx, "work:requests.recommended")))
                            }),
                        )
                        .child(div().leading_xs().whitespace_normal().opacity(0.8).child(consequence));
                    let button = Button::new(SharedString::from(format!("request-option-{code}-{n}")))
                        .small()
                        .disabled(busy)
                        .label(tr(cx, "work:requests.choose"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let note = Self::value(&chosen_note, cx);
                            this.send(choose_code.clone(), AnswerDraft::Choose { option: label.clone(), note }, cx)
                        }));
                    let button = if option.recommended { button.primary() } else { button.outline() };
                    div().flex().items_center().gap_2().child(text).child(button)
                });
                div().flex().flex_col().gap_2().children(options.collect::<Vec<_>>()).children(beside(ask).map(|ask| div().flex().child(ask))).child(note_box(false, cx)).into_any_element()
            }
            // Kept open even if the server stops offering it: the reason is theirs.
            RequestKind::Run if mode == Mode::Decline => {
                let send_code = code.clone();
                let typed = !Self::value(&decline, cx).trim().is_empty();
                let why = decline.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(Self::textarea(format!("request-decline-reason-{code}"), &decline, false, cx).test_support())
                    .children((!request.can_decline).then(|| Self::decline_unsupported(&code, cx)))
                    .child(
                        row()
                            .child(Button::new(id("send-decline")).danger().small().label(tr(cx, "work:requests.sendDecline")).disabled(busy || !typed || !request.can_decline).on_click(cx.listener(move |this, _, _, cx| {
                                let reason = Self::value(&why, cx);
                                this.send(send_code.clone(), AnswerDraft::Decline { reason }, cx)
                            })))
                            .child(Button::new(id("cancel")).ghost().small().label(tr(cx, "work:requests.cancel")).on_click(cx.listener({
                                let code = code.clone();
                                move |this, _, _, cx| this.set_mode(&code, Mode::Idle, cx)
                            }))),
                    )
                    .into_any_element()
            }
            RequestKind::Run => {
                // Steps done by hand print nothing: what there is to say is a note.
                let by_hand = !request.body.steps.is_empty();
                let (done_code, decline_code, pasted, typed) = (code.clone(), code.clone(), output.clone(), note.clone());
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(if by_hand { note_box(false, cx).into_any_element() } else { Self::textarea(format!("request-output-{code}"), &output, true, cx).test_support().into_any_element() })
                    .child(
                        row()
                            .child(Button::new(id("done")).primary().small().label(tr(cx, "work:requests.done")).disabled(busy).on_click(cx.listener(move |this, _, _, cx| {
                                let (note, output) = if by_hand { (Self::value(&typed, cx), String::new()) } else { (String::new(), Self::value(&pasted, cx)) };
                                this.send(done_code.clone(), AnswerDraft::Done { note, output }, cx)
                            })))
                            .children(request.can_decline.then(|| Button::new(id("decline")).outline().small().label(tr(cx, "work:requests.decline")).disabled(busy).on_click(cx.listener(move |this, _, _, cx| this.set_mode(&decline_code, Mode::Decline, cx)))))
                            .children(beside(ask)),
                    )
                    .children((!request.can_decline).then(|| Self::decline_unsupported(&code, cx)))
                    .into_any_element()
            }
            RequestKind::Obtain => {
                let (done_code, typed) = (code.clone(), note.clone());
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(note_box(false, cx))
                    .child(row().child(Button::new(id("ready")).primary().small().label(tr(cx, "work:requests.ready")).disabled(busy).on_click(cx.listener(move |this, _, _, cx| {
                        let note = Self::value(&typed, cx);
                        this.send(done_code.clone(), AnswerDraft::Done { note, output: String::new() }, cx)
                    }))).children(beside(ask)))
                    .into_any_element()
            }
            RequestKind::Unknown => div().into_any_element(),
        }
    }

    /// Cómo quedó un pedido cerrado.
    fn render_outcome(&mut self, request: &AgentRequest, cx: &mut Context<Self>) -> AnyElement {
        let language = locale(cx);
        let theme = cx.theme().clone();
        let code = request.code.clone();
        let answer = request.answer.clone().unwrap_or_default();
        let by = request.answered_by.as_ref().map(|person| {
            let when = cac_core::time_ago(request.answered_at.as_deref().unwrap_or_default(), &chrono::Utc::now(), language);
            let mut line = cac_core::text_with(language, "work:requests.outcome.by", &[("name", &person.name), ("when", &when)]);
            if request.answered_via == "session" {
                let session: String = request.answered_session.chars().take(8).collect();
                let how = match session.is_empty() {
                    true => tr(cx, "work:requests.outcome.viaSession"),
                    false => cac_core::text_with(language, "work:requests.outcome.viaChat", &[("session", &session)]),
                };
                line = format!("{line} · {how}");
            }
            line
        });
        let (published, org) = (request.published_url.clone(), request.org_id.clone());
        let output_block = (!answer.output.is_empty()).then(|| self.block(format!("request-outcome-output-{code}"), answer.output.clone(), true, None, cx));
        div()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .rounded(px(6.))
            .bg(theme.muted)
            .child(div().font_weight(FontWeight::MEDIUM).child(Self::selectable(format!("request-outcome-{code}"), cac_core::request_outcome(request, language))))
            // A decline's note repeats its reason, for clients that do not know it.
            .when(!answer.note.is_empty() && !answer.declined && request.kind != RequestKind::Test, |this| this.child(Self::selectable(format!("request-outcome-note-{code}"), answer.note.clone())))
            .when(request.status == RequestStatus::Withdrawn && !request.withdraw_note.is_empty(), |this| this.child(Self::selectable(format!("request-outcome-withdraw-note-{code}"), request.withdraw_note.clone())))
            .children(output_block)
            .when(answer.edited && !answer.final_text.is_empty(), |this| this.child(div().leading_xs().child(Self::selectable(format!("request-outcome-final-{code}"), answer.final_text.clone()))))
            .children(by.map(|line| div().leading_xs().text_color(theme.muted_foreground).child(Self::selectable(format!("request-outcome-by-{code}"), line))))
            .when(!published.is_empty(), |this| {
                this.child(
                    div()
                        .id(SharedString::from(format!("request-published-{code}")))
                        .leading_xs()
                        .text_color(theme.primary)
                        .cursor_pointer()
                        .hover(|style| style.underline())
                        .on_click(cx.listener(move |this, _, _, cx| this.open_link(published.clone(), org.clone(), cx)))
                        .child(tr(cx, "work:requests.outcome.published")),
                )
            })
            .into_any_element()
    }

    /// «Para arrancar · deliverable» over its requests, and «Lo demás» over
    /// the rest. The count is only said once no page is left to bring.
    fn group_header(first: &AgentRequest, state: &cac_core::RequestsState, cx: &mut Context<Self>) -> AnyElement {
        let language = locale(cx);
        let (id, title, note) = match first.starting() {
            Some(deliverable) => {
                let count = state.open.iter().filter(|request| request.starting().is_some_and(|other| other.id == deliverable.id)).count() as i64;
                let note = (!state.open_paging.more).then(|| cac_core::text_count(language, "work:requests.group.startNote", count)).unwrap_or_default();
                (format!("requests-group-start-{}", deliverable.id), cac_core::text_with(language, "work:requests.group.start", &[("title", &deliverable.title)]), note)
            }
            None => ("requests-group-rest".to_string(), tr(cx, "work:requests.group.rest"), tr(cx, "work:requests.group.restNote")),
        };
        div()
            .id(SharedString::from(id))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .pt_2()
            .aria_label(format!("{title} · {note}"))
            .child(div().min_w_0().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().leading_xs().text_color(cx.theme().muted_foreground).child(note))
            .test_support()
            .into_any_element()
    }

    fn render_scope(&self, scope: RequestScope, cx: &mut Context<Self>) -> impl IntoElement {
        let chip = |id: &'static str, this: RequestScope, key: &str, cx: &mut Context<Self>| {
            let button = Button::new(id).small().label(tr(cx, key)).on_click(cx.listener(move |view, _, _, cx| {
                view.cards.clear();
                view.problems.clear();
                cx.notify();
                Backend::run(cx, move |core| async move { core.requests().set_scope(this).await });
            }));
            if scope == this { button.secondary() } else { button.ghost() }
        };
        div()
            .flex()
            .gap_0p5()
            .p_0p5()
            .rounded(px(8.))
            .border_1()
            .border_color(cx.theme().border)
            .child(chip("requests-scope-mine", RequestScope::Mine, "work:requests.scope.mine", cx))
            .child(chip("requests-scope-team", RequestScope::Team, "work:requests.scope.team", cx))
    }
}

/// El nombre de un fichero por su ruta, para el botón.
fn file_name(path: &str) -> String {
    let path = path.trim_end_matches(['/', '\\']);
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}

/// «apply.sql: es un enlace que apunta fuera de su carpeta».
fn refusal_line(name: &str, why: &Refusal, cx: &App) -> String {
    let reason = tr(cx, &format!("work:requests.fileRefused.{}", why.code()));
    cac_core::text_with(locale(cx), "work:requests.cannotCopy", &[("name", name), ("why", &reason)])
}

/// Pulsar una ruta: un documento se abre con su programa, lo demás se
/// muestra en la carpeta (`cac_mcp::host::open_path_with`). En las pruebas se
/// decide igual, con la misma regla, y se anota en vez de lanzar.
fn open_path(path: &str) -> Result<Opened, cac_mcp::host::RevealError> {
    #[cfg(test)]
    {
        let Ok(real) = std::fs::canonicalize(cac_mcp::host::expand_home(path)) else {
            return Err(cac_mcp::host::RevealError::NotFound);
        };
        if !cac_mcp::host::opens_with_its_program(&real) {
            return reveal(path).map(|()| Opened::Revealed(None));
        }
        tests::OPENED_FILES.lock().unwrap().push(path.to_string());
        Ok(Opened::WithItsProgram)
    }
    #[cfg(not(test))]
    cac_mcp::host::open_path(path)
}

/// Mostrar una ruta en el gestor de ficheros, seleccionada: nunca se abre
/// (ver `cac_mcp::host::reveal_path`). En las pruebas sólo se anota.
fn reveal(path: &str) -> Result<(), cac_mcp::host::RevealError> {
    #[cfg(test)]
    {
        if !cac_mcp::host::expand_home(path).exists() {
            return Err(cac_mcp::host::RevealError::NotFound);
        }
        tests::OPENED.lock().unwrap().push(path.to_string());
        Ok(())
    }
    #[cfg(not(test))]
    cac_mcp::host::reveal(path)
}

impl Render for RequestsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = Backend::snapshot(cx).read(cx).requests.clone();
        let theme = cx.theme().clone();
        let (background, foreground, muted, border, danger) = (theme.background, theme.foreground, theme.muted_foreground, theme.border, theme.danger);
        // El enlace se atiende una vez, cuando su pedido aparece: se lleva la
        // vista a él, y «Resueltos» se abre sólo si ya estaba resuelto. Que
        // luego se conteste (y pase a resueltos) o lleguen otros no lo vuelve
        // a abrir ni a mover.
        if let Some(code) = state.highlight.as_ref().filter(|code| self.shown_highlight.as_ref() != Some(code)) {
            let closed = state.closed.iter().any(|request| &request.code == code);
            if closed || state.open.iter().any(|request| &request.code == code) {
                self.shown_highlight = Some(code.clone());
                self.scroll_to = Some(code.clone());
            }
        } else if state.highlight.is_none() {
            self.shown_highlight = None;
        }
        // Lo escrito en un pedido que ya no está en ninguna lista no tiene a dónde ir.
        self.cards.retain(|code, _| state.open.iter().chain(state.closed.iter()).any(|request| &request.code == code));

        let highlight = state.highlight.clone();
        // Con «Todos», los de abajo van plegados en «Resueltos»; filtrando por
        // uno de sus estados, se enseñan sin pliegue y no hay abiertos.
        let status = state.filter.status;
        let shows_open = matches!(status, RequestStatusFilter::All | RequestStatusFilter::Open);
        let has_toggle = status == RequestStatusFilter::All;
        let resolved_open = match status {
            RequestStatusFilter::All => state.resolved_open,
            RequestStatusFilter::Open => false,
            _ => true,
        };
        // The headers go among the cards, so where each card ends up is kept:
        // `scroll_to_item` counts them too.
        let mut open: Vec<AnyElement> = Vec::new();
        let mut open_at: Vec<usize> = Vec::new();
        let mut group: Option<Option<&str>> = None;
        let started = state.open.iter().any(|request| request.starting().is_some());
        for request in &state.open {
            let here = request.starting().map(|deliverable| deliverable.id.as_str());
            if started && group != Some(here) {
                open.push(Self::group_header(request, &state, cx));
                group = Some(here);
            }
            open_at.push(open.len());
            open.push(self.render_card(request, highlight.as_deref() == Some(request.code.as_str()), window, cx));
        }
        let closed: Vec<AnyElement> = if resolved_open {
            state.closed.iter().map(|request| self.render_card(request, highlight.as_deref() == Some(request.code.as_str()), window, cx)).collect()
        } else {
            Vec::new()
        };
        // `scroll_to_item` cuenta hijos directos de lo que se desliza: en qué
        // puesto va la resaltada, contando lo de encima (título, filtros,
        // error, estado), el final de los abiertos y el pliegue «Resueltos».
        let before_open = 3 + usize::from(state.failed) + state.elsewhere.len();
        let shown: Vec<&str> = state.open.iter().chain(state.closed.iter().filter(|_| resolved_open)).map(|request| request.code.as_str()).collect();
        let at = highlight.as_deref().and_then(|code| {
            let n = shown.iter().position(|shown| *shown == code)?;
            Some(before_open + match open_at.get(n) {
                Some(at) => *at,
                None => open.len() + 1 + usize::from(has_toggle) + (n - state.open.len()),
            })
        });
        self.keep_reading(shown.iter().map(|code| code.to_string()).collect());
        if let (Some(_), Some(at)) = (self.scroll_to.as_ref(), at) {
            // Un `ScrollHandle` que aún no se pintó no sabe su alto y tira la
            // petición sin moverse: se pide cuando la lista ya se pintó.
            if self.scroll.bounds().size.height > px(0.) {
                self.scroll.scroll_to_item(at);
                self.scroll_to = None;
            } else {
                window.refresh();
            }
        }

        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(div().id("requests-title").leading_lg().font_weight(FontWeight::SEMIBOLD).child(tr(cx, "work:requests.title")).test_support())
                    .child(div().leading_sm().text_color(muted).child(tr(cx, "work:requests.lead"))),
            )
            .child(self.render_scope(state.scope, cx));
        let filtered = !state.filter.text.trim().is_empty() || !state.filter.kinds.is_empty() || status != RequestStatusFilter::All;
        let empty_key = if filtered {
            "work:requests.noMatches"
        } else if state.scope == RequestScope::Mine {
            "work:requests.empty"
        } else {
            "work:requests.emptyTeam"
        };
        let nothing = if shows_open { state.open.is_empty() } else { state.closed_paging.loaded && state.closed.is_empty() };
        let status_line: AnyElement = if !state.loaded {
            div().id("requests-loading").leading_sm().text_color(muted).child(tr(cx, "work:requests.loading")).test_support().into_any_element()
        } else if nothing {
            div()
                .id("requests-empty")
                .aria_label(tr(cx, empty_key))
                .p_6()
                .rounded(px(10.))
                .border_1()
                .border_dashed()
                .border_color(border)
                .text_center()
                .leading_sm()
                .text_color(muted)
                .child(tr(cx, empty_key))
                .test_support()
                .into_any_element()
        } else {
            div().into_any_element()
        };
        // Sin número: lo cargado no es cuántos hay, y contarlos todos es
        // justo lo que la paginación evita.
        let toggle = (has_toggle && state.loaded).then(|| {
            div()
                .id("requests-resolved")
                .flex()
                .items_center()
                .gap_2()
                .leading_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(muted)
                .cursor_pointer()
                .hover(move |style| style.text_color(foreground))
                .on_click(cx.listener(move |_, _, _, cx| {
                    Backend::run(cx, move |core| async move { core.requests().set_resolved_open(!resolved_open).await });
                }))
                .child(Icon::new(if resolved_open { Lucide::ChevronDown } else { Lucide::ChevronRight }).size_4())
                .aria_label(tr(cx, "work:requests.resolvedTitle"))
                .child(tr(cx, "work:requests.resolvedTitle"))
                .test_support()
                .into_any_element()
        });
        let language = locale(cx);
        let elsewhere: Vec<AnyElement> = state
            .elsewhere
            .iter()
            .map(|other| {
                let org_id = other.org_id.clone();
                let text = cac_core::elsewhere_label(other, language);
                div()
                    .id(SharedString::from(format!("requests-elsewhere-{}", other.org_id)))
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(border)
                    .leading_sm()
                    .cursor_pointer()
                    .hover(move |style| style.bg(muted.opacity(0.1)))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        let org_id = org_id.clone();
                        Backend::run(cx, move |core| async move {
                            core.switch_org(&org_id).await;
                        });
                    }))
                    .aria_label(text.clone())
                    .child(text)
                    .test_support()
                    .into_any_element()
            })
            .collect();
        let said = self.said.clone();
        let solos = self.render_solos(&state, cx);
        let filters = self.render_filters(&state.filter, cx);
        let open_end = self.render_end("requests-open-end", state.open_paging, shows_open, cx);
        let closed_end = self.render_end("requests-closed-end", state.closed_paging, resolved_open, cx);

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(background)
            .text_color(foreground)
            .line_height(relative(1.5))
            .child(
                div()
                    .id("requests")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .test_support()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .w_full()
                    .max_w(rems(48.))
                    .mx_auto()
                    .p_6()
                    .child(header)
                    .child(filters)
                    .children(elsewhere)
                    .when(state.failed, |this| this.child(div().id("requests-error").leading_sm().text_color(danger).child(tr(cx, "work:requests.errLoad")).test_support()))
                    .child(status_line)
                    .children(open)
                    .child(open_end)
                    .children(toggle)
                    .children(closed)
                    .child(closed_end)
                    .children(solos)
                    .children(said.map(|said| {
                        div()
                            .id("requests-said")
                            .aria_label(said.clone())
                            .leading_xs()
                            .text_color(muted)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.said = None;
                                cx.notify();
                            }))
                            .child(said)
                            .test_support()
                    })),
            )
    }
}

/// «Espera a Ana»: la tarea tiene pedidos abiertos a una persona
/// (`WaitingOnChip` de `Tasks.tsx`). A quién, lo sabe el core.
pub(crate) fn waiting_chip(id: String, task_id: &str, cx: &App) -> Option<AnyElement> {
    let names = Backend::snapshot(cx).read(cx).requests.waiting_on.get(task_id).cloned()?;
    let text = cac_core::waiting_label(&names, locale(cx))?;
    let warning = cx.theme().warning;
    Some(
        div()
            .id(SharedString::from(id))
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_1p5()
            .py_0p5()
            .rounded(px(4.))
            .bg(warning.opacity(0.15))
            .text_color(warning)
            .leading_xs()
            .aria_label(text.clone())
            .child(Icon::new(Lucide::Hand).size_3())
            .child(text)
            .test_support()
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    // Sin `use super::*`: ver la nota en `shell.rs`.
    use crate::backend::Backend;
    use crate::testing::{contract_task, ok, server_with_tasks, sign_in, wait_until, FakeServer, Gate};
    use crate::workspace::Workspace;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{point, px, size, AnyWindowHandle, AppContext, Bounds, Pixels, Point, ScrollDelta, TestAppContext, WindowBounds, WindowOptions};
    use serde_json::{json, Value};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, ResponseTemplate};

    /// Las rutas que la pantalla habría mostrado en el gestor de ficheros.
    pub(super) static OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());
    /// Los ficheros que habría abierto con su programa.
    pub(super) static OPENED_FILES: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn request(code: &str, kind: &str, task: &str, of: (&str, &str), mine: bool, body: Value) -> Value {
        json!({
            "id": format!("id-{code}"), "code": code, "orgId": "o1", "kind": kind, "summary": format!("resumen {code}"), "body": body,
            "version": 1, "status": "open", "requestedOf": { "id": of.0, "name": of.1 }, "requestedBy": { "id": "bot", "name": "Agente" }, "via": "mcp",
            "task": { "id": task, "ref": "cac-1", "title": "Subir el backend", "priority": "high", "status": "in_progress", "link": format!("/tasks?task={task}") },
            "createdAt": "2026-11-24T10:00:00Z", "updatedAt": "2026-11-24T10:00:00Z", "canAnswer": mine, "link": format!("/requests?open={code}"),
        })
    }

    fn mine() -> Vec<Value> {
        let ana = ("u1", "Ana Ruiz");
        vec![
            request("req-a1", "approve_message", "t1", ana, true, json!({ "draft": "Hola equipo", "destination": "Basecamp" })),
            request("req-a2", "test", "t1", ana, true, json!({ "url": "https://staging.example.com", "steps": ["Entra"], "expected": "07:30" })),
        ]
    }

    /// Ana tiene dos pedidos en `t1`; Luis, uno en `t2`.
    fn server() -> FakeServer {
        server_listing(mine())
    }

    fn server_listing(mine_list: Vec<Value>) -> FakeServer {
        let server = server_with_tasks(vec![
            contract_task("t1", "a", |task| task["title"] = json!("Subir el backend")),
            contract_task("t2", "a", |task| task["title"] = json!("Revisar el diseño")),
        ]);
        let list = |scope: &str, status: &str| {
            Mock::given(method("GET")).and(path("/api/v1/requests")).and(query_param("scope", scope.to_string())).and(query_param("status", status.to_string()))
        };
        let mut team = mine_list.clone();
        team.push(request("req-l1", "decide", "t2", ("u2", "Luis"), false, json!({ "question": "¿Cuál?", "options": [{ "label": "A", "consequence": "rápido" }] })));
        server.mount(list("team", "open").respond_with(ok(Value::Array(team))));
        server.mount(list("mine", "open").respond_with(ok(Value::Array(mine_list))));
        server.mount(list("mine", "closed").respond_with(ok(json!([]))));
        server.mount(list("team", "closed").respond_with(ok(json!([]))));
        server
    }

    fn open(server: &FakeServer, cx: &mut TestAppContext) -> AnyWindowHandle {
        open_sized(server, 1400., cx)
    }

    fn open_sized(server: &FakeServer, height: f32, cx: &mut TestAppContext) -> AnyWindowHandle {
        server.install(cx);
        sign_in(cx);
        cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds { origin: Point::default(), size: size(px(1200.), px(height)) })),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(window, cx))).expect("open test window").0
        })
    }

    fn on_screen(window: AnyWindowHandle, id: &str, cx: &mut TestAppContext) -> bool {
        let id = gpui_kit::SharedString::from(id.to_string());
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .unwrap()
    }

    fn label(window: AnyWindowHandle, id: &str, cx: &mut TestAppContext) -> String {
        let id = gpui_kit::SharedString::from(id.to_string());
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).and_then(|found| found.label().map(str::to_string)).unwrap_or_default()
        })
        .unwrap()
    }

    fn click(window: AnyWindowHandle, id: &str, cx: &mut TestAppContext) {
        let id = gpui_kit::SharedString::from(id.to_string());
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
    }

    fn type_in(window: AnyWindowHandle, field: &str, text: &str, cx: &mut TestAppContext) {
        let (field, text) = (gpui_kit::SharedString::from(field.to_string()), text.to_string());
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(field, cx);
            window.input(&text, cx);
        })
        .unwrap();
    }

    fn answers(server: &FakeServer, code: &str) -> Vec<Value> {
        let route = format!("/api/v1/requests/{code}/answer");
        server.requests().iter().filter(|request| request.method.as_str() == "POST" && request.url.path() == route).map(|request| serde_json::from_slice(&request.body).unwrap()).collect()
    }

    fn stop(cx: &mut TestAppContext) {
        cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
    }

    fn show_requests(window: AnyWindowHandle, cx: &mut TestAppContext) {
        wait_until(cx, "el número de «Por atender»", |cx| on_screen(window, "panel-requests-count", cx));
        click(window, "panel-requests", cx);
        wait_until(cx, "los pedidos de Ana", |cx| on_screen(window, "request-req-a1", cx));
    }

    /// El panel cuenta los tuyos, las tareas dicen a quién esperan, y en
    /// «Equipo» los de otro se leen sin botones mientras el número sigue
    /// siendo tuyo.
    ///
    /// Roturas que atrapa: un número que cuenta los del equipo; la marca
    /// «espera a…» que no llega a la fila; ofrecer contestar el de otro; que
    /// «Mi trabajo» siga delante tras pulsar la fila; que el tablero de
    /// pulsar el árbol no devuelva las tareas.
    #[gpui_kit::test]
    fn the_panel_counts_yours_and_the_team_reads_without_buttons(cx: &mut TestAppContext) {
        let server = server();
        let window = open(&server, cx);
        wait_until(cx, "el número de «Por atender»", |cx| on_screen(window, "panel-requests-count", cx));
        assert_eq!(label(window, "panel-requests-count", cx), "2");
        wait_until(cx, "la marca en la fila", |cx| on_screen(window, "work-waiting-t2", cx));
        assert_eq!(label(window, "work-waiting-t1", cx), "Espera a Ana Ruiz");
        assert_eq!(label(window, "work-waiting-t2", cx), "Espera a Luis");

        show_requests(window, cx);
        assert!(!on_screen(window, "work-row-t1", cx), "«Mi trabajo» sigue delante");
        assert!(on_screen(window, "request-approve-req-a1", cx));
        assert!(!on_screen(window, "request-req-l1", cx), "el de Luis no es de Ana");

        click(window, "requests-scope-team", cx);
        wait_until(cx, "los del equipo", |cx| on_screen(window, "request-req-l1", cx));
        assert!(on_screen(window, "request-not-yours-req-l1", cx));
        assert!(!on_screen(window, "request-option-req-l1-0", cx), "el de Luis no se contesta por él");
        assert_eq!(label(window, "panel-requests-count", cx), "2", "el número sigue siendo de Ana");

        click(window, "tree-everything", cx);
        wait_until(cx, "vuelven las tareas", |cx| on_screen(window, "work-row-t1", cx));
        stop(cx);
    }

    /// Los pedidos de otra organización no salen ni cuentan, se avisa de ellos,
    /// y el aviso lleva a esa organización (command-and-control-527).
    ///
    /// Roturas que atrapa: pintar o contar los de la otra organización; no
    /// avisar de ellos; un aviso que no cambia de organización; que tras
    /// cambiar sigan saliendo los de la de antes.
    #[gpui_kit::test]
    fn the_other_organizations_are_announced_not_listed(cx: &mut TestAppContext) {
        let server = server();
        let org = |id: &str, name: &str| json!({ "id": id, "name": name, "slug": id, "role": "member", "memberCount": 2, "createdAt": "2026-06-09T12:00:00Z", "timezone": "" });
        server.mount(Mock::given(method("GET")).and(path("/api/v1/organizations/")).respond_with(ok(json!([org("o1", "G Studio"), org("o2", "Otra org")]))).with_priority(1));
        let mut elsewhere = request("req-g1", "decide", "t9", ("u1", "Ana Ruiz"), true, json!({ "question": "¿Cuál?", "options": [{ "label": "A", "consequence": "rápido" }] }));
        elsewhere["orgId"] = json!("o2");
        let with_it = |mut list: Vec<Value>| {
            list.push(elsewhere.clone());
            Value::Array(list)
        };
        let list = |scope: &str, status: &str| {
            Mock::given(method("GET")).and(path("/api/v1/requests")).and(query_param("scope", scope.to_string())).and(query_param("status", status.to_string()))
        };
        server.mount(list("team", "open").respond_with(ok(with_it(mine()))).with_priority(1));
        server.mount(list("mine", "open").respond_with(ok(with_it(mine()))).with_priority(1));
        let window = open(&server, cx);
        wait_until(cx, "el número de «Por atender»", |cx| on_screen(window, "panel-requests-count", cx));
        assert_eq!(label(window, "panel-requests-count", cx), "2", "el de la otra organización no cuenta");

        show_requests(window, cx);
        assert!(!on_screen(window, "request-req-g1", cx), "el de la otra organización no se pinta");
        assert_eq!(label(window, "requests-elsewhere-o2", cx), "1 pedido más en Otra org");

        click(window, "requests-elsewhere-o2", cx);
        wait_until(cx, "los de la otra organización", |cx| on_screen(window, "request-req-g1", cx));
        assert!(!on_screen(window, "request-req-a1", cx), "los de la de antes ya no");
        assert_eq!(label(window, "requests-elsewhere-o1", cx), "2 pedidos más en G Studio");
        stop(cx);
    }

    /// Rechazar pide motivo, y mientras el servidor contesta no se puede
    /// mandar otra vez; al contestar pasa a «Resueltos». El ID se copia.
    ///
    /// Roturas que atrapa: rechazar sin motivo; un doble clic que contesta
    /// dos veces; dejarlo en abiertos tras contestarlo; un ID que no copia.
    #[gpui_kit::test]
    fn rejecting_asks_for_a_reason_and_sends_once(cx: &mut TestAppContext) {
        let server = server();
        let gate = Gate::default();
        let mut done = mine()[0].clone();
        done["status"] = json!("answered");
        done["answer"] = json!({ "approved": false, "reason": "el tono" });
        server.mount(Mock::given(method("POST")).and(path("/api/v1/requests/req-a1/answer")).respond_with(gate.hold(ok(done))));
        let window = open(&server, cx);
        show_requests(window, cx);

        click(window, "request-copy-req-a1", cx);
        assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("req-a1"));

        click(window, "request-reject-req-a1", cx);
        click(window, "request-send-reject-req-a1", cx);
        assert!(answers(&server, "req-a1").is_empty(), "sin motivo no sale");
        type_in(window, "request-reason-req-a1", "el tono", cx);
        click(window, "request-send-reject-req-a1", cx);
        wait_until(cx, "la respuesta, retenida", |_| gate.held() == 1);
        click(window, "request-send-reject-req-a1", cx);
        assert_eq!(answers(&server, "req-a1"), [json!({ "approved": false, "reason": "el tono" })], "una sola vez");

        gate.open();
        wait_until(cx, "pasa a «Resueltos»", |cx| on_screen(window, "requests-resolved", cx) && !on_screen(window, "request-req-a1", cx));
        click(window, "requests-resolved", cx);
        wait_until(cx, "«Resueltos», desplegado", |cx| on_screen(window, "request-outcome-req-a1", cx));
        stop(cx);
    }

    /// «No funciona» sin nota la pide en vez de mandar; con ella, manda.
    ///
    /// Rotura que atrapa: un «no funciona» que sale sin decir qué se vio.
    #[gpui_kit::test]
    fn doesnt_work_needs_a_note(cx: &mut TestAppContext) {
        let server = server();
        let mut done = mine()[1].clone();
        done["status"] = json!("answered");
        done["answer"] = json!({ "works": false, "note": "sale 18:40" });
        server.mount(Mock::given(method("POST")).and(path("/api/v1/requests/req-a2/answer")).respond_with(ok(done)));
        let window = open(&server, cx);
        show_requests(window, cx);

        click(window, "request-fails-req-a2", cx);
        assert!(answers(&server, "req-a2").is_empty());
        assert!(on_screen(window, "request-note-required-req-a2", cx), "dice que la nota hace falta");
        type_in(window, "request-note-req-a2", "sale 18:40", cx);
        click(window, "request-fails-req-a2", cx);
        wait_until(cx, "sale la respuesta", |_| !answers(&server, "req-a2").is_empty());
        assert_eq!(answers(&server, "req-a2"), [json!({ "works": false, "note": "sale 18:40" })]);
        stop(cx);
    }

    /// Un agente pide abrir un pedido: «Por atender» delante, aunque se
    /// estuviera en comunicación, y el servidor sabe que se enseñó.
    ///
    /// Roturas que atrapa: que la pantalla no cambie; que el «lo enseñé» no
    /// salga (el MCP diría que no hay app abierta).
    #[gpui_kit::test]
    fn an_agent_asking_to_open_shows_it(cx: &mut TestAppContext) {
        let server = server();
        server.mount(Mock::given(method("POST")).and(path("/api/v1/requests/req-a2/opened")).respond_with(ok(json!(null))));
        let window = open(&server, cx);
        wait_until(cx, "las tareas", |cx| on_screen(window, "work-row-t1", cx));
        click(window, "rail-comms", cx);
        cx.update(|cx| {
            Backend::run(cx, |core| async move {
                core.stream().deliver(cac_core::ServerEvent { event: "request:open".into(), data: json!({ "code": "req-a2", "nonce": "n1" }).to_string() });
            })
        });
        wait_until(cx, "el pedido delante", |cx| on_screen(window, "request-req-a2", cx));
        wait_until(cx, "el «lo enseñé»", |_| server.hits("/api/v1/requests/req-a2/opened") == 1);
        assert_eq!(cx.update(|cx| Backend::snapshot(cx).read(cx).requests.highlight.clone()).as_deref(), Some("req-a2"));
        stop(cx);
    }

    type Shared = Arc<Mutex<Vec<Value>>>;

    /// Un servidor cuyas listas de «mine» y «team» se cambian en plena prueba.
    fn live_server(open: &Shared, closed: &Shared) -> FakeServer {
        let server = server_with_tasks(vec![contract_task("t1", "a", |task| task["title"] = json!("Subir el backend"))]);
        for scope in ["mine", "team"] {
            for (status, list) in [("open", open), ("closed", closed)] {
                let list = list.clone();
                server.mount(
                    Mock::given(method("GET"))
                        .and(path("/api/v1/requests"))
                        .and(query_param("scope", scope.to_string()))
                        .and(query_param("status", status.to_string()))
                        .respond_with(move |_: &wiremock::Request| ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": list.lock().unwrap().clone() }))),
                );
            }
        }
        server
    }

    fn approve(code: &str, summary: &str) -> Value {
        let mut value = request(code, "approve_message", "t1", ("u1", "Ana Ruiz"), true, json!({ "draft": "Hola", "destination": "Basecamp" }));
        value["summary"] = json!(summary);
        value
    }

    fn bounds(window: AnyWindowHandle, id: &str, cx: &mut TestAppContext) -> Option<Bounds<Pixels>> {
        let id = gpui_kit::SharedString::from(id.to_string());
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).map(|found| found.bounds())
        })
        .unwrap()
    }

    fn click_start(window: AnyWindowHandle, id: &str, cx: &mut TestAppContext) {
        let id = gpui_kit::SharedString::from(id.to_string());
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click_at(id, point(px(3.), px(3.)), cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// Una dirección en la pregunta de un `decide` o en la
    /// consecuencia de una opción se pulsa y llega al navegador (que se reconozca
    /// tras `:` lo guarda `request_links`)
    /// (command-and-control-536).
    ///
    /// Roturas que atrapa: pintar la pregunta o la consecuencia como texto
    /// llano.
    #[gpui_kit::test]
    fn links_in_the_question_and_in_an_option_consequence_open(cx: &mut TestAppContext) {
        let mut decide = request(
            "req-q1",
            "decide",
            "t1",
            ("u1", "Ana Ruiz"),
            true,
            json!({ "question": "https://docs.example/q es la pregunta", "options": [{ "label": "A", "consequence": "https://docs.example/c y ya" }] }),
        );
        decide["summary"] = json!("elige");
        let listed: Shared = Arc::new(Mutex::new(vec![decide]));
        let server = live_server(&listed, &Arc::new(Mutex::new(Vec::new())));
        let window = open_sized(&server, 2400., cx);
        show_list(window, "req-q1", cx);
        wait_until(cx, "la consecuencia", |cx| on_screen(window, "request-option-consequence-req-q1-0", cx));

        click_start(window, "request-question-req-q1", cx);
        assert_eq!(cx.opened_url().as_deref(), Some("https://docs.example/q"));
        click_start(window, "request-option-consequence-req-q1-0", cx);
        assert_eq!(cx.opened_url().as_deref(), Some("https://docs.example/c"));
        stop(cx);
    }

    /// Una dirección, una ruta que existe, una que no y una pantalla de la app
    /// escritas en el texto de un pedido se pulsan, y cada una hace lo suyo.
    ///
    /// Roturas que atrapa: la dirección que no llega al navegador; la ruta
    /// que no llega al gestor de ficheros, o que se muestra sin existir; una ruta que no
    /// existe y no dice nada; una pantalla de la app que sale al navegador en
    /// vez de abrirse dentro.
    #[gpui_kit::test]
    fn links_in_a_request_open_what_they_point_at(cx: &mut TestAppContext) {
        let here = std::env::temp_dir().to_string_lossy().to_string();
        let listed: Shared = Arc::new(Mutex::new(vec![
            approve("req-u1", "https://supabase.example/sql/new y listo"),
            approve("req-p1", &format!("{here} existe")),
            approve("req-p2", "/no/existe/cac-504.sql no está"),
            approve("req-r1", "/app/tasks?task=t1 es la tarea"),
        ]));
        let server = live_server(&listed, &Arc::new(Mutex::new(Vec::new())));
        let window = open_sized(&server, 2400., cx);
        show_list(window, "req-u1", cx);
        wait_until(cx, "el último pedido", |cx| on_screen(window, "request-summary-req-r1", cx));

        click_start(window, "request-summary-req-u1", cx);
        assert_eq!(cx.opened_url().as_deref(), Some("https://supabase.example/sql/new"));
        assert!(!OPENED.lock().unwrap().iter().any(|p| p.contains("supabase")), "una dirección no es una ruta");

        // Otras pruebas anotan sus rutas a la vez: se cuentan sólo las suyas.
        let mine = |wanted: &str| OPENED.lock().unwrap().iter().filter(|p| *p == wanted || p.starts_with("/no/existe")).count();
        click_start(window, "request-summary-req-p1", cx);
        wait_until(cx, "la ruta mostrada", |_| mine(&here) == 1);

        click_start(window, "request-summary-req-p2", cx);
        assert_eq!(mine(&here), 1, "una ruta que no existe no se abre");
        wait_until(cx, "el aviso de que no existe", |cx| label(window, "requests-said", cx).contains("/no/existe/cac-504.sql"));

        click_start(window, "request-summary-req-r1", cx);
        assert_eq!(cx.opened_url().as_deref(), Some("https://supabase.example/sql/new"), "la pantalla de la app no se le da al navegador");
        wait_until(cx, "la tarea se abre dentro", |cx| cx.update(|cx| Backend::snapshot(cx).read(cx).task.task_id.clone()).as_deref() == Some("t1"));
        stop(cx);
    }

    fn clipboard(cx: &mut TestAppContext) -> Option<String> {
        cx.read_from_clipboard().and_then(|item| item.text())
    }

    /// Un «Ejecutar» con `apply.sql` y `restore.sql` adjuntos: cada uno con su
    /// botón «Copiar <nombre>» a la vista, el de aplicar junto al comando y el
    /// de deshacer bajo «Para deshacerlo», y cada botón copia el contenido
    /// exacto de su fichero (command-and-control-567). Uno largo sale plegado.
    ///
    /// Roturas que atrapa: un botón sin el nombre del fichero; copiar el otro
    /// fichero, o el contenido recortado o plegado; el de deshacer junto al
    /// comando; no decir qué se copió; enseñar entero uno largo.
    #[gpui_kit::test]
    fn the_attached_files_are_copied_whole_each_in_its_place(cx: &mut TestAppContext) {
        let apply: String = (1..=20).map(|n| format!("update pagos set moneda = 'USD' where id = {n};\n")).collect();
        let restore = "  update pagos set moneda = 'MXN';\n\n".to_string();
        let run = request("req-f1", "run", "t1", ("u1", "Ana Ruiz"), true, json!({
            "command": "Pegar apply.sql en el SQL Editor", "where": "Supabase", "expected": "UPDATE 20", "undo": "Pegar restore.sql",
            "files": [{ "name": "apply.sql", "content": apply, "role": "apply" }, { "name": "restore.sql", "content": restore, "role": "undo" }],
        }));
        let server = live_server(&Arc::new(Mutex::new(vec![run])), &Arc::new(Mutex::new(Vec::new())));
        let window = open_sized(&server, 2400., cx);
        show_list(window, "req-f1", cx);
        wait_until(cx, "los ficheros", |cx| on_screen(window, "request-file-req-f1-1-copy", cx));

        assert_eq!(label(window, "request-file-req-f1-0-copy", cx), "Copiar apply.sql");
        assert_eq!(label(window, "request-file-req-f1-1-copy", cx), "Copiar restore.sql");
        let at = |id: &str, cx: &mut TestAppContext| bounds(window, id, cx).unwrap_or_else(|| panic!("{id} no está"));
        let (command, expected, undo) = (at("request-command-req-f1", cx), at("request-expected-req-f1", cx), at("request-undo-req-f1", cx));
        let (apply_button, restore_button) = (at("request-file-req-f1-0-copy", cx), at("request-file-req-f1-1-copy", cx));
        assert!(apply_button.top() > command.bottom() && apply_button.bottom() < expected.top(), "apply.sql va junto al comando");
        assert!(restore_button.top() > undo.bottom(), "restore.sql va bajo «Para deshacerlo»");

        assert!(on_screen(window, "request-file-req-f1-0-content-line-11", cx));
        assert!(!on_screen(window, "request-file-req-f1-0-content-line-12", cx), "uno largo sale plegado");
        click(window, "request-file-req-f1-0-copy", cx);
        assert_eq!(clipboard(cx).as_deref(), Some(apply.as_str()), "se copia entero, aunque esté plegado");
        assert_eq!(label(window, "requests-said", cx), "Copiado apply.sql");
        click(window, "request-file-req-f1-1-copy", cx);
        assert_eq!(clipboard(cx).as_deref(), Some(restore.as_str()));
        assert_eq!(label(window, "requests-said", cx), "Copiado restore.sql");

        click(window, "request-file-req-f1-0-fold", cx);
        assert!(on_screen(window, "request-file-req-f1-0-content-line-19", cx), "desplegado se ve entero");
        stop(cx);
    }

    /// La lista de pedidos trae los adjuntos sin contenido (sólo nombre,
    /// papel y tamaño): «Copiar apply.sql» lo pide al detalle del pedido por
    /// su código y deja en el portapapeles el contenido exacto; «Ver el
    /// contenido» lo trae y lo enseña. Lo traído se guarda: otro copiar no
    /// vuelve a pedirlo (command-and-control-567).
    ///
    /// Roturas que atrapa: copiar lo que trae la lista (vacío) en vez de
    /// pedirlo; pedir otro pedido o copiar el otro fichero; no enseñar lo
    /// traído al desplegar; volver a pedir el detalle en cada clic.
    #[gpui_kit::test]
    fn a_file_listed_without_its_content_is_fetched_from_the_request_when_copied(cx: &mut TestAppContext) {
        let apply = "update pagos set moneda = 'USD' where id = 7;\n".to_string();
        let restore: String = (1..=20).map(|n| format!("update pagos set moneda = 'MXN' where id = {n};\n")).collect();
        let run = |code: &str| {
            let listed = request(code, "run", "t1", ("u1", "Ana Ruiz"), true, json!({
                "command": "Pegar apply.sql", "where": "Supabase", "expected": "UPDATE 1", "undo": "Pegar restore.sql",
                "files": [{ "name": "apply.sql", "role": "apply", "size": apply.len() }, { "name": "restore.sql", "role": "undo", "size": restore.len() }],
            }));
            let mut detail = listed.clone();
            detail["body"]["files"] = json!([{ "name": "apply.sql", "content": apply, "role": "apply", "size": apply.len() }, { "name": "restore.sql", "content": restore, "role": "undo", "size": restore.len() }]);
            (listed, detail)
        };
        let ((copied, copied_detail), (shown, shown_detail)) = (run("req-l1"), run("req-l2"));
        let server = live_server(&Arc::new(Mutex::new(vec![copied, shown])), &Arc::new(Mutex::new(Vec::new())));
        for (code, detail) in [("req-l1", copied_detail), ("req-l2", shown_detail)] {
            server.mount(
                Mock::given(method("GET"))
                    .and(path(format!("/api/v1/requests/{code}")))
                    .respond_with(move |_: &wiremock::Request| ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": detail.clone() }))),
            );
        }
        let fetched = |code: &str| server.requests().iter().filter(|r| r.method.as_str() == "GET" && r.url.path() == format!("/api/v1/requests/{code}")).count();
        let window = open_sized(&server, 2400., cx);
        show_list(window, "req-l1", cx);
        wait_until(cx, "los ficheros", |cx| on_screen(window, "request-file-req-l2-1-copy", cx));
        assert!(!on_screen(window, "request-file-req-l1-1-content-line-0", cx), "sin contenido no hay bloque");
        assert_eq!(fetched("req-l1") + fetched("req-l2"), 0, "la lista basta para pintar los botones");

        // Copiar sin haberlo visto: lo pide y copia el suyo, no el otro.
        click(window, "request-file-req-l1-0-copy", cx);
        wait_until(cx, "lo copiado", |cx| label(window, "requests-said", cx) == "Copiado apply.sql");
        assert_eq!(clipboard(cx).as_deref(), Some(apply.as_str()));
        click(window, "request-file-req-l1-1-copy", cx);
        wait_until(cx, "lo copiado", |cx| label(window, "requests-said", cx) == "Copiado restore.sql");
        assert_eq!(clipboard(cx).as_deref(), Some(restore.as_str()));
        assert_eq!(fetched("req-l1"), 1, "lo traído se guarda");

        // «Ver el contenido» lo trae y lo enseña entero.
        click(window, "request-file-req-l2-1-fold", cx);
        wait_until(cx, "el contenido traído", |cx| on_screen(window, "request-file-req-l2-1-content-line-0", cx));
        assert!(on_screen(window, "request-file-req-l2-1-content-line-19", cx), "lo que se pidió ver se ve entero");
        stop(cx);
    }

    /// Si el pedido se rehízo entre la lista y el detalle, lo traído es de la
    /// versión nueva y se guarda con ella, no con la de la tarjeta: copiar
    /// otra vez desde la tarjeta vieja lo vuelve a pedir, y la lista nueva lo
    /// encuentra (command-and-control-567).
    ///
    /// Rotura que atrapa: guardar el contenido nuevo con la versión que tenía
    /// la tarjeta, con lo que la tarjeta vieja copiaría lo de otra versión sin
    /// preguntar.
    #[gpui_kit::test]
    fn a_file_fetched_from_a_newer_version_is_kept_for_that_version(cx: &mut TestAppContext) {
        let listed = request("req-v1", "run", "t1", ("u1", "Ana Ruiz"), true, json!({
            "command": "Pegar apply.sql", "where": "Supabase", "expected": "UPDATE 1",
            "files": [{ "name": "apply.sql", "role": "apply", "size": 10 }],
        }));
        let newer = "update pagos set moneda = 'EUR';\n";
        let mut detail = listed.clone();
        detail["version"] = json!(2);
        detail["body"]["files"] = json!([{ "name": "apply.sql", "content": newer, "role": "apply", "size": newer.len() }]);
        let server = live_server(&Arc::new(Mutex::new(vec![listed])), &Arc::new(Mutex::new(Vec::new())));
        server.mount(
            Mock::given(method("GET"))
                .and(path("/api/v1/requests/req-v1"))
                .respond_with(move |_: &wiremock::Request| ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": detail.clone() }))),
        );
        let fetched = || server.requests().iter().filter(|r| r.method.as_str() == "GET" && r.url.path() == "/api/v1/requests/req-v1").count();
        let window = open_sized(&server, 2400., cx);
        show_list(window, "req-v1", cx);
        wait_until(cx, "el fichero", |cx| on_screen(window, "request-file-req-v1-0-copy", cx));
        click(window, "request-file-req-v1-0-copy", cx);
        wait_until(cx, "lo copiado", |cx| label(window, "requests-said", cx) == "Copiado apply.sql");
        assert_eq!(clipboard(cx).as_deref(), Some(newer));
        click(window, "request-file-req-v1-0-copy", cx);
        wait_until(cx, "lo pedido otra vez", |_| fetched() == 2);
        stop(cx);
    }

    /// Un pedido que nombra un `.sql` de esta máquina por su ruta lleva
    /// «Copiar apply.sql», que copia su contenido exacto; pulsar la ruta lo
    /// abre con su programa y «Mostrar en la carpeta» lo muestra. Un `.env` y
    /// un enlace que sale de su carpeta no ofrecen copiar y dicen por qué
    /// (command-and-control-567).
    ///
    /// Roturas que atrapa: no ofrecer copiar una ruta; copiar otra cosa que
    /// el contenido; ofrecer copiar un secreto o lo que apunta un enlace que
    /// sale de su carpeta; callar el motivo; revelar el fichero en vez de
    /// abrirlo al pulsarlo; «Mostrar en la carpeta» que no lo muestra.
    #[gpui_kit::test]
    fn a_path_named_in_a_request_copies_its_content_and_opens_with_its_program(cx: &mut TestAppContext) {
        let dir = std::env::temp_dir().join(format!("cac-567-paths-{}", std::process::id()));
        let outside = std::env::temp_dir().join(format!("cac-567-outside-{}", std::process::id()));
        for d in [&dir, &outside] {
            let _ = std::fs::remove_dir_all(d);
            std::fs::create_dir_all(d).unwrap();
        }
        let sql = "update pagos set moneda = 'USD';\n-- fin\n";
        std::fs::write(dir.join("apply.sql"), sql).unwrap();
        std::fs::write(dir.join(".env"), "DATABASE_URL=postgres://x").unwrap();
        std::fs::write(outside.join("notes.txt"), "fuera").unwrap();
        std::os::unix::fs::symlink(outside.join("notes.txt"), dir.join("link.sql")).unwrap();
        let path = |name: &str| dir.join(name).to_string_lossy().to_string();
        let run = request("req-p1", "run", "t1", ("u1", "Ana Ruiz"), true, json!({
            "command": format!("{} en el SQL Editor", path("apply.sql")), "where": path(".env"), "expected": "UPDATE 1", "undo": path("link.sql"),
        }));
        let server = live_server(&Arc::new(Mutex::new(vec![run])), &Arc::new(Mutex::new(Vec::new())));
        let window = open_sized(&server, 2400., cx);
        show_list(window, "req-p1", cx);
        wait_until(cx, "el botón de copiar", |cx| on_screen(window, "request-command-req-p1-copy-path-0", cx));
        wait_until(cx, "el motivo del enlace", |cx| on_screen(window, "request-undo-req-p1-cannot-copy-0", cx));
        wait_until(cx, "el motivo del .env", |cx| on_screen(window, "request-where-req-p1-cannot-copy-0", cx));

        assert_eq!(label(window, "request-command-req-p1-copy-path-0", cx), "Copiar apply.sql");
        click(window, "request-command-req-p1-copy-path-0", cx);
        wait_until(cx, "lo copiado", |cx| label(window, "requests-said", cx) == "Copiado apply.sql");
        assert_eq!(clipboard(cx).as_deref(), Some(sql));

        assert!(!on_screen(window, "request-where-req-p1-copy-path-0", cx), "un .env no se ofrece");
        assert!(label(window, "request-where-req-p1-cannot-copy-0", cx).contains("parece un secreto"), "{}", label(window, "request-where-req-p1-cannot-copy-0", cx));
        assert!(!on_screen(window, "request-undo-req-p1-copy-path-0", cx), "un enlace que sale de su carpeta no se ofrece");
        assert!(label(window, "request-undo-req-p1-cannot-copy-0", cx).contains("fuera de su carpeta"));

        // Otras pruebas anotan sus rutas a la vez: se miran sólo las de aquí.
        let here = dir.to_string_lossy().to_string();
        let ours = |list: &Mutex<Vec<String>>| list.lock().unwrap().iter().filter(|p| p.starts_with(&here)).cloned().collect::<Vec<_>>();
        click_start(window, "request-command-req-p1-line-0", cx);
        wait_until(cx, "el fichero abierto", |_| !ours(&OPENED_FILES).is_empty());
        assert_eq!(ours(&OPENED_FILES), [path("apply.sql")]);
        assert!(ours(&OPENED).is_empty(), "pulsar la ruta lo abre, no lo revela");
        click(window, "request-command-req-p1-reveal-path-0", cx);
        wait_until(cx, "la carpeta", |_| !ours(&OPENED).is_empty());
        assert_eq!(ours(&OPENED), [path("apply.sql")]);
        stop(cx);
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&outside).unwrap();
    }

    /// Arrastra el ratón de un extremo a otro de un texto y pulsa Ctrl+C.
    fn select_and_copy(window: AnyWindowHandle, id: &str, cx: &mut TestAppContext) -> Option<String> {
        let found = bounds(window, id, cx).unwrap_or_else(|| panic!("{id} no está en pantalla"));
        let y = found.top() + px(8.);
        let mut visual = gpui_kit::VisualTestContext::from_window(window, cx);
        visual.simulate_mouse_down(point(found.left() + px(1.), y), gpui_kit::MouseButton::Left, gpui_kit::Modifiers::default());
        visual.simulate_mouse_move(point(found.right() - px(1.), y), Some(gpui_kit::MouseButton::Left), gpui_kit::Modifiers::default());
        visual.simulate_mouse_up(point(found.right() - px(1.), y), gpui_kit::MouseButton::Left, gpui_kit::Modifiers::default());
        visual.simulate_keystrokes("ctrl-c");
        cx.read_from_clipboard().and_then(|item| item.text())
    }

    /// El texto de un pedido se selecciona con el ratón y se copia con Ctrl+C
    /// (también el que lleva enlaces, tal como está escrito), y el borrador
    /// tiene su botón «Copiar» (command-and-control-543).
    ///
    /// Roturas que atrapa: texto del pedido que no deja seleccionar; un texto
    /// con enlaces que se copia con la marca del markdown (`\_`, `[…](…)`) en
    /// vez de lo escrito; el botón de copiar el borrador que no copia.
    #[gpui_kit::test]
    fn the_text_of_a_request_can_be_selected_and_copied(cx: &mut TestAppContext) {
        let listed: Shared = Arc::new(Mutex::new(vec![
            approve("req-u1", "1. ver https://supabase.example/sql/new_x y *listo* #1 (ok)."),
            approve("req-d1", "resumen llano"),
        ]));
        let server = live_server(&listed, &Arc::new(Mutex::new(Vec::new())));
        let window = open_sized(&server, 2400., cx);
        show_list(window, "req-u1", cx);
        wait_until(cx, "los pedidos", |cx| on_screen(window, "request-draft-req-d1", cx));

        assert_eq!(select_and_copy(window, "request-summary-req-d1", cx).as_deref(), Some("resumen llano"));
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(String::new()));
        assert_eq!(select_and_copy(window, "request-summary-req-u1", cx).as_deref(), Some("1. ver https://supabase.example/sql/new_x y *listo* #1 (ok)."));
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(String::new()));
        assert_eq!(select_and_copy(window, "request-draft-req-d1-line-0", cx).as_deref(), Some("Hola"));

        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(String::new()));
        click(window, "request-copy-draft-req-d1", cx);
        assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("Hola"));
        stop(cx);
    }

    /// Las opciones de un «decide» se seleccionan y se copian sin elegir; sólo
    /// «Elegir» contesta. Lo mismo con la línea del resultado, y una línea de
    /// comando sangrada que lleva un enlace conserva su sangría
    /// (command-and-control-543).
    ///
    /// Roturas que atrapa: el texto de la opción dentro del área de clic (soltar
    /// el arrastre elige); «Elegir» que no contesta; la línea del resultado que no
    /// se deja seleccionar; la sangría que se pierde al pasar por el markdown.
    #[gpui_kit::test]
    fn an_option_is_copied_without_being_chosen_and_choose_answers(cx: &mut TestAppContext) {
        let mut decide = request("req-o1", "decide", "t1", ("u1", "Ana Ruiz"), true, json!({ "question": "¿Cuál?", "options": [{ "label": "Opción A", "consequence": "rápido", "recommended": true }] }));
        decide["summary"] = json!("elige");
        let mut flat = approve("req-i0", "plano");
        flat["body"]["draft"] = json!("sin sangría https://x.example");
        let mut indented = approve("req-i1", "con sangría");
        indented["body"]["draft"] = json!("    con sangría https://x.example");
        let listed: Shared = Arc::new(Mutex::new(vec![decide, flat, indented]));
        let closed: Shared = Arc::new(Mutex::new(Vec::new()));
        let server = live_server(&listed, &closed);
        let mut done = request("req-o1", "decide", "t1", ("u1", "Ana Ruiz"), true, json!({ "question": "¿Cuál?", "options": [{ "label": "Opción A", "consequence": "rápido" }] }));
        done["status"] = json!("answered");
        done["answer"] = json!({ "option": "Opción A" });
        done["answeredBy"] = json!({ "id": "u1", "name": "Ana Ruiz" });
        done["answeredAt"] = json!("2026-11-24T11:00:00Z");
        server.mount(Mock::given(method("POST")).and(path("/api/v1/requests/req-o1/answer")).respond_with(ok(done.clone())));
        let window = open_sized(&server, 2400., cx);
        show_list(window, "req-o1", cx);
        wait_until(cx, "los pedidos", |cx| on_screen(window, "request-draft-req-i1", cx));

        assert_eq!(select_and_copy(window, "request-option-label-req-o1-0", cx).as_deref(), Some("Opción A"));
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(String::new()));
        assert_eq!(select_and_copy(window, "request-option-consequence-req-o1-0", cx).as_deref(), Some("rápido"));
        assert!(answers(&server, "req-o1").is_empty(), "seleccionar el texto no elige la opción");

        let left = |id: &str, cx: &mut TestAppContext| f32::from(bounds(window, id, cx).unwrap().left());
        let (plain, shifted) = (left("request-draft-req-i0-line-0", cx), left("request-draft-req-i1-line-0", cx));
        assert!(shifted - plain > 20., "la sangría se conserva: {plain} contra {shifted}");

        click(window, "request-option-req-o1-0", cx);
        wait_until(cx, "la opción elegida", |_| answers(&server, "req-o1").len() == 1);
        assert_eq!(answers(&server, "req-o1")[0]["option"], "Opción A");
        listed.lock().unwrap().retain(|request| request["code"] != "req-o1");
        *closed.lock().unwrap() = vec![done];
        wait_until(cx, "pasa a «Resueltos»", |cx| on_screen(window, "requests-resolved", cx) && !on_screen(window, "request-req-o1", cx));
        click(window, "requests-resolved", cx);
        wait_until(cx, "el resultado", |cx| on_screen(window, "request-outcome-req-o1", cx));
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(String::new()));
        assert!(select_and_copy(window, "request-outcome-req-o1", cx).is_some_and(|text| text.contains("Opción A")));
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(String::new()));
        assert!(select_and_copy(window, "request-outcome-by-req-o1", cx).is_some_and(|text| text.contains("Ana Ruiz")));
        stop(cx);
    }

    /// Lo que entra por encima no mueve lo que se lee: con la lista deslizada,
    /// un pedido nuevo (que ordena primero) deja la primera tarjeta visible
    /// donde estaba.
    ///
    /// Rotura que atrapa: no corregir el desplazamiento tras pintar la lista
    /// nueva (todo baja lo que mide el pedido que entró).
    #[gpui_kit::test]
    fn a_request_arriving_above_does_not_move_what_is_read(cx: &mut TestAppContext) {
        let codes = ["req-b1", "req-b2", "req-b3", "req-b4", "req-b5", "req-b6"];
        let listed: Shared = Arc::new(Mutex::new(codes.iter().map(|code| approve(code, "uno")).collect()));
        let server = live_server(&listed, &Arc::new(Mutex::new(Vec::new())));
        let window = open_sized(&server, 560., cx);
        show_list(window, "req-b1", cx);
        scroll_down(window, 700., cx);
        let (code, was) = first_visible(window, &codes, cx);
        assert_ne!(code, "req-b1", "la lista tenía que estar deslizada");

        listed.lock().unwrap().insert(0, approve("req-b0", "nuevo"));
        cx.update(|cx| {
            Backend::run(cx, |core| async move {
                core.stream().deliver(cac_core::ServerEvent { event: "request:created".into(), data: json!({ "code": "req-b0" }).to_string() });
            })
        });
        wait_until(cx, "el nuevo en la lista", |cx| cx.update(|cx| Backend::snapshot(cx).read(cx).requests.open.len()) == 7);
        wait_until(cx, "la tarjeta de antes, donde estaba", |cx| bounds(window, &format!("request-{code}"), cx).is_some_and(|now| (f32::from(now.top()) - was).abs() < 1.));
        stop(cx);
    }

    /// Contestar el pedido resaltado no abre «Resueltos»: sólo se abre si el
    /// enlace llegó cuando ya estaba resuelto.
    ///
    /// Rotura que atrapa: abrir «Resueltos» cada vez que el pedido resaltado
    /// cae en resueltos, que es lo que desplegaba la lista bajo quien estaba
    /// contestando.
    #[gpui_kit::test]
    fn answering_the_highlighted_request_does_not_open_resolved(cx: &mut TestAppContext) {
        let listed: Shared = Arc::new(Mutex::new(vec![approve("req-a1", "uno"), approve("req-a2", "dos")]));
        let closed: Shared = Arc::new(Mutex::new(Vec::new()));
        let server = live_server(&listed, &closed);
        server.mount(Mock::given(method("POST")).and(path("/api/v1/requests/req-a1/opened")).respond_with(ok(json!(null))));
        let mut done = approve("req-a1", "uno");
        done["status"] = json!("answered");
        done["answer"] = json!({ "approved": true });
        server.mount(Mock::given(method("POST")).and(path("/api/v1/requests/req-a1/answer")).respond_with(ok(done.clone())));
        let window = open(&server, cx);
        wait_until(cx, "las tareas", |cx| on_screen(window, "work-row-t1", cx));
        cx.update(|cx| {
            Backend::run(cx, |core| async move {
                core.stream().deliver(cac_core::ServerEvent { event: "request:open".into(), data: json!({ "code": "req-a1", "nonce": "n1" }).to_string() });
            })
        });
        wait_until(cx, "el pedido resaltado", |cx| on_screen(window, "request-req-a1", cx));

        *listed.lock().unwrap() = vec![approve("req-a2", "dos")];
        *closed.lock().unwrap() = vec![done];
        click(window, "request-approve-req-a1", cx);
        wait_until(cx, "pasa a «Resueltos»", |cx| on_screen(window, "requests-resolved", cx) && !on_screen(window, "request-req-a1", cx));
        for _ in 0..5 {
            cx.run_until_parked();
            assert!(!on_screen(window, "request-outcome-req-a1", cx), "«Resueltos» no se abre solo");
        }
        stop(cx);
    }

    fn show_list(window: AnyWindowHandle, first: &str, cx: &mut TestAppContext) {
        wait_until(cx, "el número de «Por atender»", |cx| on_screen(window, "panel-requests-count", cx));
        click(window, "panel-requests", cx);
        let wanted = format!("request-{first}");
        wait_until(cx, "los pedidos", |cx| on_screen(window, &wanted, cx));
    }

    fn scroll_down(window: AnyWindowHandle, by: f32, cx: &mut TestAppContext) {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.scroll("requests", ScrollDelta::Pixels(point(px(0.), px(-by))), cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// La primera tarjeta que aún se ve, y a qué altura de la ventana.
    fn first_visible(window: AnyWindowHandle, codes: &[&str], cx: &mut TestAppContext) -> (String, f32) {
        let area = bounds(window, "requests", cx).expect("la lista");
        for code in codes {
            if let Some(card) = bounds(window, &format!("request-{code}"), cx) {
                if card.bottom() > area.top() {
                    return (code.to_string(), f32::from(card.top()));
                }
            }
        }
        panic!("no se ve ninguna tarjeta");
    }

    fn resolved(code: &str) -> Value {
        let mut value = approve(code, &format!("resuelto {code}"));
        value["status"] = json!("answered");
        value["canAnswer"] = json!(false);
        value["answer"] = json!({ "approved": true });
        value
    }

    /// Las consultas a `/api/v1/requests` de ese estado, como pares.
    fn asked(server: &FakeServer, status: &str) -> Vec<HashMap<String, String>> {
        server
            .requests()
            .iter()
            .filter(|request| request.url.path() == "/api/v1/requests")
            .map(|request| request.url.query_pairs().into_owned().collect::<HashMap<String, String>>())
            .filter(|query| query.get("status").map(String::as_str) == Some(status))
            .collect()
    }

    fn closed_page(server: &FakeServer, cursor: &str, template: ResponseTemplate) {
        server.mount(
            Mock::given(method("GET"))
                .and(path("/api/v1/requests"))
                .and(query_param("scope", "mine"))
                .and(query_param("status", "closed"))
                .and(query_param("cursor", cursor.to_string()))
                .respond_with(template)
                .with_priority(1),
        );
    }

    fn page(requests: Vec<Value>, next: &str) -> ResponseTemplate {
        ok(json!({ "requests": requests, "next": next }))
    }

    /// «Resueltos» plegado no pide nada; desplegarlo pide la primera página, y
    /// llevar el scroll al fondo pide la siguiente una sola vez, con su
    /// cursor. Si falla se dice y se reintenta a mano; cuando no hay más, no
    /// se pide más. Y no hay número: lo cargado no es cuántos hay.
    ///
    /// Roturas que atrapa: pedir los resueltos al abrir; no pedir la
    /// siguiente al llegar al fondo; pedirla sin llegar; pedirla dos veces
    /// mientras se desliza; reintentar sola tras un fallo (un bucle contra un
    /// servidor caído); no ofrecer «Reintentar»; seguir pidiendo sin más.
    #[gpui_kit::test]
    fn scrolling_to_the_end_of_resolved_asks_the_next_page_once(cx: &mut TestAppContext) {
        let server = server();
        let first: Vec<Value> = (0..20).map(|n| resolved(&format!("req-c{n:02}"))).collect();
        closed_page(&server, "", page(first, "CUR-1"));
        let gate = Gate::default();
        server.mount(
            Mock::given(method("GET"))
                .and(path("/api/v1/requests"))
                .and(query_param("status", "closed"))
                .and(query_param("cursor", "CUR-1"))
                .respond_with(gate.hold(ResponseTemplate::new(500)))
                .up_to_n_times(1)
                .with_priority(1),
        );
        server.mount(
            Mock::given(method("GET"))
                .and(path("/api/v1/requests"))
                .and(query_param("status", "closed"))
                .and(query_param("cursor", "CUR-1"))
                .respond_with(page(vec![resolved("req-c15"), resolved("req-c16")], ""))
                .with_priority(2),
        );
        let window = open_sized(&server, 1200., cx);
        show_requests(window, cx);
        assert!(asked(&server, "closed").is_empty(), "plegado no se pide");
        assert_eq!(label(window, "requests-resolved", cx), "Resueltos");

        click(window, "requests-resolved", cx);
        wait_until(cx, "la primera página", |cx| on_screen(window, "request-req-c00", cx));
        assert_eq!(asked(&server, "closed").len(), 1);
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
            cx.run_until_parked();
        }
        assert_eq!(asked(&server, "closed").len(), 1, "sin llegar al fondo no se pide la siguiente");

        // Se baja dentro de la espera: el fondo existe cuando la lista ya se
        // pintó, y en una máquina lenta eso llega después de un número fijo de
        // pasadas. Lo que se espera es la petición, contada en la puerta.
        wait_until(cx, "la siguiente, retenida", |cx| {
            scroll_down(window, 4000., cx);
            gate.held() == 1
        });
        assert!(on_screen(window, "requests-closed-end-loading", cx), "abajo dice que está cargando");
        for _ in 0..3 {
            scroll_down(window, 4000., cx);
        }
        gate.open();
        wait_until(cx, "el fallo, dicho", |cx| on_screen(window, "requests-closed-end-error", cx));
        for _ in 0..3 {
            scroll_down(window, 4000., cx);
        }
        let next = |server: &FakeServer| asked(server, "closed").iter().filter(|query| query["cursor"] == "CUR-1").count();
        assert_eq!(next(&server), 1, "una sola petición, y tras el fallo no se reintenta sola");

        click(window, "requests-closed-end-retry", cx);
        wait_until(cx, "la segunda página", |cx| on_screen(window, "request-req-c16", cx));
        for _ in 0..3 {
            scroll_down(window, 4000., cx);
        }
        assert_eq!(next(&server), 2);
        assert_eq!(asked(&server, "closed").len(), 3, "sin más, no se pide más");
        assert!(!on_screen(window, "requests-closed-end-error", cx));
        stop(cx);
    }

    /// Un enlace a un pedido resuelto que no está en lo cargado lo abre: se
    /// pide suelto, se despliega «Resueltos» y se enseña cómo quedó.
    ///
    /// Rotura que atrapa: que la pantalla no lo encuentre (sólo buscaba en lo
    /// que ya tenía).
    #[gpui_kit::test]
    fn a_link_to_a_resolved_request_outside_the_page_opens_it(cx: &mut TestAppContext) {
        let server = server();
        server.mount(Mock::given(method("GET")).and(path("/api/v1/requests/req-old")).respond_with(ok(resolved("req-old"))));
        let window = open(&server, cx);
        wait_until(cx, "las tareas", |cx| on_screen(window, "work-row-t1", cx));
        cx.update(|cx| {
            Backend::run(cx, |core| async move {
                core.open_link("cac://requests?open=req-old").await;
            })
        });
        wait_until(cx, "el pedido resuelto", |cx| on_screen(window, "request-outcome-req-old", cx));
        stop(cx);
    }

    /// La búsqueda va al servidor un rato después de dejar de escribir, y los
    /// chips de tipo y estado también; sin resultados se dice.
    ///
    /// Roturas que atrapa: buscar en local; mandar una petición por tecla;
    /// no mandar el tipo elegido; que filtrar por resueltos siga pidiendo
    /// abiertos; decir «nada te espera» de un filtro sin resultados.
    #[gpui_kit::test]
    fn filters_are_asked_to_the_server(cx: &mut TestAppContext) {
        let server = server();
        let window = open(&server, cx);
        show_requests(window, cx);
        let opens = asked(&server, "open").iter().filter(|query| query["scope"] == "mine").count();

        type_in(window, "requests-search", "req-a", cx);
        cx.run_until_parked();
        assert!(asked(&server, "open").iter().all(|query| !query.contains_key("q")), "no con cada tecla");
        cx.executor().advance_clock(std::time::Duration::from_millis(400));
        wait_until(cx, "la búsqueda, en el servidor", |_| asked(&server, "open").iter().any(|query| query.get("q").map(String::as_str) == Some("req-a")));
        assert_eq!(asked(&server, "open").iter().filter(|query| query.contains_key("q")).count(), 1, "una sola petición");

        click(window, "requests-kind-decide", cx);
        wait_until(cx, "el tipo", |_| asked(&server, "open").iter().any(|query| query.get("kind").map(String::as_str) == Some("decide") && query["q"] == "req-a"));

        let before = asked(&server, "open").len();
        click(window, "requests-status-resolved", cx);
        wait_until(cx, "los resueltos, filtrados", |_| asked(&server, "closed").iter().any(|query| query.get("kind").map(String::as_str) == Some("decide")));
        assert_eq!(asked(&server, "open").len(), before, "filtrando por resueltos no se piden abiertos");
        wait_until(cx, "sin resultados", |cx| on_screen(window, "requests-empty", cx));
        assert_eq!(label(window, "requests-empty", cx), "Ningún pedido coincide con el filtro.");
        assert!(opens >= 1);
        stop(cx);
    }

    /// Cada tecla reinicia la espera: teclear, esperar menos que ella y teclear
    /// otra vez no manda nada hasta que pasa la espera de la última tecla, y
    /// entonces una sola petición, la del texto final.
    ///
    /// Roturas que atrapa: quitar la guarda del turno en `search_soon`, de modo
    /// que cada espera vencida mande su petición.
    #[gpui_kit::test]
    fn each_key_restarts_the_search_wait(cx: &mut TestAppContext) {
        let server = server();
        let window = open(&server, cx);
        show_requests(window, cx);

        type_in(window, "requests-search", "req-a", cx);
        cx.run_until_parked();
        cx.executor().advance_clock(std::time::Duration::from_millis(200));
        type_in(window, "requests-search", "bc", cx);
        cx.run_until_parked();
        cx.executor().advance_clock(std::time::Duration::from_millis(150));
        cx.run_until_parked();
        // El filtro llega al core por su propio hilo: se le da un rato de pared
        // para que, si la espera vencida lo mandara, se vea. Por el lado seguro:
        // un equipo lento sólo deja pasar la rotura, nunca falla de más.
        cx.executor().allow_parking();
        for _ in 0..30 {
            cx.run_until_parked();
            cx.update(|cx| assert_eq!(Backend::snapshot(cx).read(cx).requests.filter.text, "", "la espera de la primera tecla ya venció, pero la segunda la reinició"));
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        cx.executor().advance_clock(std::time::Duration::from_millis(400));
        wait_until(cx, "la búsqueda, en el servidor", |_| asked(&server, "open").iter().any(|query| query.contains_key("q")));
        cx.run_until_parked();
        let searches: Vec<String> = asked(&server, "open").iter().filter_map(|query| query.get("q").cloned()).collect();
        assert_eq!(searches, vec!["req-abc".to_string()], "una sola petición, con el texto final");
        stop(cx);
    }

    /// El servidor de Ana con el mapa de autoridad en `mode`: `req-a1` es una
    /// clase 4 hacia fuera con contexto, `req-a2` no trae clase (de antes del
    /// mapa). Hay una regla, una acción de clase 2 y una de clase 3.
    fn classed_server(mode: &str) -> FakeServer {
        classed_server_reading(Some(mode))
    }

    /// Lo mismo, y con `None` el servidor no contesta el modo (error 500).
    fn classed_server_reading(mode: Option<&str>) -> FakeServer {
        let mut first = request("req-a1", "approve_message", "t1", ("u1", "Ana Ruiz"), true, json!({ "draft": "Hola equipo", "destination": "Basecamp" }));
        first["action"] = json!("message.tcg");
        first["surface"] = json!("tcg:basecamp");
        first["class"] = json!(4);
        first["ruleId"] = json!("r1");
        first["context"] = json!({ "why": "Sale al cliente", "checked": "El hilo de ayer", "ifYes": "Se publica hoy", "ifNo": "Se queda en borrador" });
        let mut list = mine();
        list[0] = first;
        let server = server_listing(list);
        let mode_answer = match mode {
            Some(mode) => ok(json!({ "mode": mode })),
            None => ResponseTemplate::new(500),
        };
        server.mount(Mock::given(method("GET")).and(path("/api/v1/authority/mode")).respond_with(mode_answer));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/authority/rules")).respond_with(ok(json!([
            { "id": "r1", "action": "message.tcg", "surface": "tcg:*", "class": 4, "locked": true, "promotable": true, "ownerKind": "users", "fallbackAfterMinutes": 0, "source": "R-739" }
        ]))));
        server.mount(Mock::given(method("GET")).and(path("/api/v1/actions")).respond_with(ok(json!([
            { "id": "ac1", "orgId": "o1", "action": "prod.data_change", "surface": "dwit:prod:db", "class": 2, "summary": "Corrigió una fila de prueba", "backup": "tabla_bk_0", "revert": "restore.sql", "verified": "una lectura", "links": [], "by": { "id": "bot", "name": "Agente" }, "createdAt": "2026-11-29T10:00:00Z" },
            { "id": "ac2", "orgId": "o1", "action": "merge", "surface": "dwit:main", "class": 3, "summary": "Esto pedía al dueño", "links": [], "by": { "id": "bot", "name": "Agente" }, "createdAt": "2026-11-29T10:00:00Z" }
        ]))));
        server
    }

    /// Una clase 4 hacia fuera enseña su clase con «sombra» mientras la
    /// organización esté en sombra, por qué le llega y su contexto; «se contesta
    /// aquí» sólo sale en `enforce` (en sombra la terminal sigue pudiendo) y
    /// ahí desaparece la «sombra»; uno sin clase no enseña nada de eso.
    ///
    /// Roturas que atrapa: el chip sin «sombra» (alguien creería que ya
    /// filtra) o con ella en `enforce`; un chip en un pedido que no declaró su
    /// acción; «Te llega porque…» sin la fuente de la regla; el contexto que
    /// no sale; el aviso de «se contesta aquí» en sombra, o que falte en
    /// `enforce`; el aviso en uno interno.
    #[gpui_kit::test]
    fn a_class_four_says_its_class_why_it_arrives_its_context_and_where_to_answer(cx: &mut TestAppContext) {
        let server = classed_server("shadow");
        let window = open(&server, cx);
        show_requests(window, cx);
        wait_until(cx, "el chip de sombra", |cx| on_screen(window, "request-shadow-req-a1", cx));
        assert_eq!(label(window, "request-class-req-a1", cx), "4 · Aprobación humana");
        assert!(!on_screen(window, "request-because-req-a1", cx), "why it arrived is folded away");
        click(window, "request-checked-req-a1", cx);
        let because = label(window, "request-because-req-a1", cx);
        assert!(because.contains("R-739") && because.contains("message.tcg"), "{because}");
        assert!(on_screen(window, "request-ifno-req-a1", cx), "what a no does is up front");
        for field in ["why", "checked", "ifYes"] {
            assert!(on_screen(window, &format!("request-context-{field}-req-a1"), cx), "falta {field}");
        }
        assert!(!on_screen(window, "request-in-person-req-a1", cx), "en sombra la terminal todavía puede contestar: el aviso sería mentira");
        assert!(!on_screen(window, "request-class-req-a2", cx) && !on_screen(window, "request-because-req-a2", cx) && !on_screen(window, "request-in-person-req-a2", cx), "uno sin clase no enseña nada de esto");
        stop(cx);

        let server = classed_server("enforce");
        let window = open(&server, cx);
        show_requests(window, cx);
        wait_until(cx, "el chip de clase", |cx| on_screen(window, "request-class-req-a1", cx));
        assert!(!on_screen(window, "request-shadow-req-a1", cx), "en enforce la clase ya filtra: sin «sombra»");
        assert!(on_screen(window, "request-in-person-req-a1", cx), "en enforce se contesta aquí");
        stop(cx);
    }

    /// Si el modo no se pudo leer, el pedido se enseña pero sin chip de clase:
    /// una clase sin «sombra» daría a entender que ya filtra.
    ///
    /// Rotura que atrapa: pintar la clase sin saber el modo.
    #[gpui_kit::test]
    fn without_the_mode_the_class_chip_is_not_drawn(cx: &mut TestAppContext) {
        let server = classed_server_reading(None);
        let window = open(&server, cx);
        show_requests(window, cx);
        wait_until(cx, "el pedido", |cx| on_screen(window, "request-req-a1", cx));
        wait_until(cx, "se preguntó el modo", |_| server.hits("/api/v1/authority/mode") >= 1);
        cx.run_until_parked();
        assert!(!on_screen(window, "request-class-req-a1", cx) && !on_screen(window, "request-shadow-req-a1", cx), "sin el modo no hay chip");
        stop(cx);
    }

    /// «No debió llegarme» lleva su propia nota: marcar no usa ni llena la de
    /// la respuesta.
    ///
    /// Rotura que atrapa: las dos notas son la misma caja (marcar deja el
    /// texto en la respuesta, y un «no funciona» saldría con él).
    #[gpui_kit::test]
    fn the_misrouted_note_is_not_the_answer_note(cx: &mut TestAppContext) {
        let server = server();
        let mut marked = mine()[1].clone();
        marked["misrouted"] = json!({ "reason": "out_of_scope", "note": "otra", "at": "2026-11-30T00:00:00Z" });
        server.mount(Mock::given(method("POST")).and(path("/api/v1/requests/req-a2/misrouted")).respond_with(ok(marked)));
        let window = open(&server, cx);
        show_requests(window, cx);
        click(window, "request-misroute-req-a2", cx);
        wait_until(cx, "las razones", |cx| on_screen(window, "request-misroute-out_of_scope-req-a2", cx));
        click(window, "request-misroute-out_of_scope-req-a2", cx);
        type_in(window, "request-misroute-note-req-a2", "otra", cx);
        click(window, "request-misroute-send-req-a2", cx);
        wait_until(cx, "la marca", |cx| on_screen(window, "request-misrouted-req-a2", cx));
        let body: Vec<Value> = server.requests().iter().filter(|request| request.url.path() == "/api/v1/requests/req-a2/misrouted").map(|request| serde_json::from_slice(&request.body).unwrap()).collect();
        assert_eq!(body, vec![json!({ "reason": "out_of_scope", "note": "otra" })]);

        click(window, "request-fails-req-a2", cx);
        cx.run_until_parked();
        assert!(answers(&server, "req-a2").is_empty(), "el «no funciona» salió con la nota de «No debió llegarme»");
        assert!(on_screen(window, "request-note-required-req-a2", cx), "la nota de la respuesta debía seguir vacía");
        stop(cx);
    }

    /// Un pedido ya contestado también se marca como «No debió llegarme»: el
    /// servidor lo acepta, y de a quien se le pidió.
    ///
    /// Roturas que atrapa: el botón sólo con el pedido abierto; el botón en un
    /// pedido contestado de otra persona.
    #[gpui_kit::test]
    fn an_answered_request_can_still_be_marked_as_misrouted(cx: &mut TestAppContext) {
        let server = server();
        let mut mine_done = resolved("req-c1");
        mine_done["class"] = json!(3);
        let mut theirs = resolved("req-c2");
        theirs["requestedOf"] = json!({ "id": "u2", "name": "Luis" });
        closed_page(&server, "", page(vec![mine_done, theirs], ""));
        let mut marked = resolved("req-c1");
        marked["misrouted"] = json!({ "reason": "lower_class", "at": "2026-11-30T00:00:00Z" });
        server.mount(Mock::given(method("POST")).and(path("/api/v1/requests/req-c1/misrouted")).respond_with(ok(marked)));
        let window = open_sized(&server, 2400., cx);
        show_requests(window, cx);
        click(window, "requests-resolved", cx);
        wait_until(cx, "los resueltos", |cx| on_screen(window, "request-req-c1", cx));
        assert!(on_screen(window, "request-misroute-req-c1", cx), "uno contestado también se marca");
        assert!(!on_screen(window, "request-misroute-req-c2", cx), "el de otra persona no");
        click(window, "request-misroute-req-c1", cx);
        wait_until(cx, "las razones", |cx| on_screen(window, "request-misroute-lower_class-req-c1", cx));
        click(window, "request-misroute-lower_class-req-c1", cx);
        click(window, "request-misroute-send-req-c1", cx);
        wait_until(cx, "la marca", |cx| on_screen(window, "request-misrouted-req-c1", cx));
        stop(cx);
    }

    /// «No debió llegarme»: sin razón no manda nada; con ella manda la razón y
    /// la nota que se escribió, y el pedido se queda con su marca.
    ///
    /// Roturas que atrapa: marcar sin elegir razón; mandar otra razón o
    /// perder la nota; que tras marcar el botón siga ahí (se podría marcar
    /// dos veces) o la marca no diga la razón.
    #[gpui_kit::test]
    fn marking_a_request_as_misrouted_needs_a_reason_and_sends_it_with_the_note(cx: &mut TestAppContext) {
        let server = classed_server("shadow");
        let mut marked = request("req-a1", "approve_message", "t1", ("u1", "Ana Ruiz"), true, json!({ "draft": "Hola equipo", "destination": "Basecamp" }));
        marked["class"] = json!(4);
        marked["misrouted"] = json!({ "reason": "lower_class", "note": "lo hacía solo", "at": "2026-11-30T00:00:00Z" });
        server.mount(Mock::given(method("POST")).and(path("/api/v1/requests/req-a1/misrouted")).respond_with(ok(marked)));
        let window = open(&server, cx);
        show_requests(window, cx);
        let sent = |server: &FakeServer| -> Vec<Value> {
            server.requests().iter().filter(|request| request.method.as_str() == "POST" && request.url.path() == "/api/v1/requests/req-a1/misrouted").map(|request| serde_json::from_slice(&request.body).unwrap()).collect()
        };

        click(window, "request-misroute-req-a1", cx);
        wait_until(cx, "las razones", |cx| on_screen(window, "request-misroute-lower_class-req-a1", cx));
        for reason in ["ours_to_decide", "already_answered", "out_of_scope", "lower_class", "wrong_person"] {
            assert!(on_screen(window, &format!("request-misroute-{reason}-req-a1"), cx), "falta la razón {reason}");
        }
        click(window, "request-misroute-send-req-a1", cx);
        cx.run_until_parked();
        assert!(sent(&server).is_empty(), "marcó sin elegir razón");

        click(window, "request-misroute-lower_class-req-a1", cx);
        type_in(window, "request-misroute-note-req-a1", "lo hacía solo", cx);
        click(window, "request-misroute-send-req-a1", cx);
        wait_until(cx, "la marca", |cx| on_screen(window, "request-misrouted-req-a1", cx));
        assert_eq!(sent(&server), vec![json!({ "reason": "lower_class", "note": "lo hacía solo" })]);
        assert!(label(window, "request-misrouted-req-a1", cx).contains("Lo podía hacer el agente solo"), "{}", label(window, "request-misrouted-req-a1", cx));
        assert!(!on_screen(window, "request-misroute-req-a1", cx), "ya marcado, no se marca dos veces");
        stop(cx);
    }

    /// «Lo que hicieron solos» sale plegado con la cuenta, al desplegarlo
    /// enseña sólo lo de clase 2 con su respaldo y cómo deshacerlo, y cada
    /// uno se copia; apagado el mapa, no sale.
    ///
    /// Roturas que atrapa: enseñar una acción de clase 3; desplegado de
    /// salida; copiar otro texto que el que dice «Para deshacer»; la sección
    /// con el mapa apagado.
    #[gpui_kit::test]
    fn what_agents_did_alone_is_folded_shows_class_two_and_copies_the_undo(cx: &mut TestAppContext) {
        let server = classed_server("shadow");
        let window = open_sized(&server, 2400., cx);
        show_requests(window, cx);
        wait_until(cx, "la sección", |cx| on_screen(window, "requests-solos-toggle", cx));
        assert!(label(window, "requests-solos-toggle", cx).contains("1 acción"), "{}", label(window, "requests-solos-toggle", cx));
        assert!(!on_screen(window, "request-solo-ac1", cx), "debía salir plegado");
        click(window, "requests-solos-toggle", cx);
        wait_until(cx, "la acción", |cx| on_screen(window, "request-solo-ac1", cx));
        assert!(!on_screen(window, "request-solo-ac2", cx), "una de clase 3 no es de las que hicieron solos");
        assert!(on_screen(window, "request-solo-backup-ac1", cx) && on_screen(window, "request-solo-verified-ac1", cx));
        click(window, "request-solo-copy-revert-ac1", cx);
        assert_eq!(clipboard(cx).as_deref(), Some("restore.sql"));
        stop(cx);

        let server = classed_server("off");
        let window = open(&server, cx);
        show_requests(window, cx);
        cx.run_until_parked();
        assert!(!on_screen(window, "requests-solos-toggle", cx), "con el mapa apagado no hay nada que enseñar");
        stop(cx);
    }

    fn with_task(mut value: Value, context: Value, stage: &str, deliverable: (&str, &str)) -> Value {
        value["taskContext"] = context;
        value["stage"] = json!(stage);
        value["deliverable"] = json!({ "id": deliverable.0, "ref": "cac-9", "title": deliverable.1, "link": "/tasks?task=t1" });
        value
    }

    fn one_of(values: Vec<Value>) -> (FakeServer, Shared) {
        let listed: Shared = Arc::new(Mutex::new(values));
        (live_server(&listed, &Arc::new(Mutex::new(Vec::new()))), listed)
    }

    /// The card answers without opening anything: the ask, what is recommended,
    /// what a no does (only to approve or run) and the rest folded.
    ///
    /// Breakages caught: the summary as headline when there is a question; a
    /// decision saying «if you say no»; the checked part unfolded from the
    /// start, or a summary lost because it was not the question.
    #[gpui_kit::test]
    fn the_card_says_the_ask_up_front_and_folds_the_rest(cx: &mut TestAppContext) {
        let ana = ("u1", "Ana Ruiz");
        let context = json!({ "question": "How do we load them?", "recommendation": "Load them unassigned", "ifNo": "It waits a day", "why": "Totals change" });
        let mut decide = request("req-d1", "decide", "t1", ana, true, json!({ "question": "Longer ask", "options": [{ "label": "Unassigned", "consequence": "all go in", "recommended": true }, { "label": "Drop", "consequence": "totals differ" }] }));
        decide["context"] = context;
        let mut run = request("req-r1", "run", "t1", ana, true, json!({ "command": "make key", "where": "laptop", "expected": "ok" }));
        run["context"] = json!({ "ifNo": "Backups stay unchecked" });
        let (server, _) = one_of(vec![decide, run]);
        let window = open_sized(&server, 2400., cx);
        show_list(window, "req-d1", cx);
        wait_until(cx, "the second card", |cx| on_screen(window, "request-req-r1", cx));
        assert_eq!(select_and_copy(window, "request-question-req-d1", cx).as_deref(), Some("How do we load them?"));
        assert_eq!(select_and_copy(window, "request-recommendation-req-d1", cx).as_deref(), Some("Load them unassigned"));
        assert!(!on_screen(window, "request-ifno-req-d1", cx), "a decision says each consequence in its option");
        assert!(on_screen(window, "request-ifno-req-r1", cx), "running says what a no does");
        assert!(on_screen(window, "request-summary-req-r1", cx), "an old request's summary is its question");
        assert!(!on_screen(window, "request-recommendation-req-r1", cx), "nothing is recommended for it");
        assert!(!on_screen(window, "request-summary-req-d1", cx) && !on_screen(window, "request-context-why-req-d1", cx), "folded");
        click(window, "request-checked-req-d1", cx);
        wait_until(cx, "unfolded", |cx| on_screen(window, "request-context-why-req-d1", cx));
        assert!(on_screen(window, "request-summary-req-d1", cx) && on_screen(window, "request-body-question-req-d1", cx));
        assert!(!on_screen(window, "request-context-ifNo-req-d1", cx));
        stop(cx);
    }

    /// «De la tarea»: what the server read, each title opening what it names,
    /// and said outright when the task links nothing.
    ///
    /// Breakages caught: a row lost; a title that does not open; the empty
    /// sentence without the handoff or without the way to the task; the section
    /// on a request that carries no task context.
    #[gpui_kit::test]
    fn the_card_shows_what_the_task_says_and_opens_it(cx: &mut TestAppContext) {
        let linked = json!({
            "where": "Rehearsed on the copy", "whereAt": "2026-12-26T12:00:00Z",
            "requirements": [{ "title": "Migration › History", "url": "https://docs.example/req" }],
            "pages": [{ "title": "Night plan", "url": "https://docs.example/page" }],
            "decisions": [{ "title": "2026-12-22 · Read only for 30 days" }],
            "prs": [{ "title": "#88 Import in batches · draft", "url": "https://github.example/pr/88" }],
        });
        let (server, _) = one_of(vec![
            with_task(approve("req-t1", "one"), linked, "rest", ("t1", "Import")),
            with_task(approve("req-t2", "two"), json!({ "where": "Script ready" }), "rest", ("t1", "Import")),
            approve("req-t3", "three"),
        ]);
        let window = open_sized(&server, 2400., cx);
        show_list(window, "req-t1", cx);
        wait_until(cx, "the last card", |cx| on_screen(window, "request-req-t3", cx));
        assert!(label(window, "request-from-where-req-t1", cx).ends_with("· Rehearsed on the copy"), "{}", label(window, "request-from-where-req-t1", cx));
        assert_eq!(label(window, "request-from-requirement-req-t1-0", cx), "Migration › History");
        assert_eq!(label(window, "request-from-page-req-t1-0", cx), "Night plan");
        assert_eq!(label(window, "request-from-decision-req-t1-0", cx), "2026-12-22 · Read only for 30 days");
        assert!(!on_screen(window, "request-from-nothing-req-t1", cx) && !on_screen(window, "request-from-open-req-t1", cx));
        click_start(window, "request-from-pr-req-t1-0", cx);
        assert_eq!(cx.opened_url().as_deref(), Some("https://github.example/pr/88"));
        click_start(window, "request-from-page-req-t1-0", cx);
        assert_eq!(cx.opened_url().as_deref(), Some("https://docs.example/page"));

        assert_eq!(label(window, "request-from-nothing-req-t2", cx), "Sin requisito, páginas, decisiones ni PR ligados.");
        assert!(on_screen(window, "request-from-where-req-t2", cx) && on_screen(window, "request-from-open-req-t2", cx));
        assert!(!on_screen(window, "request-from-req-t3", cx), "without task context there is no section");
        click(window, "request-from-open-req-t2", cx);
        wait_until(cx, "the task, opened", |cx| !on_screen(window, "request-req-t2", cx));
        stop(cx);
    }

    /// «No lo voy a correr» asks why and sends it; hand steps are listed and
    /// answered with a note.
    ///
    /// Breakages caught: declining without a reason; the decline sent as done;
    /// steps not shown; the pasted-output field for steps that print nothing.
    #[gpui_kit::test]
    fn a_run_can_be_declined_with_its_reason_and_hand_steps_are_listed(cx: &mut TestAppContext) {
        let ana = ("u1", "Ana Ruiz");
        let (server, _) = one_of(vec![
            declinable("req-n1"),
            request("req-n2", "run", "t1", ana, true, json!({ "steps": ["Open the console", "Create the key"], "where": "console", "expected": "a key" })),
        ]);
        server.mount(Mock::given(method("POST")).and(path("/api/v1/requests/req-n1/decline")).respond_with(ok(json!({ "code": "req-n1", "status": "answered" }))));
        let window = open_sized(&server, 2400., cx);
        show_list(window, "req-n1", cx);
        wait_until(cx, "the second card", |cx| on_screen(window, "request-req-n2", cx));
        assert!(on_screen(window, "request-output-req-n1", cx));
        assert!(on_screen(window, "request-step-req-n2-1", cx) && on_screen(window, "request-note-req-n2", cx));
        assert!(!on_screen(window, "request-output-req-n2", cx) && !on_screen(window, "request-command-req-n2", cx));

        click(window, "request-decline-req-n1", cx);
        click(window, "request-send-decline-req-n1", cx);
        cx.run_until_parked();
        assert!(declines(&server, "req-n1").is_empty(), "a decline needs its reason");
        type_in(window, "request-decline-reason-req-n1", "not today", cx);
        click(window, "request-send-decline-req-n1", cx);
        wait_until(cx, "the decline, sent", |_| declines(&server, "req-n1").len() == 1);
        assert_eq!(declines(&server, "req-n1")[0], json!({ "reason": "not today" }));
        assert!(answers(&server, "req-n1").is_empty(), "never as an answer, which an older server saves as done");
        stop(cx);
    }

    fn declinable(code: &str) -> Value {
        let mut run = request(code, "run", "t1", ("u1", "Ana Ruiz"), true, json!({ "command": "make key", "where": "laptop", "expected": "ok" }));
        run["canDecline"] = json!(true);
        run
    }

    fn declines(server: &FakeServer, code: &str) -> Vec<Value> {
        let route = format!("/api/v1/requests/{code}/decline");
        server.requests().iter().filter(|request| request.method.as_str() == "POST" && request.url.path() == route).map(|request| serde_json::from_slice(&request.body).unwrap()).collect()
    }

    /// A server that does not say it stores declines is not offered one, and
    /// the card says why.
    ///
    /// Breakages caught: the button offered to an older server; no reason said;
    /// «Hecho» lost with it.
    #[gpui_kit::test]
    fn an_older_server_is_not_offered_a_decline(cx: &mut TestAppContext) {
        let (server, _) = one_of(vec![request("req-o1", "run", "t1", ("u1", "Ana Ruiz"), true, json!({ "command": "make key", "where": "laptop", "expected": "ok" }))]);
        let window = open_sized(&server, 2400., cx);
        show_list(window, "req-o1", cx);
        assert!(on_screen(window, "request-done-req-o1", cx));
        assert!(!on_screen(window, "request-decline-req-o1", cx));
        assert_eq!(label(window, "request-decline-unsupported-req-o1", cx), "«No lo voy a correr» no está disponible: este servidor todavía no sabe guardarlo.");
        stop(cx);
    }

    /// The server was rolled back under an open card: the 404 keeps what was
    /// typed and says why it did not go.
    ///
    /// Breakages caught: the card closed or its reason wiped on a refusal; a
    /// bare «not found»; the second try sending something else.
    #[gpui_kit::test]
    fn a_refused_decline_keeps_the_reason_and_says_why(cx: &mut TestAppContext) {
        let (server, _) = one_of(vec![declinable("req-n3")]);
        server.mount(Mock::given(method("POST")).and(path("/api/v1/requests/req-n3/decline")).respond_with(ResponseTemplate::new(404).set_body_string("404 page not found")));
        let window = open_sized(&server, 2400., cx);
        show_list(window, "req-n3", cx);
        click(window, "request-decline-req-n3", cx);
        type_in(window, "request-decline-reason-req-n3", "not today", cx);
        click(window, "request-send-decline-req-n3", cx);
        wait_until(cx, "the refusal", |cx| on_screen(window, "request-problem-req-n3", cx));
        assert_eq!(label(window, "request-problem-req-n3", cx), "No se mandó: este servidor todavía no sabe guardar «no lo voy a correr». Tu motivo sigue escrito.");
        click(window, "request-send-decline-req-n3", cx);
        wait_until(cx, "the second try", |_| declines(&server, "req-n3").len() == 2);
        assert_eq!(declines(&server, "req-n3")[1], json!({ "reason": "not today" }));
        assert!(answers(&server, "req-n3").is_empty());
        stop(cx);
    }

    /// A comment on the thread that does not answer is shown on the open card,
    /// with its link; the usual buttons stay.
    ///
    /// Breakages caught: the comment dropped; another person's told as «tuyo»;
    /// a link that does not open; the card without its buttons.
    #[gpui_kit::test]
    fn a_thread_comment_is_shown_and_answers_nothing(cx: &mut TestAppContext) {
        let said = json!({ "excerpt": "thanks, I will look later", "url": "https://example.test/thread#c1", "at": "2026-11-24T10:00:00Z" });
        let with = |code: &str, mine: bool| {
            let mut run = request(code, "run", "t1", ("u1", "Ana Ruiz"), mine, json!({ "command": "make key", "where": "laptop", "expected": "ok" }));
            run["threadComment"] = said.clone();
            run
        };
        let (server, _) = one_of(vec![with("req-h1", true), with("req-h2", false), request("req-h3", "obtain", "t1", ("u1", "Ana Ruiz"), true, json!({ "what": "a key", "from": "Bea" }))]);
        let window = open_sized(&server, 2400., cx);
        show_list(window, "req-h1", cx);
        wait_until(cx, "the last card", |cx| on_screen(window, "request-req-h3", cx));
        assert_eq!(label(window, "request-comment-req-h1", cx), "Hay un comentario tuyo en el hilo");
        assert_eq!(label(window, "request-comment-req-h2", cx), "Hay un comentario de Ana Ruiz en el hilo");
        assert!(!on_screen(window, "request-comment-req-h3", cx));
        assert_eq!(select_and_copy(window, "request-comment-excerpt-req-h1", cx).as_deref(), Some("thanks, I will look later"));
        assert!(on_screen(window, "request-done-req-h1", cx), "still to be confirmed");
        click_start(window, "request-comment-open-req-h1", cx);
        assert_eq!(cx.opened_url().as_deref(), Some("https://example.test/thread#c1"));
        stop(cx);
    }

    /// An answer recorded by chat says so and by which session; a declined
    /// command does not repeat its reason in the note the server keeps for
    /// older clients.
    ///
    /// Breakages caught: the session not named or named whole; an older
    /// server's answer losing its line; the reason said twice.
    #[gpui_kit::test]
    fn an_answer_by_chat_names_its_session(cx: &mut TestAppContext) {
        let by_chat = |code: &str, session: Option<&str>| {
            let mut value = resolved(code);
            value["answeredVia"] = json!("session");
            value["answeredBy"] = json!({ "id": "u1", "name": "Ana Ruiz" });
            value["answeredAt"] = json!("2026-11-24T10:00:00Z");
            if let Some(session) = session {
                value["answeredSession"] = json!(session);
            }
            value
        };
        let mut declined = by_chat("req-c3", None);
        declined["kind"] = json!("run");
        declined["answer"] = json!({ "declined": true, "reason": "not today", "note": "NOT RUN: not today" });
        let closed = vec![by_chat("req-c1", Some("1a2b3c4d-5e6f-7a8b")), by_chat("req-c2", None), declined];
        let server = live_server(&Arc::new(Mutex::new(Vec::new())), &Arc::new(Mutex::new(closed)));
        let window = open_sized(&server, 2400., cx);
        wait_until(cx, "the panel", |cx| on_screen(window, "panel-requests", cx));
        click(window, "panel-requests", cx);
        wait_until(cx, "«Resueltos»", |cx| on_screen(window, "requests-resolved", cx));
        click(window, "requests-resolved", cx);
        wait_until(cx, "the outcomes", |cx| on_screen(window, "request-outcome-req-c3", cx));
        let by = select_and_copy(window, "request-outcome-by-req-c1", cx).unwrap_or_default();
        assert!(by.ends_with("· registrado por chat, sesión 1a2b3c4d"), "{by}");
        let by = select_and_copy(window, "request-outcome-by-req-c2", cx).unwrap_or_default();
        assert!(by.ends_with("· desde una sesión"), "{by}");
        assert!(!on_screen(window, "request-outcome-note-req-c3", cx), "the reason is said once");
        stop(cx);
    }

    /// Two groups: start-up requests first, together by deliverable and oldest
    /// first, under its title.
    ///
    /// Breakages caught: the server's order kept; a header missing or repeated;
    /// headers on an inbox with no start-up request.
    #[gpui_kit::test]
    fn start_up_requests_are_grouped_by_deliverable(cx: &mut TestAppContext) {
        let at = |code: &str, time: &str, stage: &str, deliverable: (&str, &str)| {
            let mut value = with_task(approve(code, code), json!({ "where": "x" }), stage, deliverable);
            value["createdAt"] = json!(time);
            value
        };
        let (import, weather) = (("d1", "Import history"), ("d2", "Weather map"));
        let (server, listed) = one_of(vec![
            at("req-g1", "2026-12-20T10:00:00Z", "rest", import),
            at("req-g2", "2026-12-26T11:00:00Z", "start", import),
            at("req-g3", "2026-12-26T09:00:00Z", "start", weather),
            at("req-g4", "2026-12-26T08:00:00Z", "start", import),
        ]);
        let window = open_sized(&server, 4000., cx);
        show_list(window, "req-g1", cx);
        let top = |id: &str, cx: &mut TestAppContext| f32::from(bounds(window, id, cx).unwrap_or_else(|| panic!("{id}")).top());
        let order = ["requests-group-start-d1", "request-req-g4", "request-req-g2", "requests-group-start-d2", "request-req-g3", "requests-group-rest", "request-req-g1"];
        let tops: Vec<f32> = order.iter().map(|id| top(id, cx)).collect();
        assert!(tops.windows(2).all(|pair| pair[0] < pair[1]), "{tops:?}");
        assert_eq!(label(window, "requests-group-start-d1", cx), "Para arrancar · Import history · 2 pedidos, en el orden en que se pidieron");
        assert_eq!(label(window, "requests-group-start-d2", cx), "Para arrancar · Weather map · 1 pedido");

        *listed.lock().unwrap() = vec![at("req-g1", "2026-12-20T10:00:00Z", "rest", import)];
        cx.update(|cx| {
            Backend::run(cx, |core| async move {
                core.stream().deliver(cac_core::ServerEvent { event: "request:updated".into(), data: json!({ "code": "req-g1" }).to_string() });
            })
        });
        wait_until(cx, "without start-up requests, no headers", |cx| !on_screen(window, "requests-group-rest", cx) && !on_screen(window, "requests-group-start-d1", cx) && on_screen(window, "request-req-g1", cx));
        stop(cx);
    }

    /// The headers are children of what scrolls: a link still lands on its card.
    ///
    /// Breakage caught: scrolling to the card's position without counting them.
    #[gpui_kit::test]
    fn a_link_scrolls_to_its_card_below_the_group_headers(cx: &mut TestAppContext) {
        let codes = ["req-h1", "req-h2", "req-h3", "req-h4", "req-h5", "req-h6", "req-h7", "req-h8"];
        let (server, _) = one_of(
            codes.iter().enumerate().map(|(n, code)| {
                let mut value = with_task(approve(code, code), json!({ "where": "x" }), "start", (["d1", "d2", "d3", "d4"][n / 2], "Deliverable"));
                value["createdAt"] = json!(format!("2026-12-26T0{n}:00:00Z"));
                value
            })
            .collect(),
        );
        server.mount(Mock::given(method("POST")).and(path("/api/v1/requests/req-h5/opened")).respond_with(ok(json!(null))));
        let window = open_sized(&server, 560., cx);
        wait_until(cx, "the tasks", |cx| on_screen(window, "work-row-t1", cx));
        cx.update(|cx| {
            Backend::run(cx, |core| async move {
                core.stream().deliver(cac_core::ServerEvent { event: "request:open".into(), data: json!({ "code": "req-h5", "nonce": "n1" }).to_string() });
            })
        });
        wait_until(cx, "the highlighted card, in view", |cx| {
            let (Some(area), Some(card)) = (bounds(window, "requests", cx), bounds(window, "request-req-h5", cx)) else { return false };
            f32::from(card.top()) >= f32::from(area.top()) - 2. && (f32::from(card.bottom()) <= f32::from(area.bottom()) + 2. || f32::from(card.top()) <= f32::from(area.top()) + 2.)
        });
        stop(cx);
    }

    /// «Resueltos» says why a request was withdrawn.
    #[gpui_kit::test]
    fn a_withdrawn_request_says_why(cx: &mut TestAppContext) {
        let mut gone = resolved("req-w1");
        gone["status"] = json!("withdrawn");
        gone["answer"] = json!(null);
        gone["withdrawReason"] = json!("plan_changed");
        gone["withdrawNote"] = json!("Moved to next week");
        let server = live_server(&Arc::new(Mutex::new(Vec::new())), &Arc::new(Mutex::new(vec![gone])));
        let window = open(&server, cx);
        wait_until(cx, "the panel", |cx| on_screen(window, "panel-requests", cx));
        click(window, "panel-requests", cx);
        wait_until(cx, "«Resueltos»", |cx| on_screen(window, "requests-resolved", cx));
        click(window, "requests-resolved", cx);
        wait_until(cx, "the outcome", |cx| on_screen(window, "request-outcome-req-w1", cx));
        assert_eq!(select_and_copy(window, "request-outcome-withdraw-note-req-w1", cx).as_deref(), Some("Moved to next week"));
        stop(cx);
    }

    /// «Preguntar» sends the question and shows where it got and what came
    /// back, without answering the request.
    ///
    /// Breakages caught: sending an empty question; the question answering the
    /// request; the thread or its state not painted; a refusal that is mute.
    #[gpui_kit::test]
    fn asking_shows_the_thread_and_answers_nothing(cx: &mut TestAppContext) {
        let (server, _) = one_of(vec![approve("req-q1", "one"), approve("req-q2", "two")]);
        let mut asked = approve("req-q1", "one");
        asked["questions"] = json!([{ "id": "m1", "text": "Does it matter?", "askedAt": "2026-11-24T10:14:00Z", "state": "taken", "sessionName": "import", "byCreator": true }]);
        server.mount(Mock::given(method("POST")).and(path("/api/v1/requests/req-q1/questions")).respond_with(ok(asked)));
        server.mount(Mock::given(method("POST")).and(path("/api/v1/requests/req-q2/questions")).respond_with(ResponseTemplate::new(409).set_body_json(json!({ "success": false, "error": "no-linked-pc", "message": "none" }))));
        let window = open_sized(&server, 2400., cx);
        show_list(window, "req-q1", cx);
        assert!(!on_screen(window, "request-thread-req-q1", cx), "no box until asked for");
        click(window, "request-ask-req-q1", cx);
        click(window, "request-ask-send-req-q1", cx);
        cx.run_until_parked();
        assert_eq!(server.hits("/api/v1/requests/req-q1/questions"), 0, "nothing to ask, nothing sent");
        type_in(window, "request-ask-text-req-q1", "Does it matter?", cx);
        click(window, "request-ask-send-req-q1", cx);
        wait_until(cx, "the thread", |cx| on_screen(window, "request-question-meta-req-q1-m1", cx));
        let meta = label(window, "request-question-meta-req-q1-m1", cx);
        assert!(meta.ends_with("· tomada por «import»"), "{meta}");
        let sent: Vec<Value> = server.requests().iter().filter(|request| request.url.path() == "/api/v1/requests/req-q1/questions").map(|request| serde_json::from_slice(&request.body).unwrap()).collect();
        assert_eq!(sent, [json!({ "text": "Does it matter?" })]);
        assert!(answers(&server, "req-q1").is_empty());
        assert!(on_screen(window, "request-approve-req-q1", cx), "still to be answered");

        click(window, "request-ask-req-q2", cx);
        type_in(window, "request-ask-text-req-q2", "hello", cx);
        click(window, "request-ask-send-req-q2", cx);
        wait_until(cx, "the refusal", |cx| on_screen(window, "request-problem-req-q2", cx));
        stop(cx);
    }

    fn sealed(code: &str, state: &str) -> Value {
        let mut value = approve(code, "one");
        value["seal"] = json!({
            "state": state,
            "sources": [{ "kind": "thread", "name": "Sales", "url": "https://example.test/thread", "date": "2026-11-24", "found": "Nobody says" }],
            "check": { "verdict": "PASA", "what": "read it whole", "at": "2026-11-24T09:48:00Z" },
            "change": { "kind": "comment", "who": "Marta", "title": "Sales", "url": "https://example.test/new", "excerpt": "Leave them", "at": "2026-11-24T11:20:00Z" },
        });
        value
    }

    /// The seal: its sources behind the chip when checked, in view without one,
    /// and a stale one says what arrived and does not let the text go as it is.
    ///
    /// Breakages caught: a seal chip on a pending or stale request; sources
    /// hidden without a seal; «Aprobar y publicar» enabled when stale; an
    /// unchanged text sent through «Editar y aprobar»; the doubt not marked.
    #[gpui_kit::test]
    fn the_seal_shows_its_sources_and_a_stale_one_holds_the_approval(cx: &mut TestAppContext) {
        let mut pending = sealed("req-s2", "pending");
        pending["doubt"] = json!("task_done");
        let (server, _) = one_of(vec![sealed("req-s1", "checked"), pending, sealed("req-s3", "stale")]);
        server.mount(Mock::given(method("POST")).and(path("/api/v1/requests/req-s3/answer")).respond_with(ok(json!({ "code": "req-s3", "status": "answered" }))));
        let window = open_sized(&server, 3000., cx);
        show_list(window, "req-s1", cx);
        wait_until(cx, "the last card", |cx| on_screen(window, "request-req-s3", cx));
        assert!(on_screen(window, "request-seal-req-s1", cx) && !on_screen(window, "request-sources-req-s1", cx));
        click(window, "request-seal-req-s1", cx);
        wait_until(cx, "the sources", |cx| on_screen(window, "request-sources-req-s1", cx));
        click_start(window, "request-source-req-s1-0", cx);
        assert_eq!(cx.opened_url().as_deref(), Some("https://example.test/thread"));
        assert!(!on_screen(window, "request-seal-req-s2", cx) && on_screen(window, "request-sources-req-s2", cx), "no seal, sources in view");
        assert!(on_screen(window, "request-doubt-req-s2", cx) && !on_screen(window, "request-doubt-req-s1", cx));
        assert!(!on_screen(window, "request-seal-req-s3", cx));
        assert_eq!(label(window, "request-stale-req-s3", cx), "Llegó un comentario nuevo; hay que revisarlo otra vez");

        click(window, "request-approve-req-s3", cx);
        cx.run_until_parked();
        assert!(answers(&server, "req-s3").is_empty(), "a stale seal does not let it go as it is");
        click(window, "request-edit-req-s3", cx);
        click(window, "request-approve-text-req-s3", cx);
        cx.run_until_parked();
        assert!(answers(&server, "req-s3").is_empty(), "the same text is not an edit");
        type_in(window, "request-text-req-s3", " changed", cx);
        click(window, "request-approve-text-req-s3", cx);
        wait_until(cx, "the edited answer", |_| answers(&server, "req-s3").len() == 1);
        stop(cx);
    }

    /// What cac withdrew on its own can be reopened; what an agent withdrew, not.
    #[gpui_kit::test]
    fn what_cac_withdrew_on_its_own_can_be_reopened(cx: &mut TestAppContext) {
        let gone = |code: &str, reason: &str| {
            let mut value = resolved(code);
            value["status"] = json!("withdrawn");
            value["answer"] = json!(null);
            value["withdrawReason"] = json!(reason);
            value
        };
        let server = live_server(&Arc::new(Mutex::new(Vec::new())), &Arc::new(Mutex::new(vec![gone("req-x1", "task_done"), gone("req-x2", "replaced")])));
        server.mount(Mock::given(method("POST")).and(path("/api/v1/requests/req-x1/reopen")).respond_with(ok(approve("req-x1", "back"))));
        let window = open_sized(&server, 2400., cx);
        wait_until(cx, "the panel", |cx| on_screen(window, "panel-requests", cx));
        click(window, "panel-requests", cx);
        wait_until(cx, "«Resueltos»", |cx| on_screen(window, "requests-resolved", cx));
        click(window, "requests-resolved", cx);
        wait_until(cx, "the outcomes", |cx| on_screen(window, "request-outcome-req-x2", cx));
        assert!(!on_screen(window, "request-reopen-req-x2", cx));
        click(window, "request-reopen-req-x1", cx);
        wait_until(cx, "it is asked to reopen", |_| server.hits("/api/v1/requests/req-x1/reopen") == 1);
        wait_until(cx, "it leaves «Resueltos»", |cx| !on_screen(window, "request-reopen-req-x1", cx));
        stop(cx);
    }

    /// A doubtful request is settled by its recipient: withdrawn as already
    /// done, or kept, which drops the doubt.
    ///
    /// Breakages caught: a button that calls the other route; a withdrawal
    /// without its reason; the mark staying after «Sigue haciendo falta».
    #[gpui_kit::test]
    fn a_doubtful_request_is_withdrawn_or_kept(cx: &mut TestAppContext) {
        let doubtful = |code: &str| {
            let mut value = approve(code, "one");
            value["doubt"] = json!("task_done");
            value
        };
        let (server, _) = one_of(vec![doubtful("req-d1"), doubtful("req-d2")]);
        let mut gone = approve("req-d1", "one");
        gone["status"] = json!("withdrawn");
        gone["withdrawReason"] = json!("already_done");
        server.mount(Mock::given(method("POST")).and(path("/api/v1/requests/req-d1/withdraw")).respond_with(ok(gone)));
        server.mount(Mock::given(method("POST")).and(path("/api/v1/requests/req-d2/keep")).respond_with(ok(approve("req-d2", "one"))));
        let window = open_sized(&server, 2400., cx);
        show_list(window, "req-d1", cx);
        click(window, "request-unneeded-req-d1", cx);
        wait_until(cx, "it leaves the open ones", |cx| !on_screen(window, "request-unneeded-req-d1", cx));
        let sent: Vec<Value> = server.requests().iter().filter(|request| request.url.path() == "/api/v1/requests/req-d1/withdraw").map(|request| serde_json::from_slice(&request.body).unwrap()).collect();
        assert_eq!(sent, [json!({ "reason": "already_done" })]);
        click(window, "request-needed-req-d2", cx);
        wait_until(cx, "the mark goes", |cx| !on_screen(window, "request-doubt-req-d2", cx));
        assert!(on_screen(window, "request-approve-req-d2", cx), "kept, still to be answered");
        assert_eq!(server.hits("/api/v1/requests/req-d2/keep"), 1);
        stop(cx);
    }

    /// The app against a real backend: it lists what a personal token asked,
    /// shows the card, declines the command and reads it back. Ignored in a
    /// normal run: `scripts/real-backend-pass.sh` sets the server up.
    #[gpui_kit::test]
    #[ignore = "needs a real backend: scripts/real-backend-pass.sh"]
    fn against_a_real_server_a_run_is_listed_seen_and_declined(cx: &mut TestAppContext) {
        let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set: run scripts/real-backend-pass.sh"));
        let (url, password, run, chat) = (var("CAC_REAL_URL"), var("CAC_REAL_PASSWORD"), var("CAC_REAL_RUN"), var("CAC_REAL_CHAT"));
        crate::testing::install_at(url, cx, |_| {});
        // Signed in before the window opens, as `main.rs` does.
        cx.executor().allow_parking();
        let signed_in = cx.update(|cx| Backend::ask(cx, move |core| async move { core.login("ana", &password).await }));
        signed_in.blocking_recv().expect("login ran").expect("the real server lets Ana in");
        cx.run_until_parked();
        let window = cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds { origin: Point::default(), size: size(px(1200.), px(2400.)) })),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(window, cx))).expect("open test window").0
        });
        let id = |name: &str| format!("request-{name}-{run}");
        wait_until(cx, "the panel", |cx| on_screen(window, "panel-requests-count", cx));
        click(window, "panel-requests", cx);
        // The list: the command and the question are open; the third was answered.
        wait_until(cx, "the run request", |cx| on_screen(window, &format!("request-{run}"), cx));
        assert!(!on_screen(window, &format!("request-{chat}"), cx));
        assert_eq!(select_and_copy(window, &id("summary"), cx).as_deref(), Some("Run the restore drill on the copy"));
        assert!(on_screen(window, &id("output"), cx) && on_screen(window, &id("done"), cx));
        assert!(!on_screen(window, &id("decline-unsupported"), cx), "this server says it can store a decline");

        click(window, &id("decline"), cx);
        type_in(window, &id("decline-reason"), "not this week", cx);
        click(window, &id("send-decline"), cx);
        wait_until(cx, "it leaves the open ones", |cx| !on_screen(window, &id("send-decline"), cx));
        assert!(!on_screen(window, &id("problem"), cx));

        wait_until(cx, "«Resueltos»", |cx| on_screen(window, "requests-resolved", cx));
        click(window, "requests-resolved", cx);
        wait_until(cx, "the outcomes", |cx| on_screen(window, &id("outcome"), cx) && on_screen(window, &format!("request-outcome-{chat}"), cx));
        assert_eq!(select_and_copy(window, &id("outcome"), cx).as_deref(), Some("No se va a correr: not this week"));
        assert!(!on_screen(window, &id("outcome-note"), cx));
        let by = select_and_copy(window, &format!("request-outcome-by-{chat}"), cx).unwrap_or_default();
        assert!(by.ends_with("· registrado por chat, sesión e2e5e551"), "{by}");
        stop(cx);
    }
}
