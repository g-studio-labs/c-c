//! Lo que se hace con un mensaje: responder, reaccionar, y con lo propio,
//! corregirlo y retirarlo.
//!
//! Qué se puede hacer con cada uno, lo que se manda y la pregunta de
//! retirar los decide el core (`ThreadLine::can_edit`, `Chat::edit`,
//! `Chat::withdraw`, `Chat::react`, `Chat::withdraw_question`). Aquí queda
//! cómo se pinta: la barra de acciones en la esquina del mensaje al pasar
//! por él, el selector de reacciones, y la caja de corregir en su sitio.
//!
//! Al corregir, las menciones y los adjuntos de este servidor salen como
//! fichas, igual que en la caja de escribir (`cac_core::edit_pieces`): quien
//! no escribe markdown no ve `[@ana](cac:user/…)` ni puede romperlo.
//!
//! El botón «más» lleva lo que se hace con lo hablado: una tarea, o un
//! párrafo en la documentación de la lista (`Chat::task_from_message`,
//! `Chat::save_message_to_docs`). Son dos entradas, no una por lista: cada
//! una abre un selector con búsqueda (`MoveTo`), como `MessageToDoc` en
//! Tauri, y el menú no crece con las listas del espacio. Guardar en
//! Decisiones queda fuera: la nativa aún no tiene el formulario de una.

use cac_core::message_to::{pick_targets, PagePick, DOC_TABS_FOR_MESSAGES};
use cac_core::{Conversation, Destination, ThreadLine, REACTION_EMOJIS};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState, MoveDown, MoveUp, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme, Icon, Selectable as _, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::chat::ChatView;
use crate::composer::inline_token;
use crate::lang::{error_text, locale, tr};
use crate::theme::Leading as _;

/// Un mensaje que se está corrigiendo.
pub struct Editing {
    pub(crate) id: String,
    field: Entity<TextareaState>,
    /// Lo que salió mal al guardar.
    problem: Option<String>,
}

/// Cuántas listas se recuerdan para ponerlas arriba del selector.
const RECENT_LISTS: usize = 5;

/// Qué se hace con el mensaje al elegir lista.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MoveKind {
    Task,
    Docs,
    Decision,
}

/// El selector abierto de un mensaje: elegir la lista (con búsqueda) y, para
/// la documentación, después la pestaña.
pub struct MoveTo {
    message: String,
    kind: MoveKind,
    /// La lista ya elegida, si toca elegir pestaña.
    pub(crate) list: Option<String>,
    /// Las páginas de la documentación de esa lista, que llegan después de
    /// elegirla: van debajo de las pestañas.
    pub(crate) pages: Vec<PagePick>,
    pub(crate) search: Entity<InputState>,
    /// El foco del selector entero: con él, Esc, Enter y las flechas llegan
    /// también en el paso de pestañas, donde ya no hay campo de búsqueda.
    pub(crate) focus: FocusHandle,
    /// La fila resaltada (la que elige Enter), entre las que se ven.
    pub(crate) highlight: usize,
    /// Lo que se desliza en el paso de listas, para llevar a la vista la resaltada.
    pub(crate) scroll: ScrollHandle,
    _on_search: Subscription,
}

/// Las filas del menú «más»: fijas, con las listas que haya.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MoreEntry {
    CreateTask,
    SaveToDocs,
    SaveAsDecision,
    Nothing,
}

pub(crate) fn more_entries(targets: &[Destination]) -> Vec<MoreEntry> {
    if targets.is_empty() {
        vec![MoreEntry::Nothing]
    } else {
        vec![MoreEntry::CreateTask, MoreEntry::SaveToDocs, MoreEntry::SaveAsDecision]
    }
}

/// Lo que contestó la pregunta de si el cliente ve la tarea. Sólo «Visible
/// para él» (el primer botón) la hace pública: «Interno» y cerrar el diálogo
/// sin contestar (`Err`) la dejan interna.
pub(crate) fn answered_internal<E>(answer: Result<usize, E>) -> bool {
    !matches!(answer, Ok(0))
}

/// Una ficha donde está el cursor, sin el espacio de más que pone la caja de
/// escribir: aquí lo que sigue ya está en el cuerpo.
fn put_edit_token(field: &mut TextareaState, token: gpui_kit::component::input::InlineToken, window: &mut Window, cx: &mut Context<TextareaState>) {
    if field.replace_with_token(token.clone(), window, cx) == Err(gpui_kit::component::input::InlineTokenError::CompositionActive) {
        field.unmark_text(window, cx);
        let _ = field.replace_with_token(token, window, cx);
    }
}

