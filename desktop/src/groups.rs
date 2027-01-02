//! The two dialogs of a private group: «Nuevo grupo» and the group sheet.
//!
//! Who may do what, what is asked first and every phrase of a refusal come
//! from the core (`cac_core::dm_group`).

use cac_core::task::Question;
use cac_core::{GroupMemberRow, Person};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::ask::question_dialog;
use crate::backend::Backend;
use crate::comms::{dialog_shell, people_failed, DialogClosed, PeopleState};
use crate::group_work::{names, Ended, GroupChange, GroupWork};
use crate::lang::{error_text, locale, tr};
use crate::theme::Leading as _;

const LIST_HEIGHT: f32 = 240.;

/// Who was picked in a search box, and the search itself.
struct Picker {
    search: Entity<InputState>,
    chosen: Vec<Person>,
}

impl Picker {
    fn new<V: 'static>(chosen: Vec<Person>, window: &mut Window, cx: &mut Context<V>) -> Self {
        let placeholder = tr(cx, "common:last.findSomebody");
        Self { search: cx.new(|cx| InputState::new(window, cx).placeholder(placeholder)), chosen }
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

    /// The box, the chosen ones and the people offered. While `busy`, what was
    /// chosen is on its way and nothing of it can be changed.
    fn render<V: PicksPeople>(&self, offered: Vec<Person>, state: PeopleState, busy: bool, cx: &mut Context<V>) -> Div {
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
                    .map(|this| {
                        if busy {
                            return this.opacity(0.5);
                        }
                        this.cursor_pointer().hover(move |style| style.bg(hover)).on_click(cx.listener(move |this, _, _, cx| this.toggle(&gone, cx)))
                    })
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
                    .map(|this| {
                        if busy {
                            return this.opacity(0.5);
                        }
                        this.cursor_pointer().hover(move |style| style.bg(hover)).on_click(cx.listener(move |this, _, _, cx| this.toggle(&picked, cx)))
                    })
                    .aria_label(name.clone())
                    .aria_selected(chosen)
                    .child(div().size_4().flex_none().when(chosen, |this| this.child(Icon::new(Lucide::Check).size_4().text_color(primary))))
                    .child(div().min_w_0().truncate().child(name))
                    .children(handle.map(|handle| div().min_w_0().truncate().leading_xs().text_color(muted).child(handle)))
                    .test_support()
                    .into_any_element()
            })
            .collect();
        let nobody = state == PeopleState::Loaded && rows.is_empty();
        let failed = (state == PeopleState::Failed && rows.is_empty()).then(|| people_failed(V::load_people, cx));
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .child(Input::new(&self.search).id("group-search").disabled(busy).prefix(Icon::new(IconName::Search).size_3p5().text_color(muted)))
            .when(!chips.is_empty(), |this| this.child(div().flex().flex_wrap().gap_1().children(chips)))
            .when(nobody, |this| {
                this.child(div().id("group-nobody").px_2().py_1().leading_xs().text_color(muted).child(tr(cx, "common:misc.nobodyElse")).test_support())
            })
            .children(failed)
            .when(!rows.is_empty(), |this| this.child(div().id("group-people").max_h(px(LIST_HEIGHT)).overflow_y_scroll().flex().flex_col().gap_0p5().children(rows)))
    }
}

/// A dialog with a [`Picker`].
trait PicksPeople: 'static + Sized {
    fn toggle(&mut self, person: &Person, cx: &mut Context<Self>);
    /// Brings the people offered, again if they could not be read.
    fn load_people(&mut self, cx: &mut Context<Self>);
}

fn problem_line(problem: Option<String>, cx: &App) -> Option<impl IntoElement> {
    let problem = problem?;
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

/// What failed in a group with no dialog in front to say it. It stays until it
/// is closed: whoever asked is somewhere else.
pub(crate) fn failure_notice(work: &Entity<GroupWork>, cx: &App) -> Option<AnyElement> {
    let (id, said) = work.read(cx).unsaid(cx)?;
    let theme = cx.theme();
    let work = work.clone();
    Some(
        div().absolute().top(px(104.)).left_0().right_0().px_4().flex().justify_center().child(
            div()
                .id("group-notice")
                .occlude()
                .max_w(px(460.))
                .flex()
                .items_start()
                .gap_2()
                .px_3()
                .py_2()
                .rounded(px(8.))
                .border_1()
                .border_color(theme.border)
                .bg(theme.popover)
                .text_color(theme.foreground)
                .shadow_lg()
                .leading_sm()
                .aria_label(said.clone())
                .child(Icon::new(Lucide::TriangleAlert).size_4().flex_none().mt(px(2.)).text_color(theme.warning))
                .child(div().min_w_0().flex_1().child(said))
                .child(
                    Button::new("group-notice-close")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Lucide::X))
                        .tooltip(tr(cx, "common:action.close"))
                        .on_click(move |_, _, cx| work.update(cx, |work, cx| work.dismiss(id, cx))),
                )
                .test_support(),
        )
        .into_any_element(),
    )
}

