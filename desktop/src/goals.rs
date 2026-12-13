//! «Metas» (command-and-control-606): lo que se ve de una meta en la app
//! nativa. Una lista por espacio, la meta con su objetivo, su criterio y sus
//! contratos, y una fila por pieza que dice quién la tiene, su PR y su último
//! veredicto.
//!
//! Qué se dice de cada cosa lo decide el core (`cac_core::goals`); aquí se
//! pinta y se pide. «Activar» es de quien es dueño de la meta, **en persona**:
//! desde la app nunca va con un token, y por eso la confirmación lo dice.

use cac_core::{
    budget_line, can_offer_activate, holder_line, lease_line, piece_state, piece_state_phrase, pr_line, progress_line, status_phrase, text_count, text_with, verdict_failed, verdict_line, Goal,
    GoalDetail, GoalPiece, OrgMember, PieceState, SpaceGoals,
};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{error_text, locale, tr};
use crate::theme::Leading as _;

pub struct GoalsView {
    /// Las metas de cada espacio; `None` mientras llegan.
    spaces: Option<Vec<SpaceGoals>>,
    /// De qué organización es lo que se ve: cambiar de organización lo suelta.
    org_id: Option<String>,
    problem: Option<String>,
    /// La meta abierta (su id o su ref) y su detalle cuando llega.
    selected: Option<String>,
    detail: Option<GoalDetail>,
    detail_problem: Option<String>,
    /// Para decir quién revisa: los miembros por su id.
    members: Vec<OrgMember>,
    /// Se está preguntando si activarla.
    confirming: bool,
    activating: bool,
    activate_problem: Option<String>,
}

