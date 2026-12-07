//! Peticiones, en las DevTools (`app/src/pages/RequestClient.tsx`): colecciones
//! de peticiones guardadas en el servidor, un editor (método, URL, cabeceras,
//! cuerpo), enviar y ver la respuesta. El árbol y sus reglas son de
//! `cac_core::collections`; mandar la petición, de `cac_ops::http_client`.
//! Se guarda solo, 600 ms después del último cambio, como en la web.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use cac_core::{
    add_node, blank_folder, blank_request, delete_node, duplicate_request, edit_request, format_size, pretty_json, rename_node, sends_body, status_tone, text_with, toggle_folder, collection_rows, ApiError, CollectionMeta, CollectionSaveQueue,
    CollectionNode, KeyValue, RequestEdit, StatusTone, HTTP_METHODS,
};
use cac_ops::http_client::{execute, Header, HttpRequest, HttpResponse};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{error_text, locale, tr};
use crate::theme::Leading as _;

const SAVE_DELAY: Duration = Duration::from_millis(600);

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditorTab {
    Headers,
    Body,
}

struct HeaderRow {
    key: Entity<InputState>,
    value: Entity<InputState>,
    enabled: bool,
}

/// La petición abierta: sus campos viven en entradas, y cada cambio vuelve al
/// árbol (`RequestsView::sync`).
struct Editor {
    collection: String,
    request: String,
    writable: bool,
    method: String,
    name: Entity<InputState>,
    url: Entity<InputState>,
    body: Entity<TextareaState>,
    headers: Vec<HeaderRow>,
    tab: EditorTab,
    _subscriptions: Vec<Subscription>,
}