// ── «Nuevo grupo» ───────────────────────────────────────────────────────

pub struct NewGroup {
    work: Entity<GroupWork>,
    name: Entity<InputState>,
    picker: Picker,
    org_id: String,
    people: PeopleState,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DialogClosed> for NewGroup {}

impl NewGroup {
    /// With what was last written in the one still being created, or that failed.
    pub(crate) fn new(org_id: String, work: Entity<GroupWork>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (written, chosen) = work.read(cx).new_group(&org_id).map(|task| (task.name.clone(), task.people.clone())).unwrap_or_default();
        let busy = work.read(cx).is_creating(&org_id);
        let placeholder = tr(cx, "chat:groupName");
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(written));
        let picker = Picker::new(chosen, window, cx);
        let focus = cx.focus_handle();
        if busy {
            focus.focus(window, cx);
        } else {
            name.update(cx, |name, cx| name.focus(window, cx));
        }
        let on_name = cx.subscribe_in(&name, window, |this, _, event: &InputEvent, window, cx| {
            match event {
                InputEvent::PressEnter { .. } => this.create(window, cx),
                InputEvent::Change => this.keep_written(cx),
                _ => {}
            }
        });
        let on_search = cx.subscribe_in(&picker.search, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                let offered = Backend::core(cx).comms().people(&this.picker.query(cx));
                if this.picker.take_first(offered, window, cx) {
                    this.keep_written(cx);
                } else {
                    this.create(window, cx);
                }
                cx.notify();
            }
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        // The people are of one organization: moving to another closes it.
        let snapshot = Backend::snapshot(cx);
        let on_snapshot = cx.observe(&snapshot, |this, snapshot, cx| {
            if snapshot.read(cx).comms.org_id.as_ref() != Some(&this.org_id) {
                cx.emit(DialogClosed);
            }
        });
        let on_work = cx.observe(&work, |_, _, cx| cx.notify());
        let on_ended = cx.subscribe_in(&work, window, |this, _, ended: &Ended, window, cx| {
            if ended.org_id.as_ref() != Some(&this.org_id) {
                return;
            }
            if ended.ok {
                cx.emit(DialogClosed);
            } else {
                this.name.update(cx, |name, cx| name.focus(window, cx));
            }
        });
        let mut dialog = Self { work, name, picker, org_id, people: PeopleState::Loading, focus, _subscriptions: vec![on_name, on_search, on_snapshot, on_work, on_ended] };
        dialog.load_people(cx);
        dialog
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (org_id, name, people) = (self.org_id.clone(), self.name.read(cx).value().to_string(), self.picker.chosen.clone());
        self.work.update(cx, |work, cx| work.create(org_id, name, people, cx));
        // The fields go inactive: Escape is still for the dialog.
        self.focus.focus(window, cx);
    }

    fn keep_written(&mut self, cx: &mut Context<Self>) {
        let (name, people) = (self.name.read(cx).value().to_string(), self.picker.chosen.clone());
        self.work.update(cx, |work, _| work.rewrite_new(&self.org_id, name, people));
    }

    fn give_up(&mut self, cx: &mut Context<Self>) {
        let org_id = self.org_id.clone();
        self.work.update(cx, |work, cx| work.discard_new(&org_id, cx));
        cx.emit(DialogClosed);
    }
}

impl PicksPeople for NewGroup {
    fn toggle(&mut self, person: &Person, cx: &mut Context<Self>) {
        self.picker.toggle(person);
        self.keep_written(cx);
        let org_id = self.org_id.clone();
        self.work.update(cx, |work, cx| work.read_new(&org_id, cx));
        cx.notify();
    }

    fn load_people(&mut self, cx: &mut Context<Self>) {
        PeopleState::load(cx, |this, state| this.people = state);
    }
}