impl GoalsView {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self { spaces: None, org_id: None, problem: None, selected: None, detail: None, detail_problem: None, members: Vec::new(), confirming: false, activating: false, activate_problem: None }
    }

    /// Se abre la pantalla (desde el panel o un enlace): con la meta que
    /// nombra el enlace abierta, o con la lista. Se vuelve a pedir todo: lo
    /// pudo cambiar cualquiera.
    pub fn reopened(&mut self, goal: Option<String>, cx: &mut Context<Self>) {
        self.selected = goal.clone();
        self.detail = None;
        self.detail_problem = None;
        self.close_question();
        self.load(cx);
        if let Some(goal) = goal {
            self.load_detail(goal, cx);
        }
        cx.notify();
    }

    fn close_question(&mut self) {
        self.confirming = false;
        self.activating = false;
        self.activate_problem = None;
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let snapshot = Backend::snapshot(cx).read(cx);
        let org = snapshot.orgs.current_org_id.clone();
        if self.org_id != org {
            self.spaces = None;
            self.org_id = org.clone();
        }
        let Some(org) = org else { return };
        let spaces = snapshot.tree.spaces.clone();
        let answer = Backend::ask(cx, move |core| async move {
            let (found, failure) = core.goals().in_spaces(&spaces).await;
            let members = core.orgs().members(&org).await.unwrap_or_default();
            (found, failure, members)
        });
        cx.spawn(async move |this, cx| {
            let Ok((found, failure, members)) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.spaces = Some(found);
                this.members = members;
                // Si ningún espacio se leyó es un fallo de cargar; si sólo faltan
                // algunos, se dice que faltan (lo demás se ve).
                let some_found = this.spaces.as_ref().is_some_and(|spaces| !spaces.is_empty());
                this.problem = failure.map(|error| if some_found { tr(cx, "work:goals.someFailed") } else { error_text(cx, &error, "work:goals.errLoad") });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn load_detail(&mut self, goal: String, cx: &mut Context<Self>) {
        let asked = goal.clone();
        let answer = Backend::ask(cx, move |core| async move { core.goals().detail(&asked).await });
        cx.spawn(async move |this, cx| {
            let Ok(detail) = answer.await else { return };
            this.update(cx, |this, cx| {
                // Otra meta se abrió mientras tanto: ésta ya no es la que se mira.
                if this.selected.as_deref() != Some(goal.as_str()) {
                    return;
                }
                match detail {
                    Ok(detail) => {
                        this.detail = Some(detail);
                        this.detail_problem = None;
                    }
                    Err(error) => this.detail_problem = Some(error_text(cx, &error, "work:goals.errLoad")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn open_goal(&mut self, goal: String, cx: &mut Context<Self>) {
        self.selected = Some(goal.clone());
        self.detail = None;
        self.detail_problem = None;
        self.close_question();
        self.load_detail(goal, cx);
        cx.notify();
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        self.detail = None;
        self.close_question();
        self.load(cx);
        cx.notify();
    }

    fn activate(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.detail.as_ref().map(|detail| detail.goal.id.clone()) else { return };
        if self.activating {
            return;
        }
        self.activating = true;
        self.activate_problem = None;
        let answer = Backend::ask(cx, move |core| async move { core.goals().activate(&id).await });
        cx.spawn(async move |this, cx| {
            let Ok(done) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.activating = false;
                match done {
                    Ok(detail) => {
                        this.confirming = false;
                        this.detail = Some(detail);
                    }
                    // `goal-not-ready` dice qué falta; otro fallo, su frase.
                    Err(error) => {
                        this.activate_problem = Some(cac_core::not_ready_phrase(&error, locale(cx)).unwrap_or_else(|| error_text(cx, &error, "work:goals.errActivate")))
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn me(cx: &App) -> String {
        Backend::snapshot(cx).read(cx).session.as_ref().map(|session| session.id.clone()).unwrap_or_default()
    }

    fn reviewer_name(&self, user_id: &str) -> Option<String> {
        if user_id.is_empty() {
            return None;
        }
        self.members.iter().find(|member| member.user_id == user_id).map(|member| member.name.clone().filter(|name| !name.is_empty()).unwrap_or_else(|| member.username.clone()))
    }
}

/// Un rótulo de sección, como los de la hoja de una tarea.
fn heading(text: String, cx: &App) -> Div {
    div().flex_none().leading_xs().font_weight(FontWeight::MEDIUM).text_color(cx.theme().muted_foreground).child(text.to_uppercase())
}

/// Una pastilla de texto corto (el estado de una meta o de una pieza).
fn pill(id: SharedString, text: String, tone: Hsla) -> impl IntoElement {
    div()
        .id(id)
        .flex_none()
        .px_2()
        .py_0p5()
        .rounded(px(6.))
        .bg(tone.opacity(0.15))
        .border_1()
        .border_color(tone.opacity(0.2))
        .leading_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(tone)
        .aria_label(text.clone())
        .child(text)
        .test_support()
}

/// Un dato suelto de una tarjeta, con su texto dicho también para quien no lo ve.
fn fact(id: String, text: String) -> impl IntoElement {
    div().id(SharedString::from(id)).aria_label(text.clone()).child(text).test_support()
}

fn goal_tone(status: &str, cx: &App) -> Hsla {
    let theme = cx.theme();
    match status {
        "active" => theme.primary,
        "done" => theme.success,
        "abandoned" => theme.danger,
        _ => theme.muted_foreground,
    }
}

fn piece_tone(piece: &GoalPiece, cx: &App) -> Hsla {
    let theme = cx.theme();
    match piece_state(piece) {
        PieceState::Done => theme.success,
        PieceState::InProgress => theme.primary,
        PieceState::Ready => theme.primary,
        PieceState::Blocked(_) | PieceState::Manual => theme.warning,
        PieceState::Closed => theme.muted_foreground,
    }
}

/// La barra de lo gastado: se topa en el 100 %, la cifra de al lado no.
fn bar(id: SharedString, percent: u32, tone: Hsla, cx: &App) -> impl IntoElement {
    let track = cx.theme().border;
    div()
        .id(id)
        .w_full()
        .h(px(4.))
        .rounded_full()
        .bg(track)
        .overflow_hidden()
        .child(div().h_full().w(relative(percent.min(100) as f32 / 100.)).rounded_full().bg(tone))
        .test_support()
}

impl GoalsView {
    fn render_card(&self, goal: &Goal, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, border, card_bg, primary) = (theme.muted_foreground, theme.border, theme.group_box, theme.primary);
        let here = locale(cx);
        let id = goal.id.clone();
        let tone = goal_tone(&goal.status, cx);
        div()
            .id(SharedString::from(format!("goals-goal-{}", goal.id)))
            .flex()
            .flex_col()
            .gap_2()
            .px_3p5()
            .py_3()
            .rounded(px(12.))
            .border_1()
            .border_color(border)
            .bg(card_bg)
            .cursor_pointer()
            .hover(move |style| style.border_color(primary.opacity(0.5)))
            .test_support()
            .on_click(cx.listener(move |this, _, _, cx| this.open_goal(id.clone(), cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(goal.title.clone()))
                    .child(div().flex_none().leading_xs().text_color(muted).child(goal.reference.clone()))
                    .child(pill(SharedString::from(format!("goals-status-{}", goal.id)), status_phrase(&goal.status, here), tone)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x_3()
                    .leading_xs()
                    .text_color(muted)
                    .child(fact(format!("goals-owner-{}", goal.id), text_with(here, "work:goals.owner", &[("name", &goal.owner_name)])))
                    .child(fact(format!("goals-progress-{}", goal.id), progress_line(&goal.progress, here)))
                    .child(fact(format!("goals-budget-{}", goal.id), budget_line(goal, here))),
            )
            .child(bar(SharedString::from(format!("goals-bar-{}", goal.id)), u32::from(goal.progress.percent()), theme.success, cx))
    }

    fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let body: Vec<AnyElement> = match &self.spaces {
            None => vec![div().id("goals-loading").text_color(muted).child(tr(cx, "work:goals.loading")).test_support().into_any_element()],
            Some(spaces) if spaces.is_empty() => vec![div()
                .id("goals-none")
                .px_3()
                .py_8()
                .rounded(px(12.))
                .border_1()
                .border_dashed()
                .border_color(border)
                .text_center()
                .text_color(muted)
                .child(tr(cx, "work:goals.none"))
                .test_support()
                .into_any_element()],
            Some(spaces) => spaces
                .iter()
                .map(|space| {
                    div()
                        .id(SharedString::from(format!("goals-space-{}", space.space_id)))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(heading(space.space_name.clone(), cx))
                        .children(space.goals.iter().map(|goal| self.render_card(goal, cx)))
                        .test_support()
                        .into_any_element()
                })
                .collect(),
        };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().max_w(px(660.)).leading_xs().text_color(muted).child(tr(cx, "work:goals.lead")))
            .children(self.problem.clone().map(|problem| div().id("goals-problem").leading_xs().text_color(cx.theme().danger).child(problem).test_support()))
            .children(body)
            .into_any_element()
    }

    /// Una fila de pieza. Con PR dice cuál y cómo va; sin PR lo dice, que una
    /// pieza en curso sin PR es justo lo que alguien quiere saber.
    fn render_piece(&self, piece: &GoalPiece, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, border, card_bg, danger, success) = (theme.muted_foreground, theme.border, theme.group_box, theme.danger, theme.success);
        let here = locale(cx);
        let id = &piece.id;
        let holder = holder_line(piece, here);
        let tone = piece_tone(piece, cx);
        let lease = lease_line(piece, chrono::Utc::now(), here);
        let reviewer = self.reviewer_name(&piece.reviewer_user_id);
        let label = |key: &str| tr(cx, key);
        let line = |text: String, id: String| div().id(SharedString::from(id)).leading_xs().text_color(muted).aria_label(text.clone()).child(text).test_support();
        div()
            .id(SharedString::from(format!("goal-piece-{id}")))
            .flex()
            .flex_col()
            .gap_1()
            .px_3p5()
            .py_2p5()
            .rounded(px(12.))
            .border_1()
            .border_color(border)
            .bg(card_bg)
            .test_support()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(piece.title.clone()))
                    .when(!piece.reference.is_empty(), |this| this.child(div().flex_none().leading_xs().text_color(muted).font_family(cx.theme().mono_font_family.clone()).child(piece.reference.clone())))
                    .child(pill(SharedString::from(format!("goal-piece-state-{id}")), piece_state_phrase(piece, here), tone)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x_3()
                    .gap_y_0p5()
                    .child(
                        div()
                            .id(SharedString::from(format!("goal-piece-holder-{id}")))
                            .flex()
                            .items_center()
                            .gap_1()
                            .leading_xs()
                            .text_color(muted)
                            .aria_label(holder.clone())
                            .child(Icon::new(Lucide::Users).size_3())
                            .child(format!("{}: {holder}", label("work:goals.holder.label")))
                            .test_support(),
                    )
                    .children(lease.map(|lease| line(lease, format!("goal-piece-lease-{id}"))))
                    .child(line(reviewer.map(|name| text_with(here, "work:goals.reviewer", &[("name", &name)])).unwrap_or_else(|| label("work:goals.noReviewer")), format!("goal-piece-reviewer-{id}"))),
            )
            // Los PR: cada uno con su número y cómo va, y si la fusionó quien
            // lanzó el trabajo (lo trae el servidor desde la fase 3).
            .child(if piece.pull_requests.is_empty() {
                line(label("work:goals.pr.none"), format!("goal-piece-nopr-{id}")).into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(piece.pull_requests.iter().map(|pr| {
                        let text = pr_line(pr, here);
                        let url = pr.url.clone();
                        div()
                            .id(SharedString::from(format!("goal-piece-pr-{id}-{}", pr.number)))
                            .flex()
                            .items_center()
                            .gap_1()
                            .leading_xs()
                            .aria_label(text.clone())
                            .when(!url.is_empty(), |this| this.cursor_pointer().on_click(move |_, _, cx| cx.open_url(&url)))
                            .child(text)
                            .test_support()
                    }))
                    .into_any_element()
            })
            .child(match &piece.last_verdict {
                Some(entry) => {
                    let said = verdict_line(entry, here);
                    let color = if verdict_failed(entry) { danger } else { success };
                    div()
                        .id(SharedString::from(format!("goal-piece-verdict-{id}")))
                        .flex()
                        .gap_1()
                        .leading_xs()
                        .aria_label(said.clone())
                        .child(div().text_color(muted).child(format!("{}:", label("work:goals.verdict.label"))))
                        .child(div().text_color(color).child(said))
                        .test_support()
                        .into_any_element()
                }
                None => line(label("work:goals.verdict.none"), format!("goal-piece-noverdict-{id}")).into_any_element(),
            })
            .when(piece.merged_by_launcher, |this| {
                let said = label("work:goals.mergedByLauncher");
                this.child(div().id(SharedString::from(format!("goal-piece-launcher-{id}"))).leading_xs().text_color(danger).aria_label(said.clone()).child(said).test_support())
            })
    }

    fn render_confirm(&self, detail: &GoalDetail, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, card_bg) = (theme.muted_foreground, theme.group_box);
        let here = locale(cx);
        let open: Vec<&GoalPiece> = detail.pieces.iter().filter(|piece| matches!(piece.status.as_str(), "pending" | "in_progress")).collect();
        let busy = self.activating;
        div()
            .id("goal-confirm")
            .test_support()
            .flex()
            .flex_col()
            .gap_2()
            .px_3p5()
            .py_3()
            .rounded(px(12.))
            .border_1()
            .border_color(theme.primary)
            .bg(card_bg)
            .child(div().font_weight(FontWeight::SEMIBOLD).child(tr(cx, "work:goals.activateTitle")))
            .child(div().max_w(px(560.)).leading_xs().text_color(muted).child(tr(cx, "work:goals.activateLead")))
            .child({
                let said = text_with(here, "work:goals.activateBudget", &[("budget", &cac_core::usd(detail.goal.budget_usd))]);
                div().id("goal-confirm-budget").aria_label(said.clone()).child(said).test_support()
            })
            .child({
                let said = text_count(here, "work:goals.activatePieces", open.len() as i64);
                div().id("goal-confirm-count").aria_label(said.clone()).child(said).test_support()
            })
            .child(
                div()
                    .id("goal-confirm-pieces")
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .leading_xs()
                    .text_color(muted)
                    .children(open.iter().map(|piece| div().child(format!("· {}", piece.title))))
                    .test_support(),
            )
            .children(self.activate_problem.clone().map(|problem| div().id("goal-confirm-problem").leading_xs().text_color(theme.danger).child(problem).test_support()))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("goal-confirm-yes")
                            .primary()
                            .label(if busy { tr(cx, "work:goals.activating") } else { tr(cx, "work:goals.activateYes") })
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.activate(cx))),
                    )
                    .child(
                        Button::new("goal-confirm-no")
                            .outline()
                            .label(tr(cx, "work:goals.activateNo"))
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_question();
                                cx.notify();
                            })),
                    ),
            )
    }

    fn render_detail(&self, detail: &GoalDetail, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let (muted, border, card_bg) = (theme.muted_foreground, theme.border, theme.group_box);
        let here = locale(cx);
        let goal = &detail.goal;
        let tone = goal_tone(&goal.status, cx);
        let offer = can_offer_activate(goal, &Self::me(cx));
        let contracts: Vec<&cac_core::GoalEntry> = detail.entries.iter().filter(|entry| entry.kind == "contract").collect();
        let spec_link = (!goal.spec_page_id.is_empty()).then(|| format!("cac://tasks?doc=space:{}&page={}", goal.space_id, goal.spec_page_id));
        let confirm = (offer && self.confirming).then(|| self.render_confirm(detail, cx).into_any_element());
        let pieces: Vec<AnyElement> = detail.pieces.iter().map(|piece| self.render_piece(piece, cx).into_any_element()).collect();
        let section = |title: String, body: AnyElement, cx: &App| div().flex().flex_col().gap_1().child(heading(title, cx)).child(body);
        let text_block = |id: &'static str, text: String, empty: String| {
            let blank = text.trim().is_empty();
            div().id(id).max_w(px(720.)).leading_sm().when(blank, |this| this.text_color(muted)).child(if blank { empty } else { text }).test_support().into_any_element()
        };
        div()
            .id("goal-detail")
            .test_support()
            .flex()
            .flex_col()
            .gap_5()
            .child(
                div()
                    .id("goal-back")
                    .flex()
                    .items_center()
                    .gap_1()
                    .self_start()
                    .leading_xs()
                    .text_color(muted)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.back(cx)))
                    .child(Icon::new(IconName::ChevronLeft).size_3p5())
                    .child(tr(cx, "work:goals.back"))
                    .test_support(),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().id("goal-title").text_size(rems(1.25)).line_height(rems(1.75)).font_weight(FontWeight::SEMIBOLD).aria_label(goal.title.clone()).child(goal.title.clone()).test_support())
                            .child(div().leading_xs().text_color(muted).child(format!("{} · {}", goal.reference, text_with(here, "work:goals.owner", &[("name", &goal.owner_name)])))),
                    )
                    .child(pill("goal-status".into(), status_phrase(&goal.status, here), tone))
                    .when(offer, |this| {
                        this.child(
                            Button::new("goal-activate")
                                .primary()
                                .small()
                                .label(tr(cx, "work:goals.activate"))
                                .disabled(self.confirming)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.confirming = true;
                                    this.activate_problem = None;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .children(confirm)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().flex().flex_wrap().gap_x_4().leading_sm().child(div().id("goal-progress").child(progress_line(&goal.progress, here)).test_support()).child(div().id("goal-budget").child(budget_line(goal, here)).test_support()))
                    .child(bar("goal-bar".into(), u32::from(goal.progress.percent()), theme.success, cx)),
            )
            .child(section(tr(cx, "work:goals.objective"), text_block("goal-objective", goal.objective.clone(), String::new()), cx))
            .child(section(tr(cx, "work:goals.criterion"), text_block("goal-criterion", goal.done_criterion.clone(), tr(cx, "work:goals.noCriterion")), cx))
            .child(section(
                tr(cx, "work:goals.spec"),
                match spec_link {
                    Some(link) => div()
                        .id("goal-spec")
                        .flex()
                        .items_center()
                        .gap_1()
                        .self_start()
                        .leading_sm()
                        .text_color(theme.primary)
                        .cursor_pointer()
                        .on_click(move |_, _, cx| crate::links::open(&link, cx))
                        .child(Icon::new(Lucide::FileText).size_3p5())
                        .child(tr(cx, "work:goals.openSpec"))
                        .test_support()
                        .into_any_element(),
                    None => div().id("goal-spec-none").leading_sm().text_color(muted).child(tr(cx, "work:goals.noSpec")).test_support().into_any_element(),
                },
                cx,
            ))
            .child(section(
                tr(cx, "work:goals.contracts"),
                if contracts.is_empty() {
                    div().id("goal-contracts-none").leading_sm().text_color(muted).child(tr(cx, "work:goals.noContracts")).test_support().into_any_element()
                } else {
                    div()
                        .id("goal-contracts")
                        .flex()
                        .flex_col()
                        .gap_2()
                        .children(contracts.iter().map(|entry| {
                            div().max_w(px(720.)).px_3().py_2().rounded(px(8.)).border_1().border_color(border).bg(card_bg).leading_sm().child(entry.body.trim().to_string())
                        }))
                        .test_support()
                        .into_any_element()
                },
                cx,
            ))
            .child(section(
                tr(cx, "work:goals.pieces"),
                if detail.pieces.is_empty() {
                    div().id("goal-pieces-none").leading_sm().text_color(muted).child(tr(cx, "work:goals.noPieces")).test_support().into_any_element()
                } else {
                    div().id("goal-pieces").flex().flex_col().gap_2().children(pieces).test_support().into_any_element()
                },
                cx,
            ))
            .into_any_element()
    }
}

