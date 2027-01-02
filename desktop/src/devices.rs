//! «Devices», from the account menu: where this account is signed in, and
//! closing a session. What each one is called is the core's to say
//! (`device_sessions.rs`); here it is painted and the question is asked.

use cac_core::{device_details, device_times, device_title, ApiError, DeviceSession};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{error_text, locale, tr};
use crate::theme::Leading as _;

/// The width of the column, like the profile's but with room for two dates.
const WIDTH: f32 = 672.;

pub struct DevicesView {
    /// `None` until the first answer.
    sessions: Option<Vec<DeviceSession>>,
    busy: bool,
    error: Option<String>,
}

impl DevicesView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut view = Self { sessions: None, busy: false, error: None };
        view.load(cx);
        view
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        cx.notify();
        let answer = Backend::ask(cx, |core| async move { core.device_sessions().await });
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(sessions) => this.sessions = Some(sessions),
                    Err(error) => this.error = Some(error_text(cx, &error, "nav:devices.errList")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Asks first; `None` closes every device but this one.
    fn ask_close(&mut self, session: Option<DeviceSession>, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let (title, body, confirm) = match &session {
            Some(session) => {
                let name = device_title(locale(cx), session);
                let body = cac_core::text_with(locale(cx), "nav:devices.closeBody", &[("name", &name)]);
                (tr(cx, "nav:devices.closeTitle"), body, tr(cx, "nav:devices.close"))
            }
            None => (tr(cx, "nav:devices.closeOthersTitle"), tr(cx, "nav:devices.closeOthersBody"), tr(cx, "nav:devices.closeOthers")),
        };
        let cancel = tr(cx, "common:action.cancel");
        let answer = window.prompt(PromptLevel::Warning, &title, Some(&body), &[confirm.as_str(), cancel.as_str()], cx);
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            this.update(cx, |this, cx| this.close(session.map(|session| session.id), cx)).ok();
        })
        .detach();
    }

    fn close(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        cx.notify();
        let answer = Backend::ask(cx, move |core| async move {
            match id {
                Some(id) => core.close_device_session(&id).await,
                None => core.close_other_device_sessions().await,
            }
        });
        cx.spawn(async move |this, cx| {
            let Ok(result): Result<Result<(), ApiError>, _> = answer.await else { return };
            this.update(cx, |this, cx| match result {
                Ok(()) => this.load(cx),
                Err(error) => {
                    this.busy = false;
                    this.error = Some(error_text(cx, &error, "nav:devices.errClose"));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn row(&self, index: usize, session: &DeviceSession, cx: &mut Context<Self>) -> impl IntoElement {
        let here = locale(cx);
        let theme = cx.theme();
        let (muted, border, success) = (theme.muted_foreground, theme.border, theme.success);
        let details = device_details(here, session);
        let icon = match session.kind.as_str() {
            "web" => Lucide::Globe,
            "android" | "ios" => Lucide::Smartphone,
            "desktop" => Lucide::Monitor,
            _ => Lucide::Info,
        };
        let asked = session.clone();
        div()
            .id(SharedString::from(format!("device-{index}")))
            .test_support()
            .flex()
            .items_start()
            .gap_3()
            .p_3()
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .child(Icon::new(icon).size_5().flex_none().text_color(muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().truncate().leading_sm().font_weight(FontWeight::MEDIUM).child(device_title(here, session)))
                            .children(session.current.then(|| {
                                div()
                                    .id("device-current")
                                    .test_support()
                                    .flex_none()
                                    .leading_xs()
                                    .text_color(success)
                                    .child(tr(cx, "nav:devices.current"))
                            })),
                    )
                    .children((!details.is_empty()).then(|| div().leading_xs().text_color(muted).child(details)))
                    .child(div().leading_xs().text_color(muted).child(device_times(here, session, &chrono::Local))),
            )
            // This one is closed with «Log out», not from here.
            .children((!session.current).then(|| {
                Button::new(SharedString::from(format!("device-close-{index}")))
                    .outline()
                    .small()
                    .disabled(self.busy)
                    .label(tr(cx, "nav:devices.close"))
                    .on_click(cx.listener(move |this, _, window, cx| this.ask_close(Some(asked.clone()), window, cx)))
            }))
    }
}

impl Render for DevicesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, danger, foreground, background) = (theme.muted_foreground, theme.danger, theme.foreground, theme.background);
        let sessions = self.sessions.clone().unwrap_or_default();
        let others = sessions.iter().any(|session| !session.current);
        let rows: Vec<_> = sessions.iter().enumerate().map(|(index, session)| self.row(index, session, cx).into_any_element()).collect();
        div()
            .id("devices")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .bg(background)
            .text_color(foreground)
            .p_6()
            .child(
                div()
                    .mx_auto()
                    .w_full()
                    .max_w(px(WIDTH))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(Lucide::Monitor).size_5().flex_none().text_color(muted))
                            .child(div().text_xl().line_height(rems(1.75)).font_weight(FontWeight::SEMIBOLD).child(tr(cx, "nav:devices.title"))),
                    )
                    .child(div().leading_sm().text_color(muted).child(tr(cx, "nav:devices.lead")))
                    .children(self.error.clone().map(|error| {
                        div()
                            .id("devices-error")
                            .test_support()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(div().leading_sm().text_color(danger).child(error))
                            .child(
                                Button::new("devices-retry")
                                    .outline()
                                    .small()
                                    .label(tr(cx, "nav:devices.retry"))
                                    .on_click(cx.listener(|this, _, _, cx| this.load(cx))),
                            )
                    }))
                    .children((self.sessions.is_none() && self.error.is_none()).then(|| {
                        div().leading_sm().text_color(muted).child(tr(cx, "nav:devices.loading"))
                    }))
                    .children(rows)
                    .children(others.then(|| {
                        div().flex().justify_end().child(
                            Button::new("devices-close-others")
                                .danger()
                                .small()
                                .disabled(self.busy)
                                .label(tr(cx, "nav:devices.closeOthers"))
                                .on_click(cx.listener(|this, _, window, cx| this.ask_close(None, window, cx))),
                        )
                    })),
            )
    }
}