impl Render for NewGroup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.work.read(cx).is_creating(&self.org_id);
        let problem = self.work.read(cx).new_group_problem(&self.org_id, cx);
        let offered = Backend::core(cx).comms().people(&self.picker.query(cx));
        let people = self.picker.render(offered, self.people, busy, cx);
        let audience = (!self.picker.chosen.is_empty()).then(|| {
            let mut everyone = vec![tr(cx, "chat:groupAudienceYou")];
            everyone.extend(names(&self.picker.chosen));
            let everyone = cac_core::voice::join_names(&everyone, locale(cx));
            note("group-audience", cac_core::text_with(locale(cx), "chat:groupAudience", &[("people", &everyone)]), cx)
        });
        let cancel = action("group-cancel", tr(cx, "chat:cancel")).outline().on_click(cx.listener(|this, _, _, cx| this.give_up(cx)));
        let create = action("group-create", tr(cx, "chat:groupCreate")).primary().disabled(busy).on_click(cx.listener(|this, _, window, cx| this.create(window, cx)));
        let mut body = vec![Input::new(&self.name).id("group-name").disabled(busy).into_any_element(), people.into_any_element()];
        body.extend(audience.map(IntoElement::into_any_element));
        body.extend(problem_line(problem, cx).map(IntoElement::into_any_element));
        body.push(footer(cx, busy, vec![cancel, create]).into_any_element());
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

pub struct GroupSheetView {
    work: Entity<GroupWork>,
    conversation_id: String,
    mode: Mode,
    /// What the screen in front asked for: another's answer does not move it.
    sent: Option<u64>,
    rename: Entity<InputState>,
    picker: Picker,
    /// Why the group could not be read.
    problem: Option<String>,
    loaded: bool,
    people: PeopleState,
    asking: Option<(Question, GroupChange)>,
    focus: FocusHandle,
    question_focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DialogClosed> for GroupSheetView {}

impl GroupSheetView {
    pub(crate) fn new(conversation_id: String, work: Entity<GroupWork>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let rename = cx.new(|cx| InputState::new(window, cx));
        let picker = Picker::new(Vec::new(), window, cx);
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
        let on_work = cx.observe(&work, |_, _, cx| cx.notify());
        let on_ended = cx.subscribe_in(&work, window, |this, _, ended: &Ended, window, cx| {
            if this.sent == Some(ended.id) {
                this.answered(ended.ok, window, cx);
            }
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let id = conversation_id.clone();
        let loading = Backend::ask(cx, move |core| async move { core.comms().load_group(&id).await });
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
        let mut sheet = Self {
            work,
            conversation_id,
            mode: Mode::People,
            sent: None,
            rename,
            picker,
            problem: None,
            loaded: false,
            people: PeopleState::Loading,
            asking: None,
            focus,
            question_focus: cx.focus_handle(),
            _subscriptions: vec![on_rename, on_search, on_snapshot, on_work, on_ended],
        };
        sheet.load_people(cx);
        sheet
    }

    fn candidates(&self, cx: &App) -> Vec<Person> {
        Backend::core(cx).comms().group_candidates(&self.conversation_id, &self.picker.query(cx))
    }

    /// The failure on screen was read.
    fn forget_problem(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        let id = self.conversation_id.clone();
        self.work.update(cx, |work, cx| work.forget(&id, cx));
    }

    fn show(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_problem(cx);
        self.sent = None;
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

    fn send(&mut self, change: GroupChange, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.conversation_id.clone();
        if let Some(sent) = self.work.update(cx, |work, cx| work.change(id, change, cx)) {
            self.sent = Some(sent);
            self.problem = None;
        }
        // The fields go inactive: Escape is still for the dialog.
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn answered(&mut self, ok: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.mode {
            _ if ok => self.show(Mode::People, window, cx),
            Mode::Renaming => self.rename.update(cx, |field, cx| field.focus(window, cx)),
            Mode::Adding => self.picker.search.update(cx, |search, cx| search.focus(window, cx)),
            Mode::People => {}
        }
    }

    fn back_to_people(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Mode::People, window, cx);
    }

    fn save_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.rename.read(cx).value().to_string();
        self.send(GroupChange::Rename(name), window, cx);
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send(GroupChange::Add(self.picker.chosen.clone()), window, cx);
    }

    /// Only with nothing on its way, and nothing else can be asked for while it
    /// is on screen: what is confirmed is always sent.
    fn ask(&mut self, change: GroupChange, window: &mut Window, cx: &mut Context<Self>) {
        let comms = Backend::core(cx).comms();
        let question = match &change {
            GroupChange::Remove { user_id, .. } => comms.remove_from_group_question(&self.conversation_id, user_id, locale(cx)),
            _ => comms.leave_group_question(&self.conversation_id, locale(cx)),
        };
        self.forget_problem(cx);
        self.asking = Some((question, change));
        self.question_focus.focus(window, cx);
        cx.notify();
    }

    fn answer(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, change)) = self.asking.take() else { return };
        self.focus.focus(window, cx);
        cx.notify();
        if yes {
            self.send(change, window, cx);
        }
    }