impl ChatView {
    fn conversation(&self) -> Option<Conversation> {
        self.composer_conversation()
    }

    /// Abre la caja de corregir en el sitio del mensaje, con su texto.
    fn start_edit(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(body) = self.messages.iter().find(|message| message.id == id).map(|message| message.body.clone()) else { return };
        let pieces = cac_core::edit_pieces(&body, Backend::core(cx).base_url());
        let field = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 12));
        field.update(cx, |field, cx| {
            field.set_value("", window, cx);
            for piece in pieces {
                match piece {
                    cac_core::EditPiece::Text(text) => field.replace(&text, window, cx),
                    cac_core::EditPiece::Mention(token) => put_edit_token(field, inline_token(token, "user"), window, cx),
                    cac_core::EditPiece::File(token) => put_edit_token(field, inline_token(token, "file"), window, cx),
                }
            }
            field.focus(window, cx);
        });
        self.picking = None;
        self.editing = Some(Editing { id, field, problem: None });
        cx.notify();
    }

    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.editing.take().is_none() {
            return false;
        }
        self.composer.field.update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
        true
    }

    /// Guarda la corrección. Si sale bien se cierra la caja; si no, lo
    /// escrito se queda y se dice por qué.
    fn save_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(editing), Some(conversation)) = (self.editing.as_ref(), self.conversation()) else { return };
        let (id, body) = (editing.id.clone(), editing.field.read(cx).value().to_string());
        let answer = Backend::ask(cx, move |core| async move { core.chat().edit(conversation, id, body).await });
        let edited = editing.id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update_in(cx, |this, window, cx| {
                if this.editing.as_ref().map(|editing| editing.id.as_str()) != Some(edited.as_str()) {
                    return;
                }
                match result {
                    Ok(()) => {
                        this.cancel_edit(window, cx);
                    }
                    Err(error) => {
                        let said = error_text(cx, &error, "common:misc.errSave");
                        if let Some(editing) = this.editing.as_mut() {
                            editing.problem = Some(said);
                        }
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Crea una tarea con el mensaje. En la lista de un cliente se pregunta
    /// antes si la ve él: saltarse la pregunta «porque es el chat» es el
    /// único camino que filtraría lo interno. Si es de cliente lo dice el
    /// core, no quien llama: el menú no tiene cómo equivocarse.
    pub(crate) fn task_from_message(&mut self, id: String, list_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conversation) = self.conversation() else { return };
        let locale = locale(cx);
        let chat = Backend::core(cx).chat();
        let client = chat.work_targets(&conversation).iter().any(|target| target.list_id == list_id && target.client);
        let asked = client.then(|| {
            let question = chat.client_sees_question(locale);
            window.prompt(PromptLevel::Info, &question.title, Some(&question.body), &[question.confirm.as_str(), question.cancel.as_str()], cx)
        });
        cx.spawn_in(window, async move |this, cx| {
            let internal = match asked {
                Some(answer) => answered_internal(answer.await),
                None => false,
            };
            let Ok(done) = cx.update(|_, cx| Backend::ask(cx, move |core| async move { core.chat().task_from_message(conversation, id, list_id, internal, locale).await })) else { return };
            let Ok(result) = done.await else { return };
            this.update(cx, |this, cx| {
                let said = match result {
                    Ok(()) => tr(cx, "chat:taskCreated"),
                    Err(error) => error_text(cx, &error, "work:board.errCreate"),
                };
                this.say(said, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Guarda el mensaje, citado, en una pestaña de la documentación de la lista.
    fn save_to_docs(&mut self, id: String, list_id: String, tab: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conversation) = self.conversation() else { return };
        let locale = locale(cx);
        let done = Backend::ask(cx, move |core| async move { core.chat().save_message_to_docs(conversation, id, list_id, tab.to_string(), locale).await });
        self.say_saved(done, window, cx);
    }

    fn save_to_page(&mut self, id: String, list_id: String, page_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conversation) = self.conversation() else { return };
        let locale = locale(cx);
        let done = Backend::ask(cx, move |core| async move { core.chat().save_message_to_page(conversation, id, list_id, page_id, locale).await });
        self.say_saved(done, window, cx);
    }

    fn say_saved(&mut self, done: tokio::sync::oneshot::Receiver<Result<(), cac_core::ApiError>>, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = done.await else { return };
            this.update(cx, |this, cx| {
                let said = match result {
                    Ok(()) => tr(cx, "work:docs.savedToDoc"),
                    Err(error) => error_text(cx, &error, "work:docs.errSave"),
                };
                this.say(said, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Abre el formulario de la decisión con el mensaje como procedencia.
    pub(crate) fn decision_from_message(&mut self, message: String, list_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conversation) = self.conversation() else { return };
        let target = crate::decision_form::DecisionTarget::Message { conversation, message_id: message, list_id };
        let form = cx.new(|cx| crate::decision_form::DecisionForm::new(target, window, cx));
        let closed = cx.subscribe_in(&form, window, |this, _, event: &crate::decision_form::DecisionClosed, window, cx| {
            this.decision = None;
            this.composer.field.update(cx, |field, cx| field.focus(window, cx));
            if matches!(event, crate::decision_form::DecisionClosed::Saved) {
                let said = tr(cx, "work:decisions.saved");
                this.say(said, cx);
            }
            cx.notify();
        });
        self.decision = Some((form, closed));
        cx.notify();
    }

    /// Abre el selector de lista para pasar un mensaje a tarea o a la
    /// documentación. Con una sola lista no hay nada que elegir: la tarea se
    /// crea ya y la documentación pasa directa a la pestaña.
    pub(crate) fn open_move(&mut self, message: String, kind: MoveKind, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conversation) = self.conversation() else { return };
        let targets = Backend::core(cx).chat().work_targets(&conversation);
        let only = match targets.as_slice() {
            [] => return,
            [only] => Some(only.list_id.clone()),
            _ => None,
        };
        if let (Some(list_id), MoveKind::Task) = (&only, kind) {
            self.remember_list(list_id);
            self.task_from_message(message, list_id.clone(), window, cx);
            return;
        }
        if let (Some(list_id), MoveKind::Decision) = (&only, kind) {
            self.remember_list(list_id);
            self.decision_from_message(message, list_id.clone(), window, cx);
            return;
        }
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr(cx, "chat:searchLists")));
        let on_search = cx.subscribe_in(&search, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                if let Some(moving) = this.moving.as_mut() {
                    moving.highlight = 0;
                    moving.scroll.scroll_to_item(0);
                }
                cx.notify();
            }
        });
        let focus = cx.focus_handle();
        if only.is_none() {
            search.update(cx, |search, cx| search.focus(window, cx));
        } else {
            window.focus(&focus, cx);
        }
        self.picking = None;
        let preset = only.clone().filter(|_| kind == MoveKind::Docs);
        self.moving = Some(MoveTo { message, kind, list: only, pages: Vec::new(), search, focus, highlight: 0, scroll: ScrollHandle::new(), _on_search: on_search });
        if let Some(list_id) = preset {
            self.load_doc_pages(list_id, cx);
        }
        cx.notify();
    }

    /// Cierra el selector y devuelve el foco a la caja del mensaje, como
    /// `cancel_edit`: sin eso el teclado queda sin dueño.
    pub(crate) fn close_move(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let closed = self.moving.take().is_some();
        if closed {
            self.composer.field.update(cx, |field, cx| field.focus(window, cx));
            cx.notify();
        }
        closed
    }

    fn remember_list(&mut self, list_id: &str) {
        self.recent_lists.retain(|id| id != list_id);
        self.recent_lists.insert(0, list_id.to_string());
        self.recent_lists.truncate(RECENT_LISTS);
    }

    pub(crate) fn choose_move_list(&mut self, list_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(moving) = self.moving.as_mut() else { return };
        match moving.kind {
            MoveKind::Docs => {
                moving.list = Some(list_id.clone());
                moving.pages.clear();
                moving.highlight = 0;
                window.focus(&moving.focus, cx);
                self.load_doc_pages(list_id, cx);
                cx.notify();
            }
            MoveKind::Task | MoveKind::Decision => {
                let (message, kind) = (moving.message.clone(), moving.kind);
                self.moving = None;
                self.composer.field.update(cx, |field, cx| field.focus(window, cx));
                self.remember_list(&list_id);
                if kind == MoveKind::Task {
                    self.task_from_message(message, list_id, window, cx);
                } else {
                    self.decision_from_message(message, list_id, window, cx);
                }
            }
        }
    }

    /// Trae las páginas de la lista elegida; si mientras tanto se eligió
    /// otra, o se cerró el selector, la respuesta no es de nadie.
    fn load_doc_pages(&mut self, list_id: String, cx: &mut Context<Self>) {
        let Some(conversation) = self.conversation() else { return };
        let locale = locale(cx);
        let asked = list_id.clone();
        let answer = Backend::ask(cx, move |core| async move { core.chat().doc_pages_of(&conversation, &asked, locale).await });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(pages)) = answer.await else { return };
            this.update(cx, |this, cx| {
                if let Some(moving) = this.moving.as_mut().filter(|moving| moving.list.as_deref() == Some(list_id.as_str())) {
                    moving.pages = pages;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn choose_move_page(&mut self, page_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some((message, Some(list_id))) = self.moving.as_ref().map(|moving| (moving.message.clone(), moving.list.clone())) else { return };
        self.moving = None;
        self.composer.field.update(cx, |field, cx| field.focus(window, cx));
        self.remember_list(&list_id);
        self.save_to_page(message, list_id, page_id, window, cx);
    }

    pub(crate) fn choose_move_tab(&mut self, tab: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((message, Some(list_id))) = self.moving.as_ref().map(|moving| (moving.message.clone(), moving.list.clone())) else { return };
        self.moving = None;
        self.composer.field.update(cx, |field, cx| field.focus(window, cx));
        self.remember_list(&list_id);
        self.save_to_docs(message, list_id, tab, window, cx);
    }

    /// Las listas que enseña el paso de listas, con lo escrito.
    fn shown_lists(&self, cx: &mut Context<Self>) -> Vec<Destination> {
        let (Some(moving), Some(conversation)) = (self.moving.as_ref(), self.conversation()) else { return Vec::new() };
        let targets = Backend::core(cx).chat().work_targets(&conversation);
        pick_targets(&targets, &self.recent_lists, moving.search.read(cx).value().as_ref())
    }

    /// Mueve el resaltado, sin salirse de las filas que hay. Dice si el
    /// selector estaba abierto, para que quien llama deje de propagar la tecla.
    pub(crate) fn move_highlight(&mut self, by: isize, cx: &mut Context<Self>) -> bool {
        let Some(moving) = self.moving.as_ref() else { return false };
        let rows = if moving.list.is_some() { DOC_TABS_FOR_MESSAGES.len() + moving.pages.len() } else { self.shown_lists(cx).len() };
        let moving = self.moving.as_mut().expect("abierto");
        moving.highlight = (moving.highlight as isize + by).clamp(0, rows.saturating_sub(1) as isize) as usize;
        moving.scroll.scroll_to_item(moving.highlight);
        cx.notify();
        true
    }

    /// Elige la fila resaltada: la primera que casa, si no se movió.
    pub(crate) fn choose_highlighted(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(moving) = self.moving.as_ref() else { return false };
        let highlight = moving.highlight;
        if moving.list.is_some() {
            if let Some(tab) = DOC_TABS_FOR_MESSAGES.get(highlight) {
                self.choose_move_tab(tab, window, cx);
            } else if let Some(page) = highlight.checked_sub(DOC_TABS_FOR_MESSAGES.len()).and_then(|at| moving.pages.get(at)).map(|page| page.id.clone()) {
                self.choose_move_page(page, window, cx);
            }
        } else if let Some(target) = self.shown_lists(cx).get(highlight).cloned() {
            self.choose_move_list(target.list_id, window, cx);
        }
        true
    }

    fn refocus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(moving) = self.moving.as_ref().filter(|moving| moving.list.is_none()) {
            moving.search.update(cx, |search, cx| search.focus(window, cx));
        }
    }

    /// Vuelve de las pestañas a las listas.
    fn back_to_lists(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(moving) = self.moving.as_mut() else { return };
        moving.list = None;
        moving.highlight = 0;
        moving.search.update(cx, |search, cx| search.focus(window, cx));
        moving.scroll.scroll_to_item(0);
        cx.notify();
    }

    /// El selector, flotando arriba a la derecha del hilo.
    pub(crate) fn render_move(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let moving = self.moving.as_ref()?;
        let conversation = self.conversation()?;
        let targets = Backend::core(cx).chat().work_targets(&conversation);
        let theme = cx.theme();
        let (border, popover, muted, soft) = (theme.border, theme.popover, theme.muted_foreground, theme.muted);
        let several = targets.len() > 1;
        let title = tr(cx, if moving.list.is_some() { "chat:pickTab" } else { "chat:pickList" });
        let head = div()
            .flex()
            .items_center()
            .gap_1()
            .px_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .leading_xs()
                    .text_color(muted)
                    .child(title),
            )
            .when(moving.list.is_some() && several, |this| {
                this.child(
                    Button::new("move-back")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Lucide::ChevronLeft).size_4())
                        .tooltip(tr(cx, "chat:backToLists"))
                        .on_click(cx.listener(|this, _, window, cx| this.back_to_lists(window, cx))),
                )
            })
            .child(Button::new("move-close").ghost().xsmall().icon(Icon::new(Lucide::X).size_4()).tooltip(tr(cx, "chat:cancel")).on_click(cx.listener(|this, _, window, cx| {
                this.close_move(window, cx);
            })));

        let body = if moving.list.is_some() {
            let rows = DOC_TABS_FOR_MESSAGES.iter().enumerate().map(|(index, tab)| {
                let (tab, label) = (*tab, tr(cx, &format!("work:docs.{tab}")));
                div()
                    .id(SharedString::from(format!("move-tab-{tab}")))
                    .w_full()
                    .rounded(px(8.))
                    .px_2()
                    .py_1p5()
                    .leading_sm()
                    .cursor_pointer()
                    .when(index == moving.highlight, |this| this.bg(soft))
                    .hover(move |style| style.bg(soft.opacity(0.4)))
                    .aria_label(label.clone())
                    .child(label)
                    .on_click(cx.listener(move |this, _, window, cx| this.choose_move_tab(tab, window, cx)))
                    .test_support()
                    .into_any_element()
            });
            let tabs = DOC_TABS_FOR_MESSAGES.len();
            let pages = moving.pages.iter().enumerate().map(|(at, page)| {
                let (id, label) = (page.id.clone(), page.title.clone());
                div()
                    .id(SharedString::from(format!("move-page-{at}")))
                    .w_full()
                    .rounded(px(8.))
                    .px_2()
                    .py_1p5()
                    .leading_sm()
                    .truncate()
                    .cursor_pointer()
                    .when(tabs + at == moving.highlight, |this| this.bg(soft))
                    .hover(move |style| style.bg(soft.opacity(0.4)))
                    .aria_label(label.clone())
                    .child(label)
                    .on_click(cx.listener(move |this, _, window, cx| this.choose_move_page(id.clone(), window, cx)))
                    .test_support()
                    .into_any_element()
            });
            div().id("move-docs").max_h(px(280.)).overflow_y_scroll().track_scroll(&moving.scroll).flex().flex_col().children(rows).children(pages).into_any_element()
        } else {
            let query = moving.search.read(cx).value().to_string();
            let shown = pick_targets(&targets, &self.recent_lists, &query);
            let none = tr(cx, "chat:noListMatches");
            let rows: Vec<AnyElement> = shown
                .into_iter()
                .enumerate()
                .map(|(index, target)| {
                    let list_id = target.list_id.clone();
                    div()
                        .id(SharedString::from(format!("move-list-{index}")))
                        .w_full()
                        .rounded(px(8.))
                        .px_2()
                        .py_1p5()
                        .leading_sm()
                        .cursor_pointer()
                        .when(index == moving.highlight, |this| this.bg(soft))
                        .hover(move |style| style.bg(soft.opacity(0.4)))
                        .aria_label(target.label.clone())
                        .child(target.label)
                        .on_click(cx.listener(move |this, _, window, cx| this.choose_move_list(list_id.clone(), window, cx)))
                        .test_support()
                        .into_any_element()
                })
                .collect();
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().px_1().text_xs().child(Input::new(&moving.search).id("move-search").appearance(false).cleanable(true).prefix(Icon::new(Lucide::Search).size_3().text_color(muted))))
                .child(if rows.is_empty() {
                    div().id("move-none").px_2().py_1p5().leading_xs().text_color(muted).aria_label(none.clone()).child(none).test_support().into_any_element()
                } else {
                    div().id("move-lists").max_h(px(240.)).overflow_y_scroll().track_scroll(&moving.scroll).flex().flex_col().children(rows).into_any_element()
                })
                .into_any_element()
        };

        Some(
            div()
                .id("move-to")
                .absolute()
                .top_2()
                .right_2()
                .w(px(300.))
                .flex()
                .flex_col()
                .gap_1()
                .p_1()
                .rounded(px(8.))
                .border_1()
                .border_color(border)
                .bg(popover)
                .shadow_md()
                .track_focus(&moving.focus)
                .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                    if this.close_move(window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .capture_action(cx.listener(|this, _: &Enter, window, cx| {
                    if this.choose_highlighted(window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                    if this.move_highlight(1, cx) {
                        cx.stop_propagation();
                    }
                }))
                .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                    if this.move_highlight(-1, cx) {
                        cx.stop_propagation();
                    }
                }))
                // Sin campo de búsqueda (el paso de pestañas) las teclas no
                // son acciones del campo, y llegan como teclas.
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    // Decide el foco, no el paso: con el foco en el campo (paso de
                    // listas) las teclas son acciones del campo; con el foco en el
                    // propio selector (pestañas, o un clic que se lo llevó) llegan
                    // como teclas.
                    if !this.moving.as_ref().is_some_and(|moving| moving.focus.is_focused(window)) {
                        return;
                    }
                    match event.keystroke.key.as_str() {
                        "escape" => {
                            this.close_move(window, cx);
                        }
                        "enter" => {
                            this.choose_highlighted(window, cx);
                        }
                        "down" => {
                            this.move_highlight(1, cx);
                        }
                        "up" => {
                            this.move_highlight(-1, cx);
                        }
                        _ => return,
                    }
                    cx.stop_propagation();
                }))
                .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                    this.close_move(window, cx);
                }))
                // Un clic dentro, fuera del campo (el título, un margen), le
                // quita el foco al campo por `track_focus`: en el paso de
                // listas se le devuelve, o el teclado queda muerto. Con
                // cualquier botón, y también si se suelta fuera.
                .on_mouse_up(MouseButton::Left, cx.listener(|this, _, window, cx| this.refocus_search(window, cx)))
                .on_mouse_up(MouseButton::Right, cx.listener(|this, _, window, cx| this.refocus_search(window, cx)))
                .on_mouse_up(MouseButton::Middle, cx.listener(|this, _, window, cx| this.refocus_search(window, cx)))
                .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, window, cx| this.refocus_search(window, cx)))
                .on_mouse_up_out(MouseButton::Right, cx.listener(|this, _, window, cx| this.refocus_search(window, cx)))
                .on_mouse_up_out(MouseButton::Middle, cx.listener(|this, _, window, cx| this.refocus_search(window, cx)))
                .child(head)
                .child(body)
                .test_support()
                .into_any_element(),
        )
    }

    /// El botón «más» de un mensaje de un canal: dos entradas, una tarea o un
    /// párrafo de documentación, que abren el selector de lista. Sin ninguna
    /// lista, dice por qué no hay nada que hacer.
    fn render_more(&self, id: &str, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let conversation = self.conversation().filter(|conversation| matches!(conversation, Conversation::Channel { .. }))?;
        let targets = Backend::core(cx).chat().work_targets(&conversation);
        let (create, save, decide, nothing) = (tr(cx, "chat:createTaskPick"), tr(cx, "chat:saveToDocsPick"), tr(cx, "chat:saveAsDecisionPick"), tr(cx, "chat:noListInChannel"));
        let view = cx.entity().downgrade();
        let message = id.to_string();
        Some(
            Button::new(SharedString::from(format!("thread-more-{id}")))
                .ghost()
                .xsmall()
                .icon(Icon::new(Lucide::Ellipsis).size_4())
                .tooltip(tr(cx, "chat:moreActions"))
                .dropdown_menu(move |mut menu, _, _| {
                    for entry in more_entries(&targets) {
                        let (label, kind) = match entry {
                            MoreEntry::Nothing => {
                                menu = menu.label(nothing.clone());
                                continue;
                            }
                            MoreEntry::CreateTask => (create.clone(), MoveKind::Task),
                            MoreEntry::SaveToDocs => (save.clone(), MoveKind::Docs),
                            MoreEntry::SaveAsDecision => (decide.clone(), MoveKind::Decision),
                        };
                        let (view, message) = (view.clone(), message.clone());
                        menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                            let message = message.clone();
                            let _ = view.update(cx, |this, cx| this.open_move(message, kind, window, cx));
                        }));
                    }
                    menu
                }),
        )
    }

    /// Retira un mensaje propio, preguntando antes: siempre.
    fn ask_withdraw(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conversation) = self.conversation() else { return };
        let question = Backend::core(cx).chat().withdraw_question(&conversation, locale(cx));
        let answer = window.prompt(PromptLevel::Warning, &question.title, Some(&question.body), &[question.confirm.as_str(), question.cancel.as_str()], cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let Ok(done) = cx.update(|_, cx| Backend::ask(cx, move |core| async move { core.chat().withdraw(conversation, id).await })) else { return };
            let Ok(Err(error)) = done.await else { return };
            this.update(cx, |this, cx| {
                let said = error_text(cx, &error, "common:misc.errSave");
                this.say(said, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Pone o quita la reacción de quien mira. Se ve en el acto (lo hace el
    /// core); si el servidor dice que no, se dice.
    pub(crate) fn react(&mut self, id: String, emoji: String, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conversation) = self.conversation() else { return };
        self.picking = None;
        let answer = Backend::ask(cx, move |core| async move { core.chat().react(conversation, id, emoji, on).await });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Err(_)) = answer.await else { return };
            this.update(cx, |this, cx| {
                let said = tr(cx, "chat:reactFailed");
                this.say(said, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Lo que la burbuja deja libre a su derecha para la barra de acciones:
    /// tres botones (responder, reaccionar, más) o cinco si el mensaje es propio.
    pub(crate) fn actions_gutter(line: &ThreadLine, can_write: bool) -> Pixels {
        match (line.system, can_write, line.can_edit) {
            (_, false, _) => px(28.),
            // Sólo la carita: en una línea de cac no se responde ni se corrige.
            (true, true, _) => px(36.),
            (false, true, false) => px(100.),
            (false, true, true) => px(152.),
        }
    }

    /// La barra de acciones de un mensaje, en su esquina: se ve al pasar
    /// por él, o mientras se elige una reacción. En una línea de cac sólo está
    /// la carita; quien no puede escribir no tiene barra.
    pub(crate) fn render_actions(&self, line: &ThreadLine, group: SharedString, can_write: bool, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !can_write {
            return None;
        }
        let id = line.id.clone();
        let picking = self.picking.as_deref() == Some(id.as_str());
        let (popover, border) = (cx.theme().popover, cx.theme().border);
        let (replied, reacted, edited, withdrawn) = (line.clone(), id.clone(), id.clone(), id.clone());
        Some(
            div()
                // Dentro de la burbuja, arriba a la derecha (como en Tauri):
                // sobre el borde de arriba caía en el hueco entre dos
                // mensajes y no se sabía de cuál era. La burbuja reserva a su
                // derecha lo que ocupa (`actions_gutter`) para no tapar el
                // texto de un mensaje corto.
                .absolute()
                .top_1()
                .right_1()
                .flex()
                .gap_0p5()
                .rounded_md()
                .border_1()
                .border_color(border)
                .bg(popover)
                .shadow_sm()
                .map(|this| if picking { this.opacity(1.) } else { this.opacity(0.).group_hover(group, |style| style.opacity(1.)) })
                .when(!line.system, |this| {
                    this.child(
                        Button::new(SharedString::from(format!("thread-reply-{id}")))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(Lucide::CornerUpLeft).size_4())
                            .tooltip(tr(cx, "chat:reply"))
                            .on_click(cx.listener(move |this, _, window, cx| this.reply_to(&replied, window, cx))),
                    )
                })
                .child(
                    Button::new(SharedString::from(format!("thread-react-{id}")))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Lucide::HeartPlus).size_4())
                        .tooltip(tr(cx, "chat:react"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.picking = if this.picking.as_deref() == Some(reacted.as_str()) { None } else { Some(reacted.clone()) };
                            cx.notify();
                        })),
                )
                .when(!line.system, |this| this.children(self.render_more(&id, cx)))
                .when(line.can_edit, |this| {
                    this.child(
                        Button::new(SharedString::from(format!("thread-edit-{id}")))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(Lucide::Pencil).size_4())
                            .tooltip(tr(cx, "chat:edit"))
                            .on_click(cx.listener(move |this, _, window, cx| this.start_edit(edited.clone(), window, cx))),
                    )
                    .child(
                        Button::new(SharedString::from(format!("thread-withdraw-{id}")))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(Lucide::Trash).size_4())
                            .tooltip(tr(cx, "chat:withdraw"))
                            .on_click(cx.listener(move |this, _, window, cx| this.ask_withdraw(withdrawn.clone(), window, cx))),
                    )
                }),
        )
    }

    /// Las ocho reacciones del juego, para elegir una, bajo el mensaje.
    pub(crate) fn render_picker(&self, line: &ThreadLine, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if self.picking.as_deref() != Some(line.id.as_str()) {
            return None;
        }
        let theme = cx.theme();
        let (border, popover) = (theme.border, theme.popover);
        Some(
            div()
                .id(SharedString::from(format!("thread-picker-{}", line.id)))
                .mt_1()
                // Del ancho de sus ocho, del lado del mensaje.
                .map(|this| if line.mine { this.self_end() } else { this.self_start() })
                .flex()
                .gap_0p5()
                .p_1()
                .rounded_full()
                .border_1()
                .border_color(border)
                .bg(popover)
                .shadow_md()
                .children(REACTION_EMOJIS.iter().enumerate().map(|(index, emoji)| {
                    let mine = line.reactions.iter().any(|reaction| reaction.emoji == *emoji && reaction.mine);
                    let (id, emoji) = (line.id.clone(), emoji.to_string());
                    Button::new(SharedString::from(format!("thread-pick-{}-{index}", line.id)))
                        .ghost()
                        .small()
                        .child(crate::assets::emoji(&emoji, px(20.)))
                        .selected(mine)
                        .on_click(cx.listener(move |this, _, window, cx| this.react(id.clone(), emoji.clone(), !mine, window, cx)))
                }))
                .test_support(),
        )
    }

    /// La caja de corregir, en el sitio del texto del mensaje que se
    /// corrige: Enter guarda, Mayús+Enter salta de línea, Escape deja como
    /// estaba.
    pub(crate) fn render_editor(&self, line: &ThreadLine, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editing = self.editing.as_ref().filter(|editing| editing.id == line.id)?;
        let theme = cx.theme();
        let (border, danger) = (theme.border, theme.danger);
        Some(
            div()
                .id(SharedString::from(format!("thread-editing-{}", line.id)))
                .w(px(480.))
                .max_w_full()
                .flex()
                .flex_col()
                .gap_1()
                .capture_action(cx.listener(|this, enter: &Enter, window, cx| {
                    if !enter.shift && !enter.secondary {
                        cx.stop_propagation();
                        this.save_edit(window, cx);
                    }
                }))
                .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                    if this.cancel_edit(window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .child(div().rounded(px(8.)).border_1().border_color(border).bg(crate::theme::field_background(cx)).on_key_down({
                    let field = editing.field.clone();
                    move |event: &KeyDownEvent, window, cx| crate::editor::format_shortcut(&field, event, window, cx)
                }).child(crate::editor::format_bar("thread-edit-format", &editing.field, cx).border_b_1().border_color(border)).px_1().child(Textarea::new(&editing.field).appearance(false)))
                .children(editing.problem.clone().map(|said| div().id("thread-edit-failed").leading_xs().text_color(danger).aria_label(said.clone()).child(said).test_support()))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(Button::new("thread-edit-cancel").ghost().xsmall().label(tr(cx, "chat:cancel")).on_click(cx.listener(|this, _, window, cx| {
                            this.cancel_edit(window, cx);
                        })))
                        .child(Button::new("thread-edit-save").primary().xsmall().label(tr(cx, "chat:save")).on_click(cx.listener(|this, _, window, cx| this.save_edit(window, cx)))),
                )
                .test_support()
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{more_entries, MoreEntry};
    use cac_core::Destination;

    fn lists(count: usize) -> Vec<Destination> {
        (0..count).map(|index| Destination { list_id: format!("l{index}"), label: format!("Espacio / Lista {index}"), client: false }).collect()
    }

    /// Las filas del menú «más» no dependen de cuántas listas tenga el espacio.
    ///
    /// Roturas que atrapa: volver a una fila por lista; una entrada de menos
    /// o de más; dejar un menú vacío cuando no hay listas.
    #[test]
    fn the_more_menu_has_a_fixed_number_of_rows() {
        let two = [MoreEntry::CreateTask, MoreEntry::SaveToDocs, MoreEntry::SaveAsDecision];
        for count in [1, 2, 6, 30] {
            assert_eq!(more_entries(&lists(count)), two, "{count} listas");
        }
        assert_eq!(more_entries(&[]), [MoreEntry::Nothing]);
    }
}
