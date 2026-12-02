//! «Compartir con enlace» de una página de documentación: crear un enlace
//! público que caduca, copiarlo y revocarlo (command-and-control-496).
//!
//! Calca «Llamar con invitados» (`GuestCall` en `channel_tabs.rs`). Qué se
//! pide y cuál es el enlace lo dice el core (`cac_core::doc_share`); aquí se
//! pinta y se le pasa cada gesto.

use cac_core::{DocShare, NodeKind, ShareMode, ShareOptions, ShareSees};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Selectable as _, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{error_text, locale, tr};
use crate::theme::Leading as _;

/// El ancho del diálogo: el mismo que el de invitados.
const DIALOG_WIDTH: f32 = 512.;

/// El diálogo se cerró: quien lo tiene lo quita.
pub struct PageShareClosed;

/// Los enlaces públicos de una página.
///
/// Crear es un botón aparte y no un clic en la duración: lo que sale de
/// aquí abre la página a quien lo tenga, sin cuenta.
pub struct PageShare {
    kind: NodeKind,
    owner_id: String,
    page_id: String,
    ttl_hours: u32,
    creating: bool,
    /// `None` mientras llegan los vivos.
    shares: Option<Vec<DocShare>>,
    problem: Option<String>,
    /// «Enlace copiado…», dicho en el diálogo.
    copied: bool,
    mode: ShareMode,
    sees: ShareSees,
    audience: Entity<InputState>,
    roster: Vec<String>,
    roster_input: Entity<InputState>,
    /// La única tarea que cita la página, con su título, si la cita una sola.
    task: Option<(String, String)>,
    notify_task: bool,
    /// «Editar nombres» abierto en uno de los enlaces vivos.
    editing: Option<(Entity<RosterEditor>, Subscription)>,
    focus: FocusHandle,
    _heard: Subscription,
}

/// Lo que lleva un enlace nuevo además de su duración. Un enlace de **leer**
/// es el de siempre, sin nada más: los nombres, la audiencia, qué respuestas
/// ve y la tarea sólo significan algo cuando se puede responder.
pub fn share_options(mode: ShareMode, audience: &str, roster: &[String], sees: ShareSees, task: Option<&str>) -> ShareOptions {
    if mode == ShareMode::Read {
        return ShareOptions::default();
    }
    ShareOptions { mode, roster: roster.to_vec(), audience: audience.trim().to_string(), sees, task_id: task.map(str::to_string) }
}

/// Qué hace un enlace vivo, en una línea: su modo, para quién es, qué
/// respuestas ve y cuántas lleva. Un enlace de leer sólo dice que lee.
pub fn share_meta(share: &DocShare, here: cac_core::Locale) -> String {
    if !share.accepts_answers() {
        return cac_core::text(here, "work:docPoints.lineRead");
    }
    let mut parts = vec![cac_core::text(here, "work:docPoints.lineRespond")];
    if !share.audience.trim().is_empty() {
        parts.push(share.audience.trim().to_string());
    }
    parts.push(format!(
        "{} {}",
        cac_core::text_count(here, "work:docPoints.lineResponses", i64::from(share.response_count)),
        cac_core::text_count(here, "work:docPoints.linePeople", i64::from(share.responder_count))
    ));
    if share.share_sees() == ShareSees::Page {
        parts.push(cac_core::text(here, "work:docPoints.linePage"));
    }
    parts.join(" · ")
}

/// Añade un nombre a la lista: recortado, sin repetir (sin mirar mayúsculas)
/// y hasta el tope del servidor. Devuelve si entró.
pub fn add_name(roster: &mut Vec<String>, name: &str) -> bool {
    let name = name.trim();
    if name.is_empty() || roster.len() >= cac_core::doc_responses::MAX_ROSTER_NAMES || roster.iter().any(|known| known.to_lowercase() == name.to_lowercase()) {
        return false;
    }
    roster.push(name.to_string());
    true
}