    fn render_member(member: &GroupMemberRow, busy: bool, cx: &mut Context<Self>) -> AnyElement {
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
            let (user_id, name) = (member.user_id.clone(), member.name.clone());
            Button::new(SharedString::from(format!("group-remove-{}", member.user_id)))
                .outline()
                .small()
                .label(tr(cx, "chat:groupRemove"))
                .disabled(busy)
                .on_click(cx.listener(move |this, _, window, cx| this.ask(GroupChange::Remove { user_id: user_id.clone(), name: name.clone() }, window, cx)))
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

impl PicksPeople for GroupSheetView {
    fn toggle(&mut self, person: &Person, cx: &mut Context<Self>) {
        self.picker.toggle(person);
        self.forget_problem(cx);
        cx.notify();
    }

    fn load_people(&mut self, cx: &mut Context<Self>) {
        PeopleState::load(cx, |this, state| this.people = state);
    }
}

impl Render for GroupSheetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The question takes the place of the sheet: underneath, its edges showed.
        if let Some((question, _)) = &self.asking {
            let view = cx.entity().downgrade();
            let answer = move |yes: bool, window: &mut Window, cx: &mut App| {
                let _ = view.update(cx, |this, cx| this.answer(yes, window, cx));
            };
            return question_dialog("group-ask", question.clone(), &self.question_focus, answer, window, cx).into_any_element();
        }
        let busy = self.work.read(cx).is_changing(&self.conversation_id);
        let problem = self.work.read(cx).change_problem(&self.conversation_id, self.sent, cx).or_else(|| self.problem.clone());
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
                    let rename = Button::new("group-rename").ghost().small().icon(Icon::new(Lucide::Pencil)).label(tr(cx, "chat:groupRename")).disabled(busy)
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
                    let members: Vec<AnyElement> = sheet.members.iter().map(|member| Self::render_member(member, busy, cx)).collect();
                    body.push(div().id("group-members").max_h(px(LIST_HEIGHT)).overflow_y_scroll().flex().flex_col().children(members).into_any_element());
                } else if !self.loaded {
                    body.push(div().id("group-loading").flex().justify_center().py_4().child(Spinner::new().color(muted)).test_support().into_any_element());
                }
                body.extend(problem_line(problem, cx).map(IntoElement::into_any_element));
                if sheet.is_some() {
                    let leave = action("group-leave", tr(cx, "chat:groupLeave")).outline().danger().disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| this.ask(GroupChange::Leave, window, cx)));
                    let add = action("group-add", tr(cx, "chat:groupAddPeople")).primary().disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| this.show(Mode::Adding, window, cx)));
                    body.push(footer(cx, busy, vec![leave, add]).into_any_element());
                }
            }
            Mode::Renaming => {
                let cancel = action("group-cancel", tr(cx, "chat:cancel")).outline().on_click(cx.listener(|this, _, window, cx| this.back_to_people(window, cx)));
                let save = action("group-rename-save", tr(cx, "common:action.save")).primary().disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.save_name(window, cx)));
                body.push(Input::new(&self.rename).id("group-rename-name").disabled(busy).into_any_element());
                body.extend(problem_line(problem, cx).map(IntoElement::into_any_element));
                body.push(footer(cx, busy, vec![cancel, save]).into_any_element());
            }
            Mode::Adding => {
                let offered = self.candidates(cx);
                body.push(self.picker.render(offered, self.people, busy, cx).into_any_element());
                if !self.picker.chosen.is_empty() {
                    body.push(note("group-audience", tr(cx, "chat:groupAddAudience"), cx).into_any_element());
                }
                body.extend(problem_line(problem, cx).map(IntoElement::into_any_element));
                let cancel = action("group-cancel", tr(cx, "chat:cancel")).outline().on_click(cx.listener(|this, _, window, cx| this.back_to_people(window, cx)));
                let add = action("group-add-confirm", tr(cx, "chat:groupAddPeople")).primary().disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.add(window, cx)));
                body.push(footer(cx, busy, vec![cancel, add]).into_any_element());
            }
        }
        // Escape steps back from renaming or adding before it closes.
        dialog_shell("group-sheet", name, body, &self.focus, |this: &mut Self, window, cx| {
            if this.mode == Mode::People {
                cx.emit(DialogClosed);
            } else {
                this.back_to_people(window, cx);
            }
        }, cx)
        .into_any_element()
    }
}
