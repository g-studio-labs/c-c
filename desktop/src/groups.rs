//! The two dialogs of a private group: «Nuevo grupo» and the group sheet.
//!
//! Who may do what, what is asked first and every phrase of a refusal come
//! from the core (`cac_core::dm_group`).

use std::future::Future;

use cac_core::task::Question;
use cac_core::{ApiError, Core, GroupMemberRow, Person};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::ask::question_dialog;
use crate::backend::Backend;
use crate::comms::{dialog_shell, DialogClosed};
use crate::lang::{error_text, locale, tr};
use crate::theme::Leading as _;

const LIST_HEIGHT: f32 = 240.;

/// Who was picked in a search box, and the search itself.
struct Picker {
    search: Entity<InputState>,
    chosen: Vec<Person>,
}

impl Picker {
    fn new<V: 'static>(window: &mut Window, cx: &mut Context<V>) -> Self {
        let placeholder = tr(cx, "common:last.findSomebody");
        Self { search: cx.new(|cx| InputState::new(window, cx).placeholder(placeholder)), chosen: Vec::new() }
    }

    fn query(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_string()
    }

    fn toggle(&mut self, person: &Person) {
        match self.chosen.iter().position(|chosen| chosen.id == person.id) {
            Some(at) => {
                self.chosen.remove(at);
            }
            None => self.chosen.push(person.clone()),
        }
    }

    /// Enter with something typed picks the first match and clears the box:
    /// it never sends with somebody half typed left out. `false` when there was
    /// nothing typed, so Enter means «go on».
    fn take_first<V: 'static>(&mut self, offered: Vec<Person>, window: &mut Window, cx: &mut Context<V>) -> bool {
        if self.query(cx).is_empty() {
            return false;
        }
        if let Some(person) = offered.first() {
            if !self.chosen.iter().any(|chosen| chosen.id == person.id) {
                self.chosen.push(person.clone());
            }
            self.search.update(cx, |search, cx| search.set_value("", window, cx));
        }
        true
    }

    fn ids(&self) -> Vec<String> {
        self.chosen.iter().map(|person| person.id.clone()).collect()
    }

    fn names(&self) -> Vec<String> {
        self.chosen.iter().map(|person| person.shown_name().to_string()).collect()
    }

    /// The box, the chosen ones and the people offered.
    fn render<V: 'static>(&self, offered: Vec<Person>, loaded: bool, toggle: fn(&mut V, &Person, &mut Context<V>), cx: &mut Context<V>) -> Div {
        let theme = cx.theme();
        let (muted, hover, border, primary) = (theme.muted_foreground, theme.accent, theme.border, theme.primary);
        let chips: Vec<AnyElement> = self
            .chosen
            .iter()
            .map(|person| {
                let (gone, name) = (person.clone(), person.shown_name().to_string());
                div()
                    .id(SharedString::from(format!("group-chosen-{}", person.id)))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_full()
                    .border_1()
                    .border_color(border)
                    .px_2()
                    .py_0p5()
                    .leading_xs()
                    .cursor_pointer()
                    .hover(move |style| style.bg(hover))
                    .on_click(cx.listener(move |this, _, _, cx| toggle(this, &gone, cx)))
                    .aria_label(name.clone())
                    .child(name)
                    .child(Icon::new(Lucide::X).size_3().text_color(muted))
                    .test_support()
                    .into_any_element()
            })
            .collect();
        let rows: Vec<AnyElement> = offered
            .iter()
            .map(|person| {
                let chosen = self.chosen.iter().any(|chosen| chosen.id == person.id);
                let (picked, name) = (person.clone(), person.shown_name().to_string());
                let handle = (name != person.username).then(|| format!("@{}", person.username));
                div()
                    .id(SharedString::from(format!("group-person-{}", person.id)))
                    .w_full()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .rounded(px(4.))
                    .px_2()
                    .py_1p5()
                    .leading_sm()
                    .cursor_pointer()
                    .hover(move |style| style.bg(hover))
                    .on_click(cx.listener(move |this, _, _, cx| toggle(this, &picked, cx)))
                    .aria_label(name.clone())
                    .aria_selected(chosen)
                    .child(div().size_4().flex_none().when(chosen, |this| this.child(Icon::new(Lucide::Check).size_4().text_color(primary))))
                    .child(div().min_w_0().truncate().child(name))
                    .children(handle.map(|handle| div().min_w_0().truncate().leading_xs().text_color(muted).child(handle)))
                    .test_support()
                    .into_any_element()
            })
            .collect();
        let nobody = loaded && rows.is_empty();
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .child(Input::new(&self.search).id("group-search").prefix(Icon::new(IconName::Search).size_3p5().text_color(muted)))
            .when(!chips.is_empty(), |this| this.child(div().flex().flex_wrap().gap_1().children(chips)))
            .when(nobody, |this| {
                this.child(div().id("group-nobody").px_2().py_1().leading_xs().text_color(muted).child(tr(cx, "common:misc.nobodyElse")).test_support())
            })
            .when(!rows.is_empty(), |this| this.child(div().id("group-people").max_h(px(LIST_HEIGHT)).overflow_y_scroll().flex().flex_col().gap_0p5().children(rows)))
    }
}

