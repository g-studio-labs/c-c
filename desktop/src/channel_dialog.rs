//! El canal de un espacio o una lista, desde el menú del árbol
//! (`ChannelDialog.tsx`). Qué se manda y qué no lo dice el core
//! (`node_channel`); aquí se pinta, y cada control dice lo que va a costar
//! antes de pulsarlo.

use cac_core::{delivering_into, free_projects, list_path, ChannelRules, NodeKind, ReportProject};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{error_text, locale, tr};
use crate::organization::pickers::{choice_chip, Choice};
use crate::theme::Leading as _;

const DIALOG_WIDTH: f32 = 576.;

pub struct ChannelClosed;

/// La llave recién dada: el servidor no la vuelve a dar.
struct Revealed {
    title: String,
    label_key: &'static str,
    key: String,
    save: Entity<crate::save_to_op::SaveToOp>,
}

pub struct ChannelDialog {
    kind: NodeKind,
    id: String,
    name: String,
    /// El espacio del que hereda una lista que no tiene canal propio.
    inherited_from: Option<String>,
    loading: bool,
    channel: Option<ReportProject>,
    projects: Vec<ReportProject>,
    bind_to: String,
    free_pick: String,
    saving: bool,
    revealed: Option<Revealed>,
    notice: Option<(String, bool)>,
    per_hour: Entity<InputState>,
    per_reporter: Entity<InputState>,
    webhook_url: Entity<InputState>,
    webhook_secret: Entity<InputState>,
    focus: FocusHandle,
}

impl EventEmitter<ChannelClosed> for ChannelDialog {}

impl Focusable for ChannelDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ChannelDialog {
    pub fn new(kind: NodeKind, id: String, name: String, inherited_from: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = |placeholder: String, window: &mut Window, cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let per_hour = field(String::new(), window, cx);
        let per_reporter = field(String::new(), window, cx);
        let webhook_url = field("https://…".into(), window, cx);
        let webhook_secret = field(tr(cx, "channel:webhookSecretKeep"), window, cx);
        let mut dialog = ChannelDialog {
            kind,
            id,
            name,
            inherited_from,
            loading: true,
            channel: None,
            projects: Vec::new(),
            bind_to: String::new(),
            free_pick: String::new(),
            saving: false,
            revealed: None,
            notice: None,
            per_hour,
            per_reporter,
            webhook_url,
            webhook_secret,
            focus: cx.focus_handle(),
        };
        dialog.reload(window, cx);
        dialog
    }

