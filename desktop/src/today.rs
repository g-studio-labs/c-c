//! «Hoy»: the morning brief on top of «Mi trabajo» (command-and-control-601).
//!
//! Which sections show, in what order and where each line leads is the
//! core's (`mywork::today`). Here only the folding and the paint.

use cac_core::{today_refusal_phrase, today_sections, today_target, Brief, BriefLine, TodayOpened, TodaySection};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::tr;
use crate::mywork::{Leading, MyWorkView};

impl MyWorkView {
    pub(crate) fn ensure_brief(&mut self, cx: &mut Context<Self>) {
        if self.brief_asked {
            return;
        }
        self.brief_asked = true;
        Backend::run(cx, |core| async move { core.my_work().load_brief().await });
    }

    /// A seen brief starts folded: it is still there, but no longer in the way.
    fn today_open(&self, brief: &Brief) -> bool {
        match self.today_toggled.as_deref() {
            Some(id) if id == brief.id => brief.seen_at.is_some(),
            _ => brief.seen_at.is_none(),
        }
    }

    pub(crate) fn render_today(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let brief = Backend::snapshot(cx).read(cx).my_work.brief.clone()?;
        let sections = today_sections(&brief);
        if sections.is_empty() {
            return None;
        }
        let open = self.today_open(&brief);
        let theme = cx.theme();
        let (muted, border, card) = (theme.muted_foreground, theme.border, theme.group_box);
        let id = brief.id.clone();
        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .id("today-toggle")
                    .flex()
                    .items_center()
                    .gap_1()
                    .cursor_pointer()
                    .leading_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted)
                    .child(Icon::new(if open { Lucide::ChevronDown } else { Lucide::ChevronRight }).size_3())
                    .child(format!("{} · {}", tr(cx, "work:brief.title").to_uppercase(), brief.day))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.today_toggled = match this.today_toggled.take() {
                            Some(was) if was == id => None,
                            _ => Some(id.clone()),
                        };
                        cx.notify();
                    }))
                    .test_support(),
            )
            .when(brief.seen_at.is_none(), |this| {
                let day = brief.day.clone();
                this.child(Button::new("today-seen").small().ghost().label(tr(cx, "work:brief.seen")).on_click(cx.listener(move |_, _, _, cx| {
                    let day = day.clone();
                    Backend::run(cx, |core| async move {
                        let _ = core.my_work().mark_brief_seen(&day).await;
                    });
                })))
            });
        let body = open.then(|| {
            div()
                .id("today-sections")
                .flex()
                .flex_col()
                .rounded(px(14.))
                .border_1()
                .border_color(border)
                .bg(card)
                .overflow_hidden()
                .children(sections.into_iter().enumerate().map(|(index, section)| self.render_today_section(section, index == 0, cx)))
                .test_support()
        });
        Some(div().id("today").mb_5().flex().flex_col().gap_1().child(header).children(body).test_support().into_any_element())
    }

    fn render_today_section(&self, section: TodaySection, first: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let title = tr(cx, &format!("work:brief.sections.{}", section.key));
        let more = section.count - section.lines.len() as i64;
        let more = (more > 0).then(|| tr(cx, "work:brief.more").replace("{{count}}", &more.to_string()));
        let key = section.key.clone();
        div()
            .id(SharedString::from(format!("today-{}", section.key)))
            .flex()
            .flex_col()
            .px_3()
            .py_2()
            .gap_1()
            .when(!first, |this| this.border_t_1().border_color(border))
            .child(div().leading_xs().font_weight(FontWeight::MEDIUM).child(format!("{title} · {}", section.count)))
            .children(section.lines.into_iter().enumerate().map(move |(index, line)| Self::render_today_line(&key, index, line, muted)))
            .children(more.map(|more| div().leading_xs().text_color(muted).child(more)))
            .test_support()
    }

    fn render_today_line(section: &str, index: usize, line: BriefLine, muted: Hsla) -> impl IntoElement {
        let target = today_target(section, &line);
        let label = match line.r#ref.as_deref().or(line.code.as_deref()) {
            Some(tag) if !tag.is_empty() => format!("{tag} · {}", line.title),
            _ => line.title.clone(),
        };
        let note = [line.who.clone(), line.due.clone()].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        div()
            .id(SharedString::from(format!("today-{section}-{index}")))
            .flex()
            .items_baseline()
            .gap_2()
            .cursor_pointer()
            .leading_sm()
            .child(div().min_w_0().flex_1().truncate().child(label))
            .when(!note.is_empty(), |this| this.child(div().flex_none().leading_xs().text_color(muted).child(note)))
            .on_click(move |_, _, cx| {
                let target = target.clone();
                let answer = Backend::ask(cx, move |core| async move { core.my_work().open_today(target).await });
                cx.spawn(async move |cx| match answer.await {
                    Ok(TodayOpened::Outside { url }) => {
                        cx.update(|cx| cx.open_url(&url));
                    }
                    Ok(TodayOpened::Refused { code }) => {
                        cx.update(|cx| crate::account::say_line(today_refusal_phrase(crate::lang::locale(cx), &code), cx));
                    }
                    _ => {}
                })
                .detach();
            })
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    use crate::backend::Backend;
    use crate::testing::{ok, server_with_tasks, sign_in, wait_until, FakeServer};
    use crate::workspace::Workspace;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{px, size, AnyWindowHandle, AppContext, Bounds, Point, TestAppContext, WindowBounds, WindowOptions};
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::Mock;

    fn brief(seen: bool) -> serde_json::Value {
        let line = |extra: serde_json::Value| {
            let mut l = json!({ "orgId": "o1", "title": "Algo" });
            l.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            l
        };
        json!({
            "id": "b1", "day": "2026-12-14", "builtAt": "2026-12-14T14:00:00Z",
            "seenAt": if seen { json!("2026-12-14T15:00:00Z") } else { serde_json::Value::Null },
            "counts": { "due": 1, "staleHandoff": 0, "awaitingMe": 9, "blocked": 0, "basecampMine": 0, "basecampTeam": 0, "ciRed": 0, "reviews": 0 },
            "sections": {
                "awaitingMe": [line(json!({ "code": "Q-7", "taskId": "t1" }))],
                "due": [line(json!({ "taskId": "t1", "ref": "cc-1", "due": "2026-12-14" }))],
                "staleHandoff": null, "blocked": null, "basecampMine": null, "basecampTeam": null, "ciRed": null, "reviews": null
            }
        })
    }

    fn open(server: &FakeServer, cx: &mut TestAppContext) -> AnyWindowHandle {
        server.install(cx);
        sign_in(cx);
        cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds { origin: Point::default(), size: size(px(1100.), px(760.)) })),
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

    fn click(window: AnyWindowHandle, id: &str, cx: &mut TestAppContext) {
        let id = gpui_kit::SharedString::from(id.to_string());
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
    }

    fn server(seen: bool) -> FakeServer {
        let server = server_with_tasks(vec![]);
        server.mount(Mock::given(method("GET")).and(path("/api/v1/me/brief")).respond_with(ok(brief(seen))));
        server.mount(Mock::given(method("POST")).and(path("/api/v1/me/brief/seen")).respond_with(ok(json!({ "seen": true }))));
        server
    }

    /// The brief shows on top of the list with only its non-empty sections,
    /// a request line opens «Por atender» on that request, and «Visto»
    /// tells the server and folds it. Breaks it catches: painting empty
    /// sections, a request line opening its task, «Visto» that only folds
    /// here, or a seen brief that stays open.
    #[gpui_kit::test]
    fn today_shows_the_brief_and_a_request_line_leads_to_por_atender(cx: &mut TestAppContext) {
        let server = server(false);
        let window = open(&server, cx);
        wait_until(cx, "the brief arrives", |cx| on_screen(window, "today-sections", cx));
        assert!(on_screen(window, "today-awaitingMe", cx) && on_screen(window, "today-due", cx));
        assert!(!on_screen(window, "today-ciRed", cx), "an empty section is painted");

        click(window, "today-awaitingMe-0", cx);
        wait_until(cx, "«Por atender» on the request", |cx| {
            cx.update(|cx| {
                let requests = Backend::core(cx).requests().state();
                requests.on_screen && requests.highlight.as_deref() == Some("q-7")
            })
        });

        cx.update(|cx| Backend::core(cx).requests().leave());
        wait_until(cx, "back on the list", |cx| on_screen(window, "today-seen", cx));
        click(window, "today-seen", cx);
        wait_until(cx, "folded once seen", |cx| !on_screen(window, "today-sections", cx));
        wait_until(cx, "the server is told", |_| !server.queries("/api/v1/me/brief/seen").is_empty());
        assert_eq!(server.queries("/api/v1/me/brief/seen"), ["day=2026-12-14"]);
        cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
    }

    /// A brief already seen comes folded, and its header unfolds it.
    #[gpui_kit::test]
    fn a_seen_brief_comes_folded_and_opens_on_click(cx: &mut TestAppContext) {
        let server = server(true);
        let window = open(&server, cx);
        wait_until(cx, "the header arrives", |cx| on_screen(window, "today-toggle", cx));
        assert!(!on_screen(window, "today-sections", cx));
        assert!(!on_screen(window, "today-seen", cx));
        click(window, "today-toggle", cx);
        wait_until(cx, "it opens", |cx| on_screen(window, "today-sections", cx));
        cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
    }
}