fn problem_line(problem: Option<&String>, cx: &App) -> Option<impl IntoElement> {
    let problem = problem?.clone();
    Some(div().id("group-problem").w_full().leading_xs().text_color(cx.theme().danger).aria_label(problem.clone()).child(problem).test_support())
}

fn note(id: &'static str, said: String, cx: &App) -> impl IntoElement {
    div().id(id).w_full().leading_xs().text_color(cx.theme().muted_foreground).aria_label(said.clone()).child(said).test_support()
}

fn footer(cx: &App, busy: bool, buttons: Vec<Button>) -> Div {
    let muted = cx.theme().muted_foreground;
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_end()
        .gap_2()
        .when(busy, |this| this.child(div().id("group-busy").flex_none().child(Spinner::new().color(muted)).test_support()))
        .children(buttons)
}

fn action(id: &'static str, label: String) -> Button {
    Button::new(id).small().h_8().px_3().label(label)
}

// ── «Nuevo grupo» ───────────────────────────────────────────────────────

pub struct NewGroup {
    name: Entity<InputState>,
    picker: Picker,
    org_id: Option<String>,
    busy: bool,
    problem: Option<String>,
    loaded: bool,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DialogClosed> for NewGroup {}

impl NewGroup {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = tr(cx, "chat:groupName");
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let picker = Picker::new(window, cx);
        name.update(cx, |name, cx| name.focus(window, cx));
        let on_name = cx.subscribe_in(&name, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.create(cx);
            }
        });
        let on_search = cx.subscribe_in(&picker.search, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                let offered = Backend::core(cx).comms().people(&this.picker.query(cx));
                if !this.picker.take_first(offered, window, cx) {
                    this.create(cx);
                }
                cx.notify();
            }
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        // The people are of one organization: moving to another closes it.
        let snapshot = Backend::snapshot(cx);
        let on_snapshot = cx.observe(&snapshot, |this, snapshot, cx| {
            if snapshot.read(cx).comms.org_id != this.org_id {
                cx.emit(DialogClosed);
            }
        });
        let org_id = snapshot.read(cx).comms.org_id.clone();
        let people = Backend::ask(cx, |core| async move { core.comms().load_people().await });
        cx.spawn(async move |this, cx| {
            let _ = people.await;
            this.update(cx, |this, cx| {
                this.loaded = true;
                cx.notify();
            })
            .ok();
        })
        .detach();
        Self { name, picker, org_id, busy: false, problem: None, loaded: false, focus: cx.focus_handle(), _subscriptions: vec![on_name, on_search, on_snapshot] }
    }

    fn toggle(&mut self, person: &Person, cx: &mut Context<Self>) {
        self.picker.toggle(person);
        self.problem = None;
        cx.notify();
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.problem = None;
        cx.notify();
        let (name, ids) = (self.name.read(cx).value().to_string(), self.picker.ids());
        let answer = Backend::ask(cx, move |core| async move { core.comms().create_group(&name, ids).await });
        cx.spawn(async move |this, cx| {
            let Ok(created) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.busy = false;
                match created {
                    Ok(_) => cx.emit(DialogClosed),
                    Err(error) => this.problem = Some(error_text(cx, &error, "chat:groupActionFailed")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl Render for NewGroup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let offered = Backend::core(cx).comms().people(&self.picker.query(cx));
        let people = self.picker.render(offered, self.loaded, Self::toggle, cx);
        let audience = (!self.picker.chosen.is_empty()).then(|| {
            let names = cac_core::voice::join_names(&self.picker.names(), locale(cx));
            note("group-audience", cac_core::text_with(locale(cx), "chat:groupAudience", &[("people", &names)]), cx)
        });
        let cancel = action("group-cancel", tr(cx, "chat:cancel")).outline().on_click(cx.listener(|_, _, _, cx| cx.emit(DialogClosed)));
        let create = action("group-create", tr(cx, "chat:groupCreate")).primary().disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.create(cx)));
        let mut body = vec![Input::new(&self.name).id("group-name").into_any_element(), people.into_any_element()];
        body.extend(audience.map(IntoElement::into_any_element));
        body.extend(problem_line(self.problem.as_ref(), cx).map(IntoElement::into_any_element));
        body.push(footer(cx, self.busy, vec![cancel, create]).into_any_element());
        dialog_shell("new-group", tr(cx, "chat:groupNew"), body, &self.focus, |_, _, cx| cx.emit(DialogClosed), cx)
    }
}

// ── The sheet of a group ────────────────────────────────────────────────

#[derive(PartialEq)]
enum Mode {
    People,
    Renaming,
    Adding,
}

/// What the question on screen is about.
enum Asked {
    Leave,
    Remove(String),
}

pub struct GroupSheetView {
    conversation_id: String,
    mode: Mode,
    rename: Entity<InputState>,
    picker: Picker,
    busy: bool,
    problem: Option<String>,
    loaded: bool,
    asking: Option<(Question, Asked)>,
    focus: FocusHandle,
    question_focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DialogClosed> for GroupSheetView {}

impl GroupSheetView {
    pub fn new(conversation_id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let rename = cx.new(|cx| InputState::new(window, cx));
        let picker = Picker::new(window, cx);
        let on_rename = cx.subscribe_in(&rename, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.save_name(window, cx);
            }
        });
        let on_search = cx.subscribe_in(&picker.search, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                let offered = this.candidates(cx);
                if !this.picker.take_first(offered, window, cx) {
                    this.add(window, cx);
                }
                cx.notify();
            }
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        // Out of the group, or looking at another organization: nothing left to show.
        let snapshot = Backend::snapshot(cx);
        let on_snapshot = cx.observe(&snapshot, |this, snapshot, cx| {
            if snapshot.read(cx).comms.directs.iter().any(|direct| direct.conversation_id == this.conversation_id) {
                cx.notify();
            } else {
                cx.emit(DialogClosed);
            }
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let id = conversation_id.clone();
        let loading = Backend::ask(cx, move |core| async move {
            let group = core.comms().load_group(&id).await;
            core.comms().load_people().await;
            group
        });
        cx.spawn(async move |this, cx| {
            let Ok(loaded) = loading.await else { return };
            this.update(cx, |this, cx| {
                this.loaded = true;
                if let Err(error) = loaded {
                    this.problem = Some(error_text(cx, &error, "chat:groupPeopleFailed"));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        Self {
            conversation_id,
            mode: Mode::People,
            rename,
            picker,
            busy: false,
            problem: None,
            loaded: false,
            asking: None,
            focus,
            question_focus: cx.focus_handle(),
            _subscriptions: vec![on_rename, on_search, on_snapshot],
        }
    }

    fn candidates(&self, cx: &App) -> Vec<Person> {
        Backend::core(cx).comms().group_candidates(&self.conversation_id, &self.picker.query(cx))
    }

    fn toggle(&mut self, person: &Person, cx: &mut Context<Self>) {
        self.picker.toggle(person);
        self.problem = None;
        cx.notify();
    }

    fn show(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        self.picker.chosen.clear();
        match mode {
            Mode::Renaming => {
                let name = Backend::core(cx).comms().group_sheet(&self.conversation_id, locale(cx)).map(|sheet| sheet.name).unwrap_or_default();
                self.rename.update(cx, |field, cx| {
                    field.set_value(name, window, cx);
                    field.focus(window, cx);
                });
            }
            Mode::Adding => self.picker.search.update(cx, |search, cx| {
                search.set_value("", window, cx);
                search.focus(window, cx);
            }),
            Mode::People => self.focus.focus(window, cx),
        }
        self.mode = mode;
        cx.notify();
    }

    /// Asks the server for a change. A refusal is said here; `then` runs when
    /// it was accepted.
    fn change<F, Fut>(&mut self, send: F, then: fn(&mut Self, &mut Window, &mut Context<Self>), window: &mut Window, cx: &mut Context<Self>)
    where
        F: FnOnce(Core, String) -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), ApiError>> + Send + 'static,
    {
        if self.busy {
            return;
        }
        self.busy = true;
        self.problem = None;
        cx.notify();
        let id = self.conversation_id.clone();
        let answer = Backend::ask(cx, move |core| send(core, id));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = answer.await else { return };
            this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match answer {
                    Ok(()) => then(this, window, cx),
                    Err(error) => this.problem = Some(error_text(cx, &error, "chat:groupActionFailed")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn back_to_people(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Mode::People, window, cx);
    }

    fn save_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.rename.read(cx).value().to_string();
        self.change(move |core, id| async move { core.comms().rename_group(&id, &name).await }, Self::back_to_people, window, cx);
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.picker.ids();
        self.change(move |core, id| async move { core.comms().add_to_group(&id, ids).await }, Self::back_to_people, window, cx);
    }

    fn ask(&mut self, asked: Asked, window: &mut Window, cx: &mut Context<Self>) {
        let comms = Backend::core(cx).comms();
        let question = match &asked {
            Asked::Leave => comms.leave_group_question(&self.conversation_id, locale(cx)),
            Asked::Remove(user) => comms.remove_from_group_question(&self.conversation_id, user, locale(cx)),
        };
        self.asking = Some((question, asked));
        self.problem = None;
        self.question_focus.focus(window, cx);
        cx.notify();
    }

    fn answer(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, asked)) = self.asking.take() else { return };
        self.focus.focus(window, cx);
        cx.notify();
        if !yes {
            return;
        }
        match asked {
            Asked::Leave => self.change(|core, id| async move { core.comms().leave_group(&id).await }, |_, _, cx| cx.emit(DialogClosed), window, cx),
            Asked::Remove(user) => self.change(move |core, id| async move { core.comms().remove_from_group(&id, &user).await }, |_, _, _| {}, window, cx),
        }
    }

    fn render_member(member: &GroupMemberRow, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, primary) = (theme.muted_foreground, theme.primary);
        let handle = (!member.me && member.name != member.username).then(|| format!("@{}", member.username));
        let owner = member.owner.then(|| {
            let said = tr(cx, "chat:groupOwner");
            div()
                .id(SharedString::from(format!("group-owner-{}", member.user_id)))
                .flex()
                .items_center()
                .gap_1()
                .leading_xs()
                .text_color(muted)
                .aria_label(said.clone())
                .child(Icon::new(Lucide::Crown).size_3().flex_none().text_color(primary))
                .child(said)
                .test_support()
        });
        let remove = member.can_remove.then(|| {
            let user = member.user_id.clone();
            Button::new(SharedString::from(format!("group-remove-{}", member.user_id)))
                .outline()
                .small()
                .label(tr(cx, "chat:groupRemove"))
                .on_click(cx.listener(move |this, _, window, cx| this.ask(Asked::Remove(user.clone()), window, cx)))
        });
        div()
            .id(SharedString::from(format!("group-member-{}", member.user_id)))
            .w_full()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .px_2()
            .py_1p5()
            .leading_sm()
            .aria_label(member.name.clone())
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap_2()
                            .child(div().min_w_0().truncate().child(member.name.clone()))
                            .children(handle.map(|handle| div().min_w_0().truncate().leading_xs().text_color(muted).child(handle))),
                    )
                    .children(owner),
            )
            .children(remove)
            .test_support()
            .into_any_element()
    }
}

impl Render for GroupSheetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sheet = Backend::core(cx).comms().group_sheet(&self.conversation_id, locale(cx));
        let name = sheet.as_ref().map(|sheet| sheet.name.clone()).unwrap_or_else(|| {
            let directs = &Backend::snapshot(cx).read(cx).comms.directs;
            directs.iter().find(|direct| direct.conversation_id == self.conversation_id).map(|direct| direct.shown_name().to_string()).unwrap_or_default()
        });
        let muted = cx.theme().muted_foreground;
        let mut body: Vec<AnyElement> = Vec::new();
        match self.mode {
            Mode::People => {
                if let Some(sheet) = &sheet {
                    let rename = Button::new("group-rename").ghost().small().icon(Icon::new(Lucide::Pencil)).label(tr(cx, "chat:groupRename"))
                        .on_click(cx.listener(|this, _, window, cx| this.show(Mode::Renaming, window, cx)));
                    body.push(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(div().id("group-count").leading_xs().text_color(muted).aria_label(sheet.count_label.clone()).child(sheet.count_label.clone()).test_support())
                            .child(rename)
                            .into_any_element(),
                    );
                    let members: Vec<AnyElement> = sheet.members.iter().map(|member| Self::render_member(member, cx)).collect();
                    body.push(div().id("group-members").max_h(px(LIST_HEIGHT)).overflow_y_scroll().flex().flex_col().children(members).into_any_element());
                } else if !self.loaded {
                    body.push(div().id("group-loading").flex().justify_center().py_4().child(Spinner::new().color(muted)).test_support().into_any_element());
                }
                body.extend(problem_line(self.problem.as_ref(), cx).map(IntoElement::into_any_element));
                if sheet.is_some() {
                    let leave = action("group-leave", tr(cx, "chat:groupLeave")).outline().danger().disabled(self.busy)
                        .on_click(cx.listener(|this, _, window, cx| this.ask(Asked::Leave, window, cx)));
                    let add = action("group-add", tr(cx, "chat:groupAddPeople")).primary().disabled(self.busy)
                        .on_click(cx.listener(|this, _, window, cx| this.show(Mode::Adding, window, cx)));
                    body.push(footer(cx, self.busy, vec![leave, add]).into_any_element());
                }
            }
            Mode::Renaming => {
                let cancel = action("group-cancel", tr(cx, "chat:cancel")).outline().on_click(cx.listener(|this, _, window, cx| this.back_to_people(window, cx)));
                let save = action("group-rename-save", tr(cx, "common:action.save")).primary().disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.save_name(window, cx)));
                body.push(Input::new(&self.rename).id("group-rename-name").into_any_element());
                body.extend(problem_line(self.problem.as_ref(), cx).map(IntoElement::into_any_element));
                body.push(footer(cx, self.busy, vec![cancel, save]).into_any_element());
            }
            Mode::Adding => {
                let offered = self.candidates(cx);
                body.push(self.picker.render(offered, self.loaded, Self::toggle, cx).into_any_element());
                if !self.picker.chosen.is_empty() {
                    body.push(note("group-audience", tr(cx, "chat:groupAddAudience"), cx).into_any_element());
                }
                body.extend(problem_line(self.problem.as_ref(), cx).map(IntoElement::into_any_element));
                let cancel = action("group-cancel", tr(cx, "chat:cancel")).outline().on_click(cx.listener(|this, _, window, cx| this.back_to_people(window, cx)));
                let add = action("group-add-confirm", tr(cx, "chat:groupAddPeople")).primary().disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.add(window, cx)));
                body.push(footer(cx, self.busy, vec![cancel, add]).into_any_element());
            }
        }
        let question = self.asking.as_ref().map(|(question, _)| {
            let view = cx.entity().downgrade();
            let answer = move |yes: bool, window: &mut Window, cx: &mut App| {
                let _ = view.update(cx, |this, cx| this.answer(yes, window, cx));
            };
            question_dialog("group-ask", question.clone(), &self.question_focus, answer, window, cx).into_any_element()
        });
        body.extend(question);
        // Escape steps back from renaming or adding before it closes.
        dialog_shell("group-sheet", name, body, &self.focus, |this: &mut Self, window, cx| {
            if this.mode == Mode::People {
                cx.emit(DialogClosed);
            } else {
                this.back_to_people(window, cx);
            }
        }, cx)
    }
}