#[cfg(test)]
mod tests {
    // Without `use super::*`: see the note in `shell.rs`.
    use crate::testing::{ok, server_with_tasks, sign_in, wait_until, FakeServer};
    use crate::workspace::Workspace;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{px, size, AnyWindowHandle, AppContext, Bounds, Point, SharedString, TestAppContext, WindowBounds, WindowOptions};
    use serde_json::{json, Value};
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    fn device(id: &str, name: &str, current: bool) -> Value {
        json!({ "id": id, "kind": "web", "deviceName": name, "deviceOs": "linux", "version": "152",
            "signedInAt": "2026-12-20T10:00:00Z", "lastUsedAt": "2026-12-22T10:00:00Z", "current": current })
    }

    fn open(cx: &mut TestAppContext) -> AnyWindowHandle {
        sign_in(cx);
        let (window, _) = cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds { origin: Point::default(), size: size(px(1100.), px(760.)) })),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(window, cx))).expect("open test window")
        });
        let window: AnyWindowHandle = window.into();
        wait_until(cx, "the tree arrives", |cx| on_screen(window, "tree-a", cx));
        click(window, "account-menu", cx);
        wait_until(cx, "the menu opens", |cx| on_screen(window, "account-devices", cx));
        click(window, "account-devices", cx);
        cx.run_until_parked();
        window
    }

    fn on_screen(window: AnyWindowHandle, id: &str, cx: &mut TestAppContext) -> bool {
        let id = SharedString::from(id.to_string());
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .unwrap()
    }

    fn click(window: AnyWindowHandle, id: &str, cx: &mut TestAppContext) {
        let id = SharedString::from(id.to_string());
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn server(devices: Value) -> FakeServer {
        let server = server_with_tasks(vec![]);
        server.mount(Mock::given(method("GET")).and(path("/api/v1/auth/sessions")).respond_with(ok(devices)));
        server.mount(Mock::given(method("DELETE")).and(path_regex("^/api/v1/auth/sessions")).respond_with(ok(json!(null))));
        server
    }

    fn deleted(server: &FakeServer) -> Vec<String> {
        server.requests().iter().filter(|r| r.method.as_str() == "DELETE").map(|r| r.url.path().to_string()).collect()
    }

    fn stop(cx: &mut TestAppContext) {
        cx.update(|cx| crate::backend::Backend::run(cx, |core| async move { core.stream().stop() }));
    }

    #[gpui_kit::test]
    fn closing_a_device_asks_first_and_reloads_the_list(cx: &mut TestAppContext) {
        let server = server(json!([device("here", "Firefox", true), device("there", "Chrome", false)]));
        server.install(cx);
        let window = open(cx);
        wait_until(cx, "the devices arrive", |cx| on_screen(window, "device-1", cx));
        assert!(on_screen(window, "device-current", cx));
        assert!(!on_screen(window, "device-close-0", cx), "this device can be closed from the list");

        click(window, "device-close-1", cx);
        assert!(cx.has_pending_prompt(), "closed without asking");
        cx.simulate_prompt_answer("Cancelar");
        cx.run_until_parked();
        assert_eq!(deleted(&server), Vec::<String>::new());

        let listed = server.hits("/api/v1/auth/sessions");
        click(window, "device-close-1", cx);
        cx.simulate_prompt_answer("Cerrar sesión");
        wait_until(cx, "the list is read again", |_| server.hits("/api/v1/auth/sessions") > listed);
        assert_eq!(deleted(&server), ["/api/v1/auth/sessions/there"]);
        stop(cx);
    }

    #[gpui_kit::test]
    fn the_others_are_closed_at_once_and_only_when_there_are_others(cx: &mut TestAppContext) {
        let server = server(json!([device("here", "Firefox", true), device("there", "Chrome", false)]));
        server.install(cx);
        let window = open(cx);
        wait_until(cx, "the devices arrive", |cx| on_screen(window, "devices-close-others", cx));
        click(window, "devices-close-others", cx);
        cx.simulate_prompt_answer("Cerrar las demás sesiones");
        wait_until(cx, "it is sent", |_| deleted(&server) == ["/api/v1/auth/sessions"]);
        stop(cx);
    }

    #[gpui_kit::test]
    fn a_list_that_fails_says_so_and_can_be_asked_again(cx: &mut TestAppContext) {
        let server = server_with_tasks(vec![]);
        server.mount(
            Mock::given(method("GET"))
                .and(path("/api/v1/auth/sessions"))
                .respond_with(ResponseTemplate::new(500).set_body_json(json!({ "success": false, "error": "sessions-failed" })))
                .up_to_n_times(1)
                .with_priority(1),
        );
        server.mount(Mock::given(method("GET")).and(path("/api/v1/auth/sessions")).respond_with(ok(json!([device("here", "Firefox", true)]))));
        server.install(cx);
        let window = open(cx);
        wait_until(cx, "the failure is said", |cx| on_screen(window, "devices-error", cx));
        click(window, "devices-retry", cx);
        wait_until(cx, "the devices arrive", |cx| on_screen(window, "device-0", cx));
        assert!(!on_screen(window, "devices-error", cx));
        assert!(!on_screen(window, "devices-close-others", cx), "nothing else to close");
        stop(cx);
    }
}