    /// Lee el canal del nodo y las integraciones de la organización.
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (kind, id) = (self.kind, self.id.clone());
        let org_id = Backend::snapshot(cx).read(cx).orgs.current_org_id.clone().unwrap_or_default();
        let answer = Backend::ask(cx, move |core| async move {
            let channel = core.tree().channel(kind, &id).await;
            let projects = core.orgs().report_projects(&org_id).await.unwrap_or_default();
            (channel, projects)
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((channel, projects)) = answer.await else { return };
            this.update_in(cx, |this, window, cx| {
                this.loading = false;
                this.projects = projects;
                match channel {
                    Ok(channel) => this.show(channel, window, cx),
                    Err(error) => this.notice = Some((error_text(cx, &error, "channel:errRead"), true)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn show(&mut self, channel: Option<ReportProject>, window: &mut Window, cx: &mut Context<Self>) {
        self.bind_to = channel.as_ref().map(|channel| channel.id.clone()).unwrap_or_default();
        let rules = channel.as_ref().map(ChannelRules::of).unwrap_or_default();
        for (input, value) in [(&self.per_hour, rules.per_hour), (&self.per_reporter, rules.per_reporter), (&self.webhook_url, rules.webhook_url), (&self.webhook_secret, String::new())] {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        self.channel = channel;
    }

    /// Corre una escritura: con el diálogo ocupado, y al acabar vuelve a
    /// leer el canal y dice cómo fue.
    fn write<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(cac_core::Core) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, String>> + Send>> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        ok_key: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        self.saving = true;
        self.notice = None;
        cx.notify();
        let answer = Backend::ask(cx, work);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match result {
                    Ok(value) => {
                        if let Some(key) = ok_key {
                            this.notice = Some((tr(cx, key), false));
                        }
                        done(this, value, window, cx);
                        this.reload(window, cx);
                    }
                    Err(text) => this.notice = Some((text, true)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn bind(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (kind, id, name, project) = (self.kind, self.id.clone(), self.name.clone(), self.bind_to.clone());
        let (here, ok) = (locale(cx), if project.is_empty() { "channel:okUnbound" } else { "channel:okBound" });
        self.write(
            move |core| Box::pin(async move { core.tree().bind_channel(kind, &id, &name, &project).await.map_err(|error| cac_core::tree_edit_phrase(here, &error, "channel:errBind")) }),
            |_, _, _, _| {},
            Some(ok),
            window,
            cx,
        );
    }

    fn deliver_here(&mut self, project_id: String, ok: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let list_id = self.id.clone();
        let here = locale(cx);
        let fallback = if ok == "channel:okPointed" { "channel:errPoint" } else { "channel:errMove" };
        self.write(
            move |core| Box::pin(async move { core.tree().deliver_into(&project_id, &list_id).await.map_err(|error| cac_core::error_phrase(here, &error, Some(fallback))) }),
            |this, _, _, _| this.free_pick.clear(),
            Some(ok),
            window,
            cx,
        );
    }

    fn save_rules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rules = ChannelRules {
            name: self.channel.as_ref().map(|channel| channel.name.clone()).unwrap_or_else(|| self.name.clone()),
            per_hour: self.per_hour.read(cx).value().to_string(),
            per_reporter: self.per_reporter.read(cx).value().to_string(),
            webhook_url: self.webhook_url.read(cx).value().to_string(),
            webhook_secret: self.webhook_secret.read(cx).value().to_string(),
        };
        let (kind, id, here) = (self.kind, self.id.clone(), locale(cx));
        self.write(
            move |core| Box::pin(async move { core.tree().update_channel(kind, &id, &rules).await.map_err(|error| cac_core::error_phrase(here, &error, Some("channel:errUpdate"))) }),
            |_, _, _, _| {},
            Some("channel:okUpdated"),
            window,
            cx,
        );
    }

    fn open_channel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (id, here) = (self.id.clone(), locale(cx));
        self.write(
            move |core| Box::pin(async move { core.tree().open_channel(&id).await.map_err(|error| cac_core::tree_edit_phrase(here, &error, "channel:errOpen")) }),
            |this, opened, _, cx| {
                let title = opened.project.name.clone();
                let save = cx.new(|cx| crate::save_to_op::SaveToOp::new(title.clone(), vec![("ingest_key".into(), opened.ingest_key.clone())], cx));
                this.revealed = Some(Revealed { title, label_key: "channel:ingestKey", key: opened.ingest_key, save });
            },
            None,
            window,
            cx,
        );
    }

    /// Pregunta antes: la llave vieja deja de valer al confirmar y nada les
    /// avisa.
    fn rotate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.channel.as_ref().map(|channel| channel.name.clone()).unwrap_or_else(|| self.name.clone());
        let title = cac_core::text_with(locale(cx), "channel:rotateTitle", &[("name", &shown)]);
        let (warning, confirm, cancel) = (tr(cx, "channel:rotateWarning"), tr(cx, "channel:rotateConfirm"), tr(cx, "common:action.cancel"));
        let answer = window.prompt(PromptLevel::Warning, &title, Some(&warning), &[confirm.as_str(), cancel.as_str()], cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            this.update_in(cx, |this, window, cx| {
                let (kind, id, here) = (this.kind, this.id.clone(), locale(cx));
                this.write(
                    move |core| Box::pin(async move { core.tree().rotate_channel_key(kind, &id).await.map_err(|error| cac_core::error_phrase(here, &error, Some("channel:errRotate"))) }),
                    move |this, key, _, cx| {
                        let save = cx.new(|cx| crate::save_to_op::SaveToOp::new(shown.clone(), vec![("ingest_key".into(), key.clone())], cx));
                        this.revealed = Some(Revealed { title: shown, label_key: "channel:newIngestKey", key, save });
                    },
                    None,
                    window,
                    cx,
                );
            })
            .ok();
        })
        .detach();
    }

    fn label(text: String) -> Div {
        div().leading_sm().font_weight(FontWeight::MEDIUM).child(text)
    }

    fn render_revealed(&self, revealed: &Revealed, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (warning, muted, background, mono) = (theme.warning, theme.muted_foreground, theme.background, theme.mono_font_family.clone());
        let copied = revealed.key.clone();
        div()
            .id("channel-key-once")
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .rounded(px(6.))
            .border_1()
            .border_color(warning.opacity(0.5))
            .bg(warning.opacity(0.1))
            .leading_xs()
            .child(div().font_weight(FontWeight::MEDIUM).child(format!("{} · {}", revealed.title, tr(cx, revealed.label_key))))
            .child(div().font_weight(FontWeight::MEDIUM).child(tr(cx, "org:keyShownOnce")))
            .child(div().text_color(muted).child(tr(cx, "org:keyHashOnly")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .mt_1()
                    .child(div().id("channel-key").aria_label(revealed.key.clone()).flex_1().min_w_0().truncate().px_2().py_1().rounded(px(4.)).bg(background).font_family(mono).child(revealed.key.clone()).test_support())
                    .child(Button::new("channel-key-copy").ghost().small().icon(Icon::new(Lucide::Copy)).label(tr(cx, "common:admin.copy")).on_click(cx.listener(move |_, _, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone())))))
                    .child(Button::new("channel-key-saved").ghost().small().label(tr(cx, "org:iSavedIt")).on_click(cx.listener(|this, _, _, cx| {
                        this.revealed = None;
                        cx.notify();
                    }))),
            )
            .child(revealed.save.clone())
            .test_support()
            .into_any_element()
    }

    fn render_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let here = locale(cx);
        let theme = cx.theme();
        let (border, muted, warning, mono, accent) = (theme.border, theme.muted_foreground, theme.warning, theme.mono_font_family.clone(), theme.muted);
        let list = self.kind == NodeKind::List;
        let saving = self.saving;
        let inbox = self.channel.as_ref().and_then(|channel| channel.list_id.clone()).filter(|list| !list.is_empty()).map(|list| {
            let tree = &Backend::snapshot(cx).read(cx).tree;
            list_path(&tree.spaces, tree.org_id.as_deref().unwrap_or_default(), &list)
        });
        let inbox = inbox.map(|path| path.unwrap_or_else(|| tr(cx, "channel:outsideOrg")));

        // De quién es: el desplegable con los clientes de la organización, y
        // el de otra si a ése está atado (si no, diría «ninguno», lo contrario).
        let foreign = self.channel.clone().filter(|channel| !self.projects.iter().any(|project| project.id == channel.id));
        let mut choices = vec![Choice::option("", tr(cx, "channel:noClientInternal"))];
        if let Some(foreign) = &foreign {
            choices.push(Choice::option(foreign.id.clone(), cac_core::text_with(here, "channel:otherOrg", &[("name", &foreign.name)])));
        }
        choices.extend(self.projects.iter().map(|project| Choice::option(project.id.clone(), project.name.clone())));
        let shown = choices
            .iter()
            .find_map(|choice| match choice {
                Choice::Option { value, label } if *value == self.bind_to => Some(label.clone()),
                _ => None,
            })
            .unwrap_or_else(|| tr(cx, "channel:noClient"));
        let entity = cx.entity().downgrade();
        let bind_picker = choice_chip("channel-bind", shown, choices, self.bind_to.clone(), saving, move |value, _, cx| {
            entity
                .update(cx, |this, cx| {
                    this.bind_to = value;
                    cx.notify();
                })
                .ok();
        });
        let inherited = list && self.inherited_from.is_some() && self.channel.as_ref().is_some_and(|channel| channel.id == self.bind_to);
        let mut belongs = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(Self::label(tr(cx, "channel:belongsTo")))
            .child(div().flex().items_center().gap_2().child(bind_picker).child(Button::new("channel-bind-save").small().label(tr(cx, "channel:save")).disabled(saving).on_click(cx.listener(|this, _, window, cx| this.bind(window, cx)))));
        if inherited {
            let from = self.inherited_from.clone().unwrap_or_default();
            belongs = belongs.child(div().id("channel-inherited").leading_xs().text_color(muted).child(cac_core::strip_tags(&cac_core::text_with(here, "channel:inherited", &[("from", &from)]))).test_support());
        }
        if !self.bind_to.is_empty() {
            let key = if list { "channel:listVisible" } else { "channel:spaceInherits" };
            belongs = belongs.child(div().leading_xs().text_color(muted).child(cac_core::strip_tags(&tr(cx, key))));
        }

        let mut body = div().flex().flex_col().gap_5().child(belongs);

        if list {
            let arriving: Vec<String> = delivering_into(&self.projects, &self.id).into_iter().map(|project| project.name.clone()).collect();
            let free: Vec<(String, String)> = free_projects(&self.projects).into_iter().map(|project| (project.id.clone(), project.name.clone())).collect();
            let mut section = div().flex().flex_col().gap_2().pt_4().border_t_1().border_color(border).child(Self::label(tr(cx, "channel:arrivesHere")));
            section = if arriving.is_empty() {
                section.child(div().id("channel-nothing-delivers").leading_sm().text_color(muted).child(tr(cx, "channel:nothingDelivers")).test_support())
            } else {
                let verb = cac_core::text_count(here, "channel:delivers", arriving.len() as i64);
                section.child(div().id("channel-delivers").leading_sm().child(format!("{} {verb}", arriving.join(", "))).test_support())
            };
            let elsewhere = self.channel.clone().filter(|channel| channel.list_id.as_deref() != Some(self.id.as_str()));
            if let Some(channel) = &elsewhere {
                let line = match &inbox {
                    Some(inbox) => format!("{} {} {inbox}.", channel.name, tr(cx, "channel:deliversInto")),
                    None => format!("{} {}", channel.name, tr(cx, "channel:deliversNowhere")),
                };
                let project_id = channel.id.clone();
                section = section.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .p_3()
                        .rounded(px(6.))
                        .border_1()
                        .border_dashed()
                        .border_color(border)
                        .child(div().id("channel-elsewhere").leading_sm().when(inbox.is_none(), |row| row.text_color(warning)).child(line).test_support())
                        .child(Button::new("channel-send-here").outline().small().label(tr(cx, "channel:sendHereInstead")).disabled(saving).on_click(cx.listener(move |this, _, window, cx| this.deliver_here(project_id.clone(), "channel:okMoved", window, cx)))),
                );
            }
            if !free.is_empty() {
                let shown = free.iter().find(|(id, _)| *id == self.free_pick).map(|(_, name)| name.clone()).unwrap_or_else(|| tr(cx, "channel:noInboxYet"));
                let choices = free.iter().map(|(id, name)| Choice::option(id.clone(), name.clone())).collect();
                let entity = cx.entity().downgrade();
                let picker = choice_chip("channel-free", shown, choices, self.free_pick.clone(), saving, move |value, _, cx| {
                    entity
                        .update(cx, |this, cx| {
                            this.free_pick = value;
                            cx.notify();
                        })
                        .ok();
                });
                let pick = self.free_pick.clone();
                section = section.child(
                    div().flex().items_center().gap_2().child(picker).child(
                        Button::new("channel-point-here")
                            .small()
                            .label(tr(cx, "channel:pointItHere"))
                            .disabled(saving || pick.is_empty())
                            .on_click(cx.listener(move |this, _, window, cx| this.deliver_here(pick.clone(), "channel:okPointed", window, cx))),
                    ),
                );
            }
            if !free.is_empty() || elsewhere.is_some() {
                section = section.child(div().leading_xs().text_color(muted).child(tr(cx, "channel:fromNowOn")));
            }
            body = body.child(section);
        } else if let Some(channel) = &self.channel {
            let place = match &inbox {
                Some(inbox) => div().id("channel-arrive-in").font_weight(FontWeight::MEDIUM).child(inbox.clone()),
                None => div().id("channel-arrive-in").text_color(warning).child(cac_core::text_with(here, "channel:nowhereLost", &[("name", &channel.name)])),
            };
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pt_4()
                    .border_t_1()
                    .border_color(border)
                    .child(Self::label(tr(cx, "channel:arriveIn")))
                    .child(place.leading_sm().test_support())
                    .child(div().leading_xs().text_color(muted).child(tr(cx, "channel:spaceIsNotInbox"))),
            );
        }

        body = match &self.channel {
            None if !list => body.child(
                div()
                    .id("channel-none")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .rounded(px(6.))
                    .border_1()
                    .border_dashed()
                    .border_color(border)
                    .child(div().leading_sm().child(tr(cx, "channel:noChannelYet")))
                    .child(div().child(Button::new("channel-open").small().icon(Icon::new(Lucide::KeyRound)).label(tr(cx, "channel:openChannel")).disabled(saving).on_click(cx.listener(|this, _, window, cx| this.open_channel(window, cx)))))
                    .test_support(),
            ),
            None => body.child(div().id("channel-list-none").p_3().rounded(px(6.)).border_1().border_dashed().border_color(border).leading_sm().text_color(muted).child(tr(cx, "channel:listReachesNone")).test_support()),
            Some(channel) => {
                let slug_line = cac_core::strip_tags(&cac_core::text_with(here, "channel:slugFixed", &[("example", &format!("{}-7", channel.slug))]));
                let secret_label = if channel.webhook_configured { format!("{} {}", tr(cx, "channel:webhookSecret"), tr(cx, "channel:webhookSecretSet")) } else { tr(cx, "channel:webhookSecret") };
                let field = |label: String, input: &Entity<InputState>, id: &'static str| div().flex_1().flex().flex_col().gap_1().child(div().leading_xs().child(label)).child(Input::new(input).id(id));
                body.child(
                    div()
                        .id("channel-rules")
                        .flex()
                        .flex_col()
                        .gap_3()
                        .pt_4()
                        .border_t_1()
                        .border_color(border)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().leading_sm().font_weight(FontWeight::MEDIUM).child(channel.name.clone()))
                                .child(div().px_1p5().rounded(px(4.)).bg(accent).font_family(mono).leading_xs().child(channel.slug.clone())),
                        )
                        .child(div().leading_xs().text_color(muted).child(slug_line))
                        .child(div().flex().gap_3().child(field(tr(cx, "channel:perHour"), &self.per_hour, "channel-per-hour")).child(field(tr(cx, "channel:perReporter"), &self.per_reporter, "channel-per-reporter")))
                        .child(field(tr(cx, "channel:webhookUrl"), &self.webhook_url, "channel-webhook-url").child(div().leading_xs().text_color(muted).child(tr(cx, "channel:webhookHelp"))))
                        .child(field(secret_label, &self.webhook_secret, "channel-webhook-secret"))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .pt_1()
                                .child(Button::new("channel-save").small().label(tr(cx, "channel:saveChanges")).disabled(saving).on_click(cx.listener(|this, _, window, cx| this.save_rules(window, cx))))
                                .child(Button::new("channel-rotate").ghost().small().icon(Icon::new(Lucide::RefreshCw)).label(tr(cx, "channel:rotateKey")).disabled(saving).on_click(cx.listener(|this, _, window, cx| this.rotate(window, cx)))),
                        )
                        .test_support(),
                )
            }
        };
        body.into_any_element()
    }
}