/// Lo que sale del editor de nombres: la lista que quedó guardada, o nada
/// porque se canceló.
pub enum RosterEdit {
    Saved(Vec<String>),
    Cancelled,
}

/// «Editar nombres» de un enlace de responder que ya existe
/// (command-and-control-619). Cambia la lista sin tocar el enlace: quien ya
/// lo tiene sigue con el mismo y ve la lista nueva al abrirlo. Lo usan la
/// lista de enlaces de la organización y el diálogo de la página.
pub struct RosterEditor {
    share_id: String,
    roster: Vec<String>,
    input: Entity<InputState>,
    saving: bool,
    problem: Option<String>,
    _heard: Subscription,
}

impl EventEmitter<RosterEdit> for RosterEditor {}

impl RosterEditor {
    pub fn new(share_id: String, roster: Vec<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(tr(cx, "work:docPoints.rosterPlaceholder")));
        let heard = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.add(window, cx);
            }
        });
        Self { share_id, roster, input, saving: false, problem: None, _heard: heard }
    }

    pub fn share_id(&self) -> &str {
        &self.share_id
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.input.read(cx).value().to_string();
        if add_name(&mut self.roster, &typed) {
            self.input.update(cx, |input, cx| input.set_value("", window, cx));
            cx.notify();
        }
    }

    /// Guarda la lista entera. Lo que se tecleó sin pulsar «Añadir» también
    /// entra: dejarlo fuera en silencio sería perder a quien se quería añadir.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.add(window, cx);
        self.saving = true;
        self.problem = None;
        cx.notify();
        let (id, roster) = (self.share_id.clone(), self.roster.clone());
        let saved = Backend::ask(cx, move |core| async move { core.doc_shares().update_roster(&id, &roster).await });
        cx.spawn(async move |this, cx| {
            let Ok(saved) = saved.await else { return };
            this.update(cx, |this, cx| {
                this.saving = false;
                match saved {
                    Ok(share) => cx.emit(RosterEdit::Saved(share.roster)),
                    Err(error) => this.problem = Some(error_text(cx, &error, "common:misc.errSave")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl Render for RosterEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, muted, danger) = (theme.border, theme.muted_foreground, theme.danger);
        let id = self.share_id.clone();
        let names: Vec<AnyElement> = self
            .roster
            .iter()
            .enumerate()
            .map(|(at, name)| {
                let remove = cac_core::text_with(locale(cx), "work:docPoints.rosterRemove", &[("name", name)]);
                Button::new(SharedString::from(format!("roster-edit-name-{at}")))
                    .outline()
                    .small()
                    .label(name.clone())
                    .icon(Icon::new(Lucide::X))
                    .tooltip(remove)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if at < this.roster.len() {
                            this.roster.remove(at);
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        div()
            .id(SharedString::from(format!("roster-edit-{id}")))
            .flex()
            .flex_col()
            .gap_2()
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .p_3()
            .child(div().leading_sm().font_weight(FontWeight::MEDIUM).child(tr(cx, "work:docPoints.roster")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(&self.input).id("roster-edit-input")))
                    .child(Button::new("roster-edit-add").outline().small().label(tr(cx, "work:docPoints.rosterAdd")).on_click(cx.listener(|this, _, window, cx| this.add(window, cx)))),
            )
            .child(div().id("roster-edit-names").flex().flex_wrap().gap_1().children(names))
            .child(div().id("roster-edit-note").leading_xs().text_color(muted).child(tr(cx, "work:docShare.editNamesNote")).test_support())
            .children(self.problem.clone().map(|problem| div().id("roster-edit-problem").leading_xs().text_color(danger).aria_label(problem.clone()).child(problem).test_support()))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(Button::new("roster-edit-cancel").ghost().small().label(tr(cx, "work:docShare.editNamesCancel")).on_click(cx.listener(|_, _, _, cx| cx.emit(RosterEdit::Cancelled))))
                    .child(
                        Button::new("roster-edit-save")
                            .primary()
                            .small()
                            .label(tr(cx, if self.saving { "work:docShare.editNamesSaving" } else { "work:docShare.editNamesSave" }))
                            .loading(self.saving)
                            .disabled(self.saving)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
            .test_support()
    }
}

impl EventEmitter<PageShareClosed> for PageShare {}

impl Focusable for PageShare {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PageShare {
    pub fn new(kind: NodeKind, owner_id: String, page_id: String, task: Option<(String, String)>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let audience = cx.new(|cx| InputState::new(window, cx).placeholder(tr(cx, "work:docPoints.audiencePlaceholder")));
        let roster_input = cx.new(|cx| InputState::new(window, cx).placeholder(tr(cx, "work:docPoints.rosterPlaceholder")));
        let heard = cx.subscribe_in(&roster_input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.add_roster_name(window, cx);
            }
        });
        let focus = cx.focus_handle();
        // Con el foco, Escape lo cierra.
        focus.focus(window, cx);
        let (owner, page) = (owner_id.clone(), page_id.clone());
        let live = Backend::ask(cx, move |core| async move { core.doc_shares().list_shares(kind, &owner, &page).await });
        cx.spawn(async move |this, cx| {
            let Ok(live) = live.await else { return };
            this.update(cx, |this, cx| {
                match live {
                    Ok(shares) => this.shares = Some(shares),
                    Err(error) => {
                        this.shares = Some(Vec::new());
                        this.problem = Some(error_text(cx, &error, "work:docShare.errList"));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        let ttl_hours = cac_core::DOC_SHARE_TTLS[0].0;
        Self {
            kind,
            owner_id,
            page_id,
            ttl_hours,
            creating: false,
            shares: None,
            problem: None,
            copied: false,
            mode: ShareMode::Read,
            sees: ShareSees::Link,
            audience,
            roster: Vec::new(),
            roster_input,
            notify_task: task.is_some(),
            task,
            editing: None,
            focus,
            _heard: heard,
        }
    }

    fn add_roster_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.roster_input.read(cx).value().to_string();
        if add_name(&mut self.roster, &typed) {
            self.roster_input.update(cx, |input, cx| input.set_value("", window, cx));
            cx.notify();
        }
    }

    /// De qué página son los enlaces que enseña.
    pub fn page_id(&self) -> &str {
        &self.page_id
    }

    fn copy(&mut self, share: &DocShare, cx: &mut Context<Self>) {
        let link = Backend::core(cx).doc_shares().link(share);
        cx.write_to_clipboard(ClipboardItem::new_string(link));
        self.copied = true;
        cx.notify();
    }

    /// Crea el enlace y lo deja en el portapapeles. Si no se crea, se dice
    /// por qué.
    fn create(&mut self, cx: &mut Context<Self>) {
        if self.creating {
            return;
        }
        self.creating = true;
        self.problem = None;
        self.copied = false;
        cx.notify();
        let (kind, owner, page, ttl) = (self.kind, self.owner_id.clone(), self.page_id.clone(), self.ttl_hours);
        let task = self.task.as_ref().filter(|_| self.notify_task).map(|(id, _)| id.as_str());
        let options = share_options(self.mode, &self.audience.read(cx).value(), &self.roster, self.sees, task);
        let created = Backend::ask(cx, move |core| async move { core.doc_shares().create_share_with(kind, &owner, &page, ttl, &options).await });
        cx.spawn(async move |this, cx| {
            let Ok(created) = created.await else { return };
            this.update(cx, |this, cx| {
                this.creating = false;
                match created {
                    Ok(share) => {
                        this.copy(&share, cx);
                        this.shares.get_or_insert_with(Vec::new).insert(0, share);
                    }
                    Err(error) => this.problem = Some(error_text(cx, &error, "common:misc.errSave")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Abre «Editar nombres» en ese enlace (cierra el que hubiera abierto).
    fn edit_names(&mut self, share: &DocShare, window: &mut Window, cx: &mut Context<Self>) {
        let editor = cx.new(|cx| RosterEditor::new(share.id.clone(), share.roster.clone(), window, cx));
        let share_id = share.id.clone();
        let heard = cx.subscribe(&editor, move |this, _, event: &RosterEdit, cx| {
            if let RosterEdit::Saved(roster) = event {
                if let Some(share) = this.shares.as_mut().and_then(|shares| shares.iter_mut().find(|share| share.id == share_id)) {
                    share.roster = roster.clone();
                }
            }
            this.editing = None;
            cx.notify();
        });
        self.editing = Some((editor, heard));
        cx.notify();
    }

    /// Revoca un enlace, preguntando antes: quien ya lo tenga deja de poder
    /// abrir la página, y no tiene vuelta.
    fn revoke(&mut self, share_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let (title, body, confirm, cancel) =
            (tr(cx, "work:docShare.revokeTitle"), tr(cx, "work:docShare.revokeBody"), tr(cx, "work:docShare.revokeAction"), tr(cx, "common:action.cancel"));
        let answer = window.prompt(PromptLevel::Warning, &title, Some(&body), &[confirm.as_str(), cancel.as_str()], cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let Ok(revoked) = this.update(cx, |_, cx| {
                let id = share_id.clone();
                Backend::ask(cx, move |core| async move { core.doc_shares().revoke_share(&id).await })
            }) else {
                return;
            };
            let revoked = revoked.await;
            this.update(cx, |this, cx| {
                match revoked {
                    Ok(Ok(())) => {
                        if let Some(shares) = this.shares.as_mut() {
                            shares.retain(|share| share.id != share_id);
                        }
                    }
                    Ok(Err(error)) => this.problem = Some(error_text(cx, &error, "common:misc.errSave")),
                    Err(_) => {}
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn render_share(&self, share: &DocShare, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted) = (theme.border, theme.muted_foreground);
        let here = locale(cx);
        let when = cac_core::local_moment(&share.expires_at, here, &chrono::Local);
        let who = if share.created_by_name.trim().is_empty() { tr(cx, "work:docs.someone") } else { share.created_by_name.clone() };
        let line = cac_core::text_with(here, "work:docShare.line", &[("when", &when), ("who", &who)]);
        let (copy, revoke, names) = (share.clone(), share.id.clone(), share.clone());
        let id = &share.id;
        let meta = share_meta(share, here);
        let snapshot = Backend::snapshot(cx).read(cx);
        let (user_id, superadmin) = snapshot.session.as_ref().map(|session| (session.id.clone(), session.superadmin)).unwrap_or_default();
        let role = snapshot.orgs.current().map(|org| org.role.clone()).unwrap_or_default();
        let editable = names_button_offered(share, &user_id, &role, superadmin) && self.editing.as_ref().is_none_or(|(editor, _)| editor.read(cx).share_id() != share.id);
        div()
            .id(SharedString::from(format!("doc-share-link-{id}")))
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .px_3()
            .py_2()
            .aria_label(line.clone())
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().truncate().leading_sm().text_color(muted).child(line))
                    .child(div().id(SharedString::from(format!("doc-share-meta-{id}"))).truncate().leading_xs().text_color(muted).aria_label(meta.clone()).child(meta).test_support()),
            )
            .child(
                Button::new(SharedString::from(format!("doc-share-copy-{id}")))
                    .outline()
                    .small()
                    .icon(Icon::new(Lucide::Link2))
                    .tooltip(tr(cx, "work:docShare.copy"))
                    .on_click(cx.listener(move |this, _, _, cx| this.copy(&copy, cx))),
            )
            .when(editable, |row| {
                row.child(
                    Button::new(SharedString::from(format!("doc-share-names-{id}")))
                        .ghost()
                        .small()
                        .icon(Icon::new(Lucide::Users))
                        .tooltip(tr(cx, "work:docShare.editNames"))
                        .on_click(cx.listener(move |this, _, window, cx| this.edit_names(&names, window, cx))),
                )
            })
            .child(
                Button::new(SharedString::from(format!("doc-share-revoke-{id}")))
                    .ghost()
                    .small()
                    .icon(Icon::new(Lucide::Trash))
                    .label(tr(cx, "work:docShare.revoke"))
                    .on_click(cx.listener(move |this, _, window, cx| this.revoke(revoke.clone(), window, cx))),
            )
            .test_support()
            .into_any_element()
    }
}

/// «Editar nombres» sólo sale en un enlace de responder y a quien el servidor
/// dejaría cambiarlos.
fn names_button_offered(share: &DocShare, user_id: &str, role: &str, superadmin: bool) -> bool {
    share.accepts_answers() && share.can_edit_roster(user_id, role, superadmin)
}

impl Render for PageShare {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, foreground, muted, danger) = (theme.background, theme.foreground, theme.muted_foreground, theme.danger);
        let ttls: Vec<AnyElement> = cac_core::DOC_SHARE_TTLS
            .iter()
            .map(|(hours, key)| {
                let hours = *hours;
                Button::new(SharedString::from(format!("doc-share-ttl-{hours}")))
                    .outline()
                    .small()
                    .selected(self.ttl_hours == hours)
                    .label(tr(cx, key))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ttl_hours = hours;
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        let respond = self.mode == ShareMode::Respond;
        let modes: Vec<AnyElement> = [(ShareMode::Read, "read", "work:docPoints.modeRead"), (ShareMode::Respond, "respond", "work:docPoints.modeRespond")]
            .into_iter()
            .map(|(mode, name, key)| {
                Button::new(SharedString::from(format!("doc-share-mode-{name}")))
                    .outline()
                    .small()
                    .selected(self.mode == mode)
                    .label(tr(cx, key))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.mode = mode;
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        let seeing: Vec<AnyElement> = [(ShareSees::Link, "link", "work:docPoints.seesLink"), (ShareSees::Page, "page", "work:docPoints.seesPage")]
            .into_iter()
            .map(|(sees, name, key)| {
                Button::new(SharedString::from(format!("doc-share-sees-{name}")))
                    .outline()
                    .small()
                    .selected(self.sees == sees)
                    .label(tr(cx, key))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.sees = sees;
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        let names: Vec<AnyElement> = self
            .roster
            .iter()
            .enumerate()
            .map(|(at, name)| {
                let remove = cac_core::text_with(locale(cx), "work:docPoints.rosterRemove", &[("name", name)]);
                Button::new(SharedString::from(format!("doc-share-name-{at}")))
                    .outline()
                    .small()
                    .label(name.clone())
                    .icon(Icon::new(Lucide::X))
                    .tooltip(remove)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.roster.remove(at);
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        let label = |key: &str, cx: &App| div().leading_sm().font_weight(FontWeight::MEDIUM).child(tr(cx, key));
        let answers = respond.then(|| {
            div()
                .id("doc-share-answers")
                .flex()
                .flex_col()
                .gap_3()
                .child(div().flex().flex_col().gap_1p5().child(label("work:docPoints.audience", cx)).child(Input::new(&self.audience).id("doc-share-audience")))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(label("work:docPoints.roster", cx))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().flex_1().min_w_0().child(Input::new(&self.roster_input).id("doc-share-roster-input")))
                                .child(
                                    Button::new("doc-share-roster-add")
                                        .outline()
                                        .small()
                                        .label(tr(cx, "work:docPoints.rosterAdd"))
                                        .on_click(cx.listener(|this, _, window, cx| this.add_roster_name(window, cx))),
                                ),
                        )
                        .child(div().flex().flex_wrap().gap_1().children(names))
                        .child(div().leading_xs().text_color(muted).child(tr(cx, "work:docPoints.rosterNote"))),
                )
                .child(div().flex().flex_col().gap_1p5().child(label("work:docPoints.sees", cx)).child(div().flex().flex_wrap().gap_1().children(seeing)))
                .children(self.task.as_ref().map(|(_, title)| {
                    let said = cac_core::text_with(locale(cx), "work:docPoints.task", &[("title", title)]);
                    Button::new("doc-share-task")
                        .outline()
                        .small()
                        .selected(self.notify_task)
                        .label(said)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.notify_task = !this.notify_task;
                            cx.notify();
                        }))
                })
                .map(|button| div().flex().child(button)))
                .test_support()
        });
        let mut list: Vec<AnyElement> = Vec::new();
        for share in self.shares.clone().unwrap_or_default() {
            list.push(self.render_share(&share, cx));
            if let Some((editor, _)) = self.editing.as_ref().filter(|(editor, _)| editor.read(cx).share_id() == share.id) {
                list.push(editor.clone().into_any_element());
            }
        }
        let none_live = self.shares.as_ref().is_some_and(|shares| shares.is_empty());
        let dialog = div()
            .id("doc-share-link")
            .test_support()
            .relative()
            .w(px(DIALOG_WIDTH))
            .max_w_full()
            .max_h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_4()
            .p_4()
            .rounded(px(12.))
            .border_1()
            .border_color(foreground.opacity(0.1))
            .bg(background)
            .text_color(foreground)
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().text_size(px(16.)).line_height(px(16.)).font_weight(FontWeight::MEDIUM).child(tr(cx, "work:docShare.title")))
                    // Que abre también lo que cuelgue después no es obvio, y
                    // es lo que más importa saber antes de mandarlo.
                    .child(div().id("doc-share-scope").leading_sm().text_color(muted).child(tr(cx, "work:docShare.body")).test_support()),
            )
            .child(
                div().absolute().top_2().right_2().child(
                    Button::new("doc-share-dismiss")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Lucide::X))
                        .tooltip(tr(cx, "common:action.close"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(PageShareClosed))),
                ),
            )
            .child(div().flex().flex_col().gap_1p5().child(label("work:docPoints.mode", cx)).child(div().flex().flex_wrap().gap_1().children(modes)))
            .children(answers)
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(div().leading_sm().font_weight(FontWeight::MEDIUM).child(tr(cx, "work:docShare.validFor")))
                            .child(div().flex().gap_1().children(ttls)),
                    )
                    .child(
                        Button::new("doc-share-create")
                            .primary()
                            .icon(Icon::new(Lucide::Link2))
                            .label(tr(cx, if self.creating { "work:docShare.creating" } else { "work:docShare.create" }))
                            .loading(self.creating)
                            .disabled(self.creating)
                            .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
                    ),
            )
            .children(self.problem.clone().map(|problem| div().id("doc-share-problem").leading_xs().text_color(danger).aria_label(problem.clone()).child(problem).test_support()))
            .when(self.copied, |this| {
                let said = tr(cx, "work:docShare.copied");
                this.child(div().id("doc-share-copied").leading_xs().text_color(muted).aria_label(said.clone()).child(said).test_support())
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().leading_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(tr(cx, "work:docShare.live").to_uppercase()))
                    .when(self.shares.is_none(), |this| this.child(Spinner::new().color(muted)))
                    .when(none_live, |this| this.child(div().id("doc-share-none").leading_sm().text_color(muted).child(tr(cx, "work:docShare.none")).test_support()))
                    .children(list),
            );
        div()
            .id("doc-share-backdrop")
            .size_full()
            .track_focus(&self.focus)
            .occlude()
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.emit(PageShareClosed);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(PageShareClosed)))
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .bg(black().opacity(0.35))
            .child(dialog)
    }
}

#[cfg(test)]
mod tests {
    // Sin `use super::*`: el glob de `gpui_kit` trae su macro `test`.
    use super::{add_name, names_button_offered, share_meta, share_options};
    use cac_core::{ShareMode, ShareOptions, ShareSees};

    /// Un enlace de leer es el de siempre aunque se haya tecleado algo de
    /// responder; uno de responder lleva todo, con la audiencia recortada.
    ///
    /// Roturas que atrapa: mandar nombres, audiencia o tarea en un enlace de
    /// leer; no mandar `respond`; perder la audiencia, los nombres, qué ve o
    /// la tarea; no recortar la audiencia.
    #[test]
    fn only_a_link_to_reply_carries_what_was_typed() {
        let roster = vec!["Ana".to_string()];
        assert_eq!(share_options(ShareMode::Read, "Equipo", &roster, ShareSees::Page, Some("t1")), ShareOptions::default());
        assert_eq!(
            share_options(ShareMode::Respond, " Equipo ", &roster, ShareSees::Page, Some("t1")),
            ShareOptions { mode: ShareMode::Respond, roster, audience: "Equipo".into(), sees: ShareSees::Page, task_id: Some("t1".into()) }
        );
    }

    /// Los nombres se recortan, no se repiten (sin mirar mayúsculas), no
    /// entran en blanco y paran en el tope del servidor.
    ///
    /// Roturas que atrapa: aceptar el repetido en otra mayúscula, un nombre
    /// en blanco o el nombre 31.
    #[test]
    fn names_are_trimmed_unique_and_capped() {
        let mut roster = Vec::new();
        assert!(add_name(&mut roster, " Ana "));
        assert!(!add_name(&mut roster, "ANA"));
        assert!(!add_name(&mut roster, "   "));
        for n in 0..40 {
            add_name(&mut roster, &format!("p{n}"));
        }
        assert_eq!(roster.len(), cac_core::doc_responses::MAX_ROSTER_NAMES);
        assert_eq!(roster[0], "Ana");
    }

    /// Las cuentas de un enlace concuerdan con su número: «1 respuesta de 1
    /// persona» y «2 respuestas de 3 personas».
    ///
    /// Roturas que atrapa: el plural fijo en cualquiera de las dos cuentas;
    /// el singular fijo; las dos cuentas cambiadas de sitio.
    #[test]
    fn the_counts_of_a_link_agree_with_their_number() {
        let share = |responses: u32, people: u32| -> cac_core::DocShare {
            serde_json::from_value(serde_json::json!({
                "id": "s1", "pageId": "p1", "expiresAt": "2026-12-24T15:00:00Z", "createdBy": "u2", "createdByName": "Ana Ruiz", "link": "s1.firma",
                "mode": "respond", "responseCount": responses, "responderCount": people,
            }))
            .unwrap()
        };
        let here = cac_core::Locale::Es;
        assert_eq!(share_meta(&share(1, 1), here), "Responder · 1 respuesta de 1 persona");
        assert_eq!(share_meta(&share(2, 3), here), "Responder · 2 respuestas de 3 personas");
        assert_eq!(share_meta(&share(0, 0), here), "Responder · 0 respuestas de 0 personas");
    }

    /// El botón de nombres sale para quien creó el enlace (siendo miembro) y
    /// para un admin; no para otro miembro.
    ///
    /// Roturas que atrapa: ofrecerlo siempre; ignorar quién creó el enlace.
    #[test]
    fn the_names_button_is_for_the_creator_or_an_admin() {
        let share: cac_core::DocShare = serde_json::from_value(serde_json::json!({
            "id": "s1", "pageId": "p1", "expiresAt": "2026-12-24T15:00:00Z", "createdBy": "u1", "createdByName": "Ana Ruiz", "link": "s1.firma", "mode": "respond",
        }))
        .unwrap();
        assert!(names_button_offered(&share, "u1", "member", false));
        assert!(!names_button_offered(&share, "u2", "member", false));
        assert!(names_button_offered(&share, "u2", "admin", false));
    }
}