impl Render for GoalsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, foreground, muted) = (theme.background, theme.foreground, theme.muted_foreground);
        let body: AnyElement = match (&self.selected, &self.detail) {
            (Some(_), Some(detail)) => {
                let detail = detail.clone();
                self.render_detail(&detail, cx)
            }
            (Some(_), None) => {
                let (problem, back) = (self.detail_problem.clone(), cx.listener(|this, _, _, cx| this.back(cx)));
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().id("goal-back").cursor_pointer().leading_xs().text_color(muted).on_click(back).child(tr(cx, "work:goals.back")).test_support())
                    .child(div().id("goal-loading").text_color(if problem.is_some() { cx.theme().danger } else { muted }).child(problem.unwrap_or_else(|| tr(cx, "work:goals.loading"))).test_support())
                    .into_any_element()
            }
            (None, _) => self.render_list(cx),
        };
        div().id("goals-page").size_full().relative().bg(background).text_color(foreground).overflow_y_scroll().test_support().child(
            div()
                .w_full()
                .px_8()
                .py_6()
                .flex()
                .flex_col()
                .gap_5()
                .leading_sm()
                .child(div().id("goals-title").text_size(rems(1.25)).line_height(rems(1.75)).font_weight(FontWeight::SEMIBOLD).child(tr(cx, "work:goals.title")).test_support())
                .child(body),
        )
    }
}