impl Render for ChannelDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let here = locale(cx);
        let theme = cx.theme();
        let (background, popover, border, foreground, muted, danger, success) = (theme.background, theme.popover, theme.border, theme.foreground, theme.muted_foreground, theme.danger, theme.success);
        let kind_word = match self.kind {
            NodeKind::Space => "space",
            NodeKind::Folder => "folder",
            NodeKind::List => "list",
        };
        let content = if let Some(revealed) = &self.revealed {
            self.render_revealed(revealed, cx)
        } else if self.loading {
            div().id("channel-reading").py_6().leading_sm().text_color(muted).child(tr(cx, "channel:reading")).test_support().into_any_element()
        } else {
            self.render_body(cx)
        };
        let notice = self.notice.clone().map(|(text, problem)| div().id("channel-notice").leading_sm().text_color(if problem { danger } else { success }).aria_label(text.clone()).child(text).test_support());
        let dialog = div()
            .id("channel-dialog")
            .test_support()
            .relative()
            .w(px(DIALOG_WIDTH))
            .max_w_full()
            .max_h(relative(0.85))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_4()
            .p_6()
            .rounded(px(10.))
            .border_1()
            .border_color(border)
            .bg(popover)
            .text_color(foreground)
            .shadow_lg()
            .child(
                div().absolute().top(px(12.)).right(px(12.)).child(
                    Button::new("channel-close").ghost().xsmall().icon(Icon::new(Lucide::X)).tooltip(tr(cx, "common:action.close")).on_click(cx.listener(|_, _, _, cx| cx.emit(ChannelClosed))),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().flex().items_center().gap_2().leading_lg().font_weight(FontWeight::SEMIBOLD).child(Icon::new(Lucide::Eye).size_4()).child(cac_core::text_with(here, "channel:title", &[("name", &self.name)])))
                    .child(div().leading_sm().text_color(muted).child(cac_core::text_with(here, "channel:subtitle", &[("kind", kind_word)]))),
            )
            .children(notice)
            .child(content);
        div()
            .size_full()
            .track_focus(&self.focus)
            .occlude()
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.emit(ChannelClosed);
                    cx.stop_propagation();
                }
            }))
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .bg(background.opacity(0.7))
            .child(dialog)
    }
}