enum Dialog {
    NewCollection(Entity<InputState>),
    Rename { collection: String, node: Option<String>, input: Entity<InputState> },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SaveState {
    Idle,
    Saving,
    Saved,
    Failed,
}

pub struct RequestsView {
    collections: Vec<CollectionMeta>,
    loaded: bool,
    loading: bool,
    error: Option<String>,
    trees: HashMap<String, Vec<CollectionNode>>,
    tree_errors: HashMap<String, String>,
    expanded: HashSet<String>,
    editor: Option<Editor>,
    saves: CollectionSaveQueue,
    save_task: Option<Task<()>>,
    _release: Subscription,
    save_state: SaveState,
    save_error: Option<String>,
    sending: bool,
    response: Option<Result<HttpResponse, String>>,
    dialog: Option<Dialog>,
    copied: bool,
}

impl RequestsView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut view = RequestsView {
            collections: Vec::new(),
            loaded: false,
            loading: false,
            error: None,
            trees: HashMap::new(),
            tree_errors: HashMap::new(),
            expanded: HashSet::new(),
            editor: None,
            saves: CollectionSaveQueue::default(),
            save_task: None,
            // Cerrar las DevTools antes de los 600 ms no pierde la última
            // edición: lo pendiente se manda al soltar la vista.
            _release: cx.on_release(|view: &mut RequestsView, cx| {
                for id in view.saves.drain_all() {
                    let Some(nodes) = view.trees.get(&id).cloned() else { continue };
                    Backend::run(cx, move |core| async move {
                        let _ = core.save_collection_tree(&id, &nodes).await;
                    });
                }
            }),
            save_state: SaveState::Idle,
            save_error: None,
            sending: false,
            response: None,
            dialog: None,
            copied: false,
        };
        view.reload(cx);
        view
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        self.error = None;
        let answer = Backend::ask(cx, |core| async move { core.list_collections().await });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok(list) => {
                        this.collections = list;
                        this.loaded = true;
                    }
                    Err(error) => this.error = Some(error_text(cx, &error, "common:devtools.requests.loadError")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn collection(&self, id: &str) -> Option<&CollectionMeta> {
        self.collections.iter().find(|collection| collection.id == id)
    }

    fn toggle_collection(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.expanded.remove(&id) {
            self.expanded.insert(id.clone());
            self.load_tree(id, cx);
        }
        cx.notify();
    }

    fn load_tree(&mut self, id: String, cx: &mut Context<Self>) {
        if self.trees.contains_key(&id) {
            return;
        }
        self.tree_errors.remove(&id);
        let asked = id.clone();
        let answer = Backend::ask(cx, move |core| async move { core.load_collection(&asked).await });
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                match result {
                    Ok(detail) => {
                        // Lo que se editó mientras llegaba manda sobre lo leído.
                        this.trees.entry(id.clone()).or_insert(detail.nodes);
                    }
                    Err(error) => {
                        let phrase = error_text(cx, &error, "common:devtools.requests.treeError");
                        this.tree_errors.insert(id, phrase);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ─── Guardar ──────────────────────────────────────────────────────────

    fn schedule_save(&mut self, collection: &str, cx: &mut Context<Self>) {
        self.saves.mark(collection);
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            this.update(cx, |this, cx| this.flush(cx)).ok();
        }));
    }

    fn flush(&mut self, cx: &mut Context<Self>) {
        for id in self.saves.take_ready() {
            let Some(nodes) = self.trees.get(&id).cloned() else {
                self.saves.finished(&id, true);
                continue;
            };
            self.save_state = SaveState::Saving;
            self.save_error = None;
            let target = id.clone();
            let answer = Backend::ask(cx, move |core| async move { core.save_collection_tree(&target, &nodes).await });
            cx.spawn(async move |this, cx| {
                let Ok(result) = answer.await else { return };
                this.update(cx, |this, cx| {
                    let again = this.saves.finished(&id, result.is_ok());
                    match result {
                        Ok(_) => {
                            if this.saves.is_idle() {
                                this.save_state = SaveState::Saved;
                            }
                            if let Some(collection) = this.collections.iter_mut().find(|collection| collection.id == id) {
                                collection.updated_at = String::new();
                            }
                        }
                        Err(error) => {
                            this.save_state = SaveState::Failed;
                            this.save_error = Some(error_text(cx, &error, "common:devtools.requests.saveError"));
                        }
                    }
                    if again {
                        this.flush(cx);
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    /// Lo escrito en el editor vuelve al árbol y se programa el guardado.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else { return };
        if !editor.writable {
            return;
        }
        let edit = RequestEdit {
            name: editor.name.read(cx).value().to_string(),
            method: editor.method.clone(),
            url: editor.url.read(cx).value().to_string(),
            headers: editor.headers.iter().map(|row| KeyValue { key: row.key.read(cx).value().to_string(), value: row.value.read(cx).value().to_string(), enabled: row.enabled }).collect(),
            body: editor.body.read(cx).value().to_string(),
        };
        let (collection, request) = (editor.collection.clone(), editor.request.clone());
        if let Some(nodes) = self.trees.get_mut(&collection) {
            edit_request(nodes, &request, edit);
        }
        self.schedule_save(&collection, cx);
    }

    // ─── Editor ───────────────────────────────────────────────────────────

    fn header_row(&self, key: &str, value: &str, enabled: bool, window: &mut Window, cx: &mut Context<Self>) -> (HeaderRow, [Subscription; 2]) {
        let (key_placeholder, value_placeholder) = (tr(cx, "common:devtools.requests.headerKey"), tr(cx, "common:devtools.requests.headerValue"));
        let (key_value, value_value) = (key.to_string(), value.to_string());
        let key_input = cx.new(|cx| InputState::new(window, cx).placeholder(key_placeholder).default_value(key_value));
        let value_input = cx.new(|cx| InputState::new(window, cx).placeholder(value_placeholder).default_value(value_value));
        fn changed(this: &mut RequestsView, _: &Entity<InputState>, event: &InputEvent, _: &mut Window, cx: &mut Context<RequestsView>) {
            if matches!(event, InputEvent::Change) {
                this.sync(cx);
            }
        }
        let subscriptions = [cx.subscribe_in(&key_input, window, changed), cx.subscribe_in(&value_input, window, changed)];
        (HeaderRow { key: key_input, value: value_input, enabled }, subscriptions)
    }

    fn open_request(&mut self, collection: String, request: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(CollectionNode::Request { name, method, url, headers, body, .. }) = self.trees.get(&collection).and_then(|nodes| nodes.iter().find(|node| node.id() == request)).cloned() else { return };
        let writable = self.collection(&collection).is_some_and(CollectionMeta::can_write);
        let url_placeholder = tr(cx, "common:devtools.requests.urlPlaceholder");
        let body_placeholder = tr(cx, "common:devtools.requests.bodyPlaceholder");
        let name_input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let url_input = cx.new(|cx| InputState::new(window, cx).placeholder(url_placeholder).default_value(url));
        let body_input = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx).placeholder(body_placeholder).auto_grow(6, 20);
            field.set_value(body, window, cx);
            field
        });
        let mut subscriptions = vec![
            cx.subscribe_in(&name_input, window, |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.sync(cx);
                }
            }),
            cx.subscribe_in(&url_input, window, |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.sync(cx);
                }
            }),
            cx.subscribe_in(&body_input, window, |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.sync(cx);
                }
            }),
        ];
        let mut rows = Vec::new();
        for header in &headers {
            let (row, subs) = self.header_row(&header.key, &header.value, header.enabled, window, cx);
            rows.push(row);
            subscriptions.extend(subs);
        }
        self.editor = Some(Editor { collection, request, writable, method, name: name_input, url: url_input, body: body_input, headers: rows, tab: EditorTab::Headers, _subscriptions: subscriptions });
        self.response = None;
        cx.notify();
    }

    fn add_header(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (row, subs) = self.header_row("", "", true, window, cx);
        if let Some(editor) = &mut self.editor {
            editor.headers.push(row);
            editor._subscriptions.extend(subs);
        }
        self.sync(cx);
        cx.notify();
    }

    fn remove_header(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            if index < editor.headers.len() {
                editor.headers.remove(index);
            }
        }
        self.sync(cx);
        cx.notify();
    }

    fn cycle_method(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            let at = HTTP_METHODS.iter().position(|method| *method == editor.method).unwrap_or(0);
            editor.method = HTTP_METHODS[(at + 1) % HTTP_METHODS.len()].to_string();
        }
        self.sync(cx);
        cx.notify();
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else { return };
        let url = editor.url.read(cx).value().trim().to_string();
        if self.sending || url.is_empty() {
            return;
        }
        let body = editor.body.read(cx).value().to_string();
        let request = HttpRequest {
            method: editor.method.clone(),
            url,
            headers: editor.headers.iter().map(|row| Header { key: row.key.read(cx).value().to_string(), value: row.value.read(cx).value().to_string(), enabled: row.enabled }).collect(),
            body: (sends_body(&editor.method) && !body.is_empty()).then_some(body),
        };
        self.sending = true;
        self.response = None;
        let answer = Backend::ask(cx, move |_| async move { execute(request).await });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.sending = false;
                this.response = Some(result);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn copy(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.copied = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1500)).await;
            this.update(cx, |this, cx| {
                this.copied = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ─── Árbol ────────────────────────────────────────────────────────────

    fn add(&mut self, collection: String, parent: Option<String>, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let node = if folder { blank_folder(parent.as_deref()) } else { blank_request(parent.as_deref()) };
        let id = node.id().to_string();
        let Some(nodes) = self.trees.get_mut(&collection) else { return };
        add_node(nodes, node);
        self.expanded.insert(collection.clone());
        self.schedule_save(&collection, cx);
        if !folder {
            self.open_request(collection, id, window, cx);
        }
        cx.notify();
    }

    fn duplicate(&mut self, collection: String, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(copy) = self.trees.get_mut(&collection).and_then(|nodes| duplicate_request(nodes, &id)) else { return };
        self.schedule_save(&collection, cx);
        self.open_request(collection, copy, window, cx);
    }

    fn ask_delete_node(&mut self, collection: String, node: CollectionNode, window: &mut Window, cx: &mut Context<Self>) {
        let title = text_with(locale(cx), "common:devtools.requests.deleteTitle", &[("name", node.name())]);
        let (body, confirm, cancel) = (tr(cx, "common:devtools.requests.deleteNodeBody"), tr(cx, "common:devtools.requests.deleteConfirm"), tr(cx, "common:devtools.requests.cancel"));
        let answer = window.prompt(PromptLevel::Warning, &title, Some(&body), &[confirm.as_str(), cancel.as_str()], cx);
        let id = node.id().to_string();
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            this.update(cx, |this, cx| {
                let Some(nodes) = this.trees.get_mut(&collection) else { return };
                let gone = delete_node(nodes, &id);
                if this.editor.as_ref().is_some_and(|editor| editor.collection == collection && gone.contains(&editor.request)) {
                    this.editor = None;
                }
                this.schedule_save(&collection, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn ask_delete_collection(&mut self, collection: CollectionMeta, window: &mut Window, cx: &mut Context<Self>) {
        let title = text_with(locale(cx), "common:devtools.requests.deleteTitle", &[("name", &collection.name)]);
        let (body, confirm, cancel) = (tr(cx, "common:devtools.requests.deleteCollectionBody"), tr(cx, "common:devtools.requests.deleteConfirm"), tr(cx, "common:devtools.requests.cancel"));
        let answer = window.prompt(PromptLevel::Warning, &title, Some(&body), &[confirm.as_str(), cancel.as_str()], cx);
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let id = collection.id.clone();
            let deleted = cx.update(|cx| {
                let id = id.clone();
                Backend::ask(cx, move |core| async move { core.delete_collection(&id).await })
            });
            let result: Result<(), ApiError> = deleted.await.unwrap_or(Ok(()));
            this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        this.collections.retain(|other| other.id != id);
                        this.trees.remove(&id);
                        this.saves.forget(&id);
                        if this.editor.as_ref().is_some_and(|editor| editor.collection == id) {
                            this.editor = None;
                        }
                    }
                    Err(error) => this.error = Some(error_text(cx, &error, "common:devtools.requests.saveError")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ─── Diálogo de nombre ───────────────────────────────────────────────

    fn open_new_collection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = tr(cx, "common:devtools.requests.collectionName");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        input.update(cx, |input, cx| input.focus(window, cx));
        self.dialog = Some(Dialog::NewCollection(input));
        cx.notify();
    }

    fn open_rename(&mut self, collection: String, node: Option<String>, current: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(current));
        input.update(cx, |input, cx| input.focus(window, cx));
        self.dialog = Some(Dialog::Rename { collection, node, input });
        cx.notify();
    }

    fn confirm_dialog(&mut self, cx: &mut Context<Self>) {
        match self.dialog.take() {
            Some(Dialog::NewCollection(input)) => {
                let name = input.read(cx).value().trim().to_string();
                if name.is_empty() {
                    self.dialog = Some(Dialog::NewCollection(input));
                    return;
                }
                let answer = Backend::ask(cx, move |core| async move { core.create_collection(&name, None).await });
                cx.spawn(async move |this, cx| {
                    let Ok(result) = answer.await else { return };
                    this.update(cx, |this, cx| {
                        match result {
                            Ok(created) => {
                                this.trees.insert(created.id.clone(), Vec::new());
                                this.expanded.insert(created.id.clone());
                                this.collections.insert(0, created);
                            }
                            Err(error) => this.error = Some(error_text(cx, &error, "common:devtools.requests.saveError")),
                        }
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
            Some(Dialog::Rename { collection, node, input }) => {
                let name = input.read(cx).value().trim().to_string();
                if name.is_empty() {
                    self.dialog = Some(Dialog::Rename { collection, node, input });
                    return;
                }
                match node {
                    Some(node) => {
                        if let Some(nodes) = self.trees.get_mut(&collection) {
                            rename_node(nodes, &node, &name);
                        }
                        self.schedule_save(&collection, cx);
                    }
                    None => {
                        let description = self.collection(&collection).map(|meta| meta.description.clone()).unwrap_or_default();
                        if let Some(meta) = self.collections.iter_mut().find(|meta| meta.id == collection) {
                            meta.name = name.clone();
                        }
                        let id = collection.clone();
                        let answer = Backend::ask(cx, move |core| async move { core.rename_collection(&id, &name, &description).await });
                        cx.spawn(async move |this, cx| {
                            let Ok(Err(error)) = answer.await else { return };
                            this.update(cx, |this, cx| {
                                this.error = Some(error_text(cx, &error, "common:devtools.requests.saveError"));
                                this.reload(cx);
                            })
                            .ok();
                        })
                        .detach();
                    }
                }
            }
            None => {}
        }
        // El nombre abierto en el editor sigue al del árbol.
        cx.notify();
    }

    fn render_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (input, title_key) = match self.dialog.as_ref()? {
            Dialog::NewCollection(input) => (input.clone(), "common:devtools.requests.newCollection"),
            Dialog::Rename { input, .. } => (input.clone(), "common:devtools.requests.rename"),
        };
        let theme = cx.theme();
        let (background, foreground) = (theme.background, theme.foreground);
        let card = div()
            .id("requests-dialog")
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => this.dialog = None,
                    "enter" => this.confirm_dialog(cx),
                    _ => return,
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .w_full()
            .max_w(px(420.))
            .flex()
            .flex_col()
            .gap_4()
            .p_5()
            .rounded(px(14.))
            .border_1()
            .border_color(foreground.opacity(0.1))
            .bg(background)
            .shadow_2xl()
            .leading_sm()
            .text_color(foreground)
            .child(div().text_size(rems(1.)).font_weight(FontWeight::SEMIBOLD).child(tr(cx, title_key)))
            .child(div().id("requests-dialog-name").child(Input::new(&input)).test_support())
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(Button::new("requests-dialog-cancel").outline().small().label(tr(cx, "common:devtools.requests.cancel")).on_click(cx.listener(|this, _, _, cx| {
                        this.dialog = None;
                        cx.notify();
                    })))
                    .child(Button::new("requests-dialog-ok").primary().small().label(tr(cx, "common:devtools.requests.create")).on_click(cx.listener(|this, _, _, cx| this.confirm_dialog(cx)))),
            )
            .test_support();
        Some(super::veil("requests-dialog-veil", card, window).into_any_element())
    }

    // ─── Pintura ──────────────────────────────────────────────────────────

    fn icon_button(id: String, icon: Lucide, tip: String) -> Button {
        Button::new(SharedString::from(id)).ghost().xsmall().icon(Icon::new(icon)).tooltip(tip)
    }

    fn sidebar(&mut self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let (border, muted, accent, foreground, danger) = (theme.border, theme.muted_foreground, theme.accent, theme.foreground, theme.danger);
        let mut list = div().id("requests-list").flex_1().min_h_0().overflow_y_scroll().p_1().flex().flex_col().gap_0p5().leading_sm();
        if let Some(error) = self.error.clone() {
            list = list.child(div().id("requests-error").p_2().text_xs().text_color(danger).child(error).test_support());
        }
        if self.loaded && self.collections.is_empty() {
            list = list.child(div().id("requests-empty").p_3().text_xs().text_color(muted).child(tr(cx, "common:devtools.requests.empty")).test_support());
        }
        let collections = self.collections.clone();
        for collection in collections {
            let id = collection.id.clone();
            let open = self.expanded.contains(&id);
            let writable = collection.can_write();
            let (toggle, rename, delete, new_request, new_folder) = (id.clone(), id.clone(), collection.clone(), id.clone(), id.clone());
            let rename_name = collection.name.clone();
            let mut header = div()
                .id(SharedString::from(format!("requests-collection-{id}")))
                .flex()
                .items_center()
                .gap_1()
                .px_1p5()
                .py_1()
                .rounded(px(4.))
                .cursor_pointer()
                .hover(move |style| style.bg(accent.opacity(0.5)))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_collection(toggle.clone(), cx)))
                .child(Icon::new(if open { Lucide::ChevronDown } else { Lucide::ChevronRight }).size_3().flex_none().text_color(muted))
                .child(Icon::new(if open { Lucide::FolderOpen } else { Lucide::Folder }).size_4().flex_none())
                .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(collection.name.clone()));
            if collection.org_id.is_some() {
                header = header.child(Icon::new(Lucide::Building2).size_3().flex_none().text_color(muted));
            }
            if writable {
                header = header
                    .child(Self::icon_button(format!("requests-new-request-{id}"), Lucide::Plus, tr(cx, "common:devtools.requests.newRequest")).on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.add(new_request.clone(), None, false, window, cx);
                    })))
                    .child(Self::icon_button(format!("requests-new-folder-{id}"), Lucide::FolderPlus, tr(cx, "common:devtools.requests.newFolder")).on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.add(new_folder.clone(), None, true, window, cx);
                    })))
                    .child(Self::icon_button(format!("requests-rename-{id}"), Lucide::Pencil, tr(cx, "common:devtools.requests.rename")).on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_rename(rename.clone(), None, rename_name.clone(), window, cx);
                    })));
            }
            if collection.is_owner {
                header = header.child(Self::icon_button(format!("requests-delete-{id}"), Lucide::Trash, tr(cx, "common:devtools.requests.delete")).text_color(danger).on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.ask_delete_collection(delete.clone(), window, cx);
                })));
            }
            list = list.child(header.test_support());
            if !open {
                continue;
            }
            if let Some(error) = self.tree_errors.get(&id) {
                list = list.child(div().pl_6().text_xs().text_color(danger).child(error.clone()));
            }
            let rows = self.trees.get(&id).map(|nodes| collection_rows(nodes)).unwrap_or_default();
            let active = self.editor.as_ref().filter(|editor| editor.collection == id).map(|editor| editor.request.clone());
            for row in rows {
                let (collection_id, node_id) = (id.clone(), row.id.clone());
                let selected = active.as_deref() == Some(row.id.as_str());
                let node = self.trees.get(&id).and_then(|nodes| nodes.iter().find(|node| node.id() == row.id)).cloned();
                let Some(node) = node else { continue };
                let click_collection = collection_id.clone();
                let mut line = div()
                    .id(SharedString::from(format!("requests-node-{node_id}")))
                    .flex()
                    .items_center()
                    .gap_1()
                    .pl(px(14. + row.depth as f32 * 14.))
                    .pr_1p5()
                    .py_0p5()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .when(selected, |line| line.bg(accent).text_color(foreground))
                    .when(!selected, |line| line.hover(move |style| style.bg(accent.opacity(0.5))));
                let click_id = node_id.clone();
                line = if row.is_folder {
                    line.on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(nodes) = this.trees.get_mut(&click_collection) {
                            toggle_folder(nodes, &click_id);
                        }
                        cx.notify();
                    }))
                    .child(Icon::new(if row.expanded { Lucide::ChevronDown } else { Lucide::ChevronRight }).size_3().flex_none().text_color(muted))
                    .child(Icon::new(if row.expanded { Lucide::FolderOpen } else { Lucide::Folder }).size_4().flex_none())
                } else {
                    line.on_click(cx.listener(move |this, _, window, cx| this.open_request(click_collection.clone(), click_id.clone(), window, cx)))
                        .child(div().w(px(40.)).flex_none().text_size(px(10.)).font_weight(FontWeight::SEMIBOLD).text_color(method_color(&row.method, cx)).child(row.method.clone()))
                };
                line = line.child(div().flex_1().min_w_0().truncate().text_sm().child(row.name.clone()));
                if writable {
                    let (rename_collection, rename_node_id, rename_current) = (collection_id.clone(), node_id.clone(), row.name.clone());
                    line = line.child(Self::icon_button(format!("requests-rename-node-{node_id}"), Lucide::Pencil, tr(cx, "common:devtools.requests.rename")).on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_rename(rename_collection.clone(), Some(rename_node_id.clone()), rename_current.clone(), window, cx);
                    })));
                    if row.is_folder {
                        let (request_collection, request_parent, folder_collection, folder_parent) = (collection_id.clone(), node_id.clone(), collection_id.clone(), node_id.clone());
                        line = line
                            .child(Self::icon_button(format!("requests-node-request-{node_id}"), Lucide::Plus, tr(cx, "common:devtools.requests.newRequest")).on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.add(request_collection.clone(), Some(request_parent.clone()), false, window, cx);
                            })))
                            .child(Self::icon_button(format!("requests-node-folder-{node_id}"), Lucide::FolderPlus, tr(cx, "common:devtools.requests.newFolder")).on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.add(folder_collection.clone(), Some(folder_parent.clone()), true, window, cx);
                            })));
                    } else {
                        let (copy_collection, copy_id) = (collection_id.clone(), node_id.clone());
                        line = line.child(Self::icon_button(format!("requests-duplicate-{node_id}"), Lucide::Copy, tr(cx, "common:devtools.requests.duplicate")).on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.duplicate(copy_collection.clone(), copy_id.clone(), window, cx);
                        })));
                    }
                    let delete_collection = collection_id.clone();
                    line = line.child(Self::icon_button(format!("requests-delete-node-{node_id}"), Lucide::Trash, tr(cx, "common:devtools.requests.delete")).text_color(danger).on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.ask_delete_node(delete_collection.clone(), node.clone(), window, cx);
                    })));
                }
                list = list.child(line.test_support());
            }
        }
        div()
            .w(px(300.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(border)
            .child(
                div()
                    .h(px(44.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_3()
                    .border_b_1()
                    .border_color(border)
                    .child(div().flex_1().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(tr(cx, "common:devtools.requests.collections")))
                    .child(Self::icon_button("requests-refresh".into(), Lucide::RefreshCw, tr(cx, "common:devtools.requests.refresh")).on_click(cx.listener(|this, _, _, cx| this.reload(cx))))
                    .child(Self::icon_button("requests-new-collection".into(), Lucide::FolderPlus, tr(cx, "common:devtools.requests.newCollection")).on_click(cx.listener(|this, _, window, cx| this.open_new_collection(window, cx)))),
            )
            .child(list)
    }

    fn editor_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted, danger) = (theme.border, theme.muted_foreground, theme.danger);
        let Some(editor) = &self.editor else {
            return div().id("requests-pick").flex_1().flex().items_center().justify_center().text_sm().text_color(muted).child(tr(cx, "common:devtools.requests.pick")).test_support().into_any_element();
        };
        let (writable, method, tab) = (editor.writable, editor.method.clone(), editor.tab);
        let save = match self.save_state {
            SaveState::Idle => None,
            SaveState::Saving => Some((tr(cx, "common:devtools.requests.saving"), muted)),
            SaveState::Saved => Some((tr(cx, "common:devtools.requests.saved"), muted)),
            SaveState::Failed => Some((self.save_error.clone().unwrap_or_else(|| tr(cx, "common:devtools.requests.saveError")), danger)),
        };
        let method_color = method_color(&method, cx);
        let top = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .border_b_1()
            .border_color(border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().id("requests-name").flex_1().child(Input::new(&editor.name).disabled(!writable)).test_support())
                    .when(!writable, |row| row.child(div().text_xs().text_color(muted).child(tr(cx, "common:devtools.requests.readOnly"))))
                    .children(save.map(|(label, color)| div().id("requests-save-state").text_xs().text_color(color).child(label).test_support())),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(Button::new("requests-method").outline().small().w(px(96.)).label(method.clone()).text_color(method_color).on_click(cx.listener(|this, _, _, cx| this.cycle_method(cx))))
                    .child(div().id("requests-url").flex_1().child(Input::new(&editor.url).disabled(!writable)).test_support())
                    .child(
                        Button::new("requests-send")
                            .primary()
                            .small()
                            .icon(Icon::new(Lucide::Send))
                            .label(tr(cx, if self.sending { "common:devtools.requests.sending" } else { "common:devtools.requests.send" }))
                            .disabled(self.sending)
                            .on_click(cx.listener(|this, _, _, cx| this.send(cx))),
                    ),
            );
        let tabs = div()
            .flex()
            .gap_1()
            .px_3()
            .pt_2()
            .child(Button::new("requests-tab-headers").small().when(tab == EditorTab::Headers, |button| button.secondary()).when(tab != EditorTab::Headers, |button| button.ghost()).label(tr(cx, "common:devtools.requests.headers")).on_click(cx.listener(|this, _, _, cx| {
                if let Some(editor) = &mut this.editor {
                    editor.tab = EditorTab::Headers;
                }
                cx.notify();
            })))
            .child(Button::new("requests-tab-body").small().when(tab == EditorTab::Body, |button| button.secondary()).when(tab != EditorTab::Body, |button| button.ghost()).label(tr(cx, "common:devtools.requests.body")).on_click(cx.listener(|this, _, _, cx| {
                if let Some(editor) = &mut this.editor {
                    editor.tab = EditorTab::Body;
                }
                cx.notify();
            })));
        let content = match tab {
            EditorTab::Headers => {
                let mut rows = div().flex().flex_col().gap_1p5().p_3();
                for (index, row) in editor.headers.iter().enumerate() {
                    rows = rows.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(Checkbox::new(SharedString::from(format!("requests-header-on-{index}"))).small().checked(row.enabled).disabled(!writable).on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                if let Some(row) = this.editor.as_mut().and_then(|editor| editor.headers.get_mut(index)) {
                                    row.enabled = *checked;
                                }
                                this.sync(cx);
                                cx.notify();
                            })))
                            .child(div().id(SharedString::from(format!("requests-header-key-{index}"))).flex_1().child(Input::new(&row.key).disabled(!writable)).test_support())
                            .child(div().id(SharedString::from(format!("requests-header-value-{index}"))).flex_1().child(Input::new(&row.value).disabled(!writable)).test_support())
                            .when(writable, |line| {
                                line.child(Self::icon_button(format!("requests-header-remove-{index}"), Lucide::X, tr(cx, "common:devtools.requests.delete")).on_click(cx.listener(move |this, _, _, cx| this.remove_header(index, cx))))
                            }),
                    );
                }
                if writable {
                    rows = rows.child(div().flex().child(Button::new("requests-header-add").ghost().small().icon(Icon::new(Lucide::Plus)).label(tr(cx, "common:devtools.requests.addHeader")).on_click(cx.listener(|this, _, window, cx| this.add_header(window, cx)))));
                }
                rows.into_any_element()
            }
            EditorTab::Body => div()
                .flex()
                .flex_col()
                .gap_1p5()
                .p_3()
                .child(div().id("requests-body").child(Textarea::new(&editor.body).disabled(!writable)).test_support())
                .when(!sends_body(&method), |column| column.child(div().id("requests-body-ignored").text_xs().text_color(muted).child(text_with(locale(cx), "common:devtools.requests.bodyIgnored", &[("method", &method)])).test_support()))
                .into_any_element(),
        };
        let response = self.response_panel(cx);
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(top)
            .child(tabs)
            .child(div().id("requests-editor-content").flex_none().max_h(px(300.)).overflow_y_scroll().child(content))
            .child(response)
            .into_any_element()
    }

    fn response_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted, danger, success, secondary, secondary_foreground) = (theme.border, theme.muted_foreground, theme.danger, theme.success, theme.secondary, theme.secondary_foreground);
        let frame = div().id("requests-response").flex_1().min_h_0().flex().flex_col().border_t_1().border_color(border).mt_2();
        let body = match &self.response {
            None if self.sending => return frame.p_3().text_sm().text_color(muted).child(tr(cx, "common:devtools.requests.sending")).into_any_element(),
            None => return frame.p_3().text_sm().text_color(muted).child(tr(cx, "common:devtools.requests.noResponse")).test_support().into_any_element(),
            Some(Err(error)) => {
                let message = format!("{}: {error}", tr(cx, "common:devtools.requests.sendError"));
                return frame.p_3().text_sm().text_color(danger).child(div().id("requests-send-error").child(message).test_support()).into_any_element();
            }
            Some(Ok(response)) => response.clone(),
        };
        let tone = match status_tone(body.status) {
            StatusTone::Good => success,
            StatusTone::Neutral => muted,
            StatusTone::Bad => danger,
        };
        let shown = pretty_json(&body.body);
        let copy = shown.clone();
        let facts = div()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .py_2()
            .text_xs()
            .text_color(muted)
            .child(div().font_weight(FontWeight::SEMIBOLD).child(tr(cx, "common:devtools.requests.response")))
            .child(div().id("requests-status").px_1p5().rounded(px(4.)).bg(tone.opacity(0.15)).text_color(tone).child(format!("{} {}", body.status, body.status_text).trim().to_string()).test_support())
            .child(div().child(format!("{} {} ms", tr(cx, "common:devtools.requests.time"), body.elapsed_ms)))
            .child(div().child(format!("{} {}", tr(cx, "common:devtools.requests.size"), format_size(body.size_bytes))))
            .child(div().flex_1())
            .child(Button::new("requests-copy-response").ghost().xsmall().icon(Icon::new(if self.copied { Lucide::Check } else { Lucide::Copy })).tooltip(tr(cx, if self.copied { "common:devtools.requests.copied" } else { "common:devtools.requests.copy" })).on_click(cx.listener(move |this, _, _, cx| this.copy(copy.clone(), cx))));
        let mut headers = div().flex().flex_wrap().gap_1().px_3().pb_2();
        for header in &body.headers {
            headers = headers.child(div().px_1p5().rounded(px(4.)).bg(secondary).text_color(secondary_foreground).text_size(px(10.)).child(format!("{}: {}", header.key, header.value)));
        }
        let text = if shown.is_empty() { tr(cx, "common:devtools.requests.emptyBody") } else { shown };
        frame
            .child(facts)
            .child(headers)
            .child(div().id("requests-response-body").flex_1().min_h_0().overflow_y_scroll().px_3().pb_3().font_family("monospace").text_xs().child(div().id("requests-response-text").child(text).test_support()))
            .into_any_element()
    }
}

fn method_color(method: &str, cx: &App) -> Hsla {
    let theme = cx.theme();
    match method {
        "GET" => theme.success,
        "POST" => theme.warning,
        "PUT" => theme.info,
        "DELETE" => theme.danger,
        "PATCH" => theme.primary,
        _ => theme.muted_foreground,
    }
}

impl Render for RequestsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, foreground) = (theme.background, theme.foreground);
        let dialog = self.render_dialog(window, cx);
        let sidebar = self.sidebar(cx);
        let editor = self.editor_panel(cx);
        div().size_full().flex().bg(background).text_color(foreground).child(sidebar).child(div().flex_1().min_w_0().h_full().flex().flex_col().child(editor)).children(dialog)
    }
}
