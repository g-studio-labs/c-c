//! El timbre en pantalla: llamar a alguien a la sala («Invitar»), la fila de
//! «Llamando a…», la tarjeta de quien te llama, sus tonos y el aviso del
//! sistema.
//!
//! Como `InvitePicker.tsx`, `RingRow.tsx` e `IncomingCall.tsx`. Qué tono
//! suena, cuándo se rinde un timbre y a quién se puede llamar lo decide el
//! core (`cac_core::voice_ring`); aquí se pinta y se hace sonar.

use cac_core::{person_initials, ring_clock, VoiceState};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{error_text, locale, tr};
use crate::theme::Leading as _;
use crate::workspace::Workspace;

/// Lo que el timbre lleva entre pintados.
#[derive(Default)]
pub(crate) struct RingUi {
    /// La lista de a quién llamar, abierta.
    pub invite_open: bool,
    /// El último timbre que entró del que se avisó al sistema: uno por
    /// timbre, no uno por pintado.
    pub announced: Option<String>,
    /// La reunión que empieza de la que ya se avisó al sistema (reunión y
    /// hora: la semanal repite id).
    pub meeting_announced: Option<String>,
    /// El reloj de «Llamando · 0:07» está andando.
    pub ticking: bool,
}

/// Una cara redonda con iniciales.
fn face(name: &str, size: f32, text: f32, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .size(px(size))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(theme.accent)
        .text_size(px(text))
        .font_weight(FontWeight::BOLD)
        .text_color(theme.accent_foreground)
        .child(person_initials(name))
}

impl Workspace {
    /// Lo que el timbre hace en cada pintado: el tono que toca, el aviso del
    /// sistema de uno nuevo, y el reloj de «Llamando».
    pub(crate) fn sync_ring(&mut self, voice: &VoiceState, cx: &mut Context<Self>) {
        crate::sound::ring(cac_core::ring_tone_now(voice), cx);
        let incoming = voice.incoming.as_ref().map(|ring| ring.ring_id.clone());
        if incoming.is_some() && incoming != self.ring.announced {
            if let Some(ring) = &voice.incoming {
                crate::notifier::show_ring(ring, cx);
            }
        }
        self.ring.announced = incoming;
        // Te llevaron a otra sala con la llamada: se dice una vez y se limpia.
        if let Some(moved) = &voice.moved {
            let line = cac_core::text_with(locale(cx), "calls:followedMove", &[("title", &moved.title)]);
            self.say(crate::account::AccountNotice { key: "calls:followedMove", fades: true, line: Some(line) }, cx);
            Backend::core(cx).voice().clear_moved();
        }
        let starting = voice.meeting_start.as_ref().map(cac_core::MeetingStart::announcement_key);
        if starting.is_some() && starting != self.ring.meeting_announced {
            if let Some(start) = &voice.meeting_start {
                crate::notifier::show_meeting_start(start, cx);
            }
        }
        self.ring.meeting_announced = starting;
        let ringing = voice.outgoing.as_ref().is_some_and(|ring| !ring.unanswered);
        if ringing && !self.ring.ticking {
            self.ring.ticking = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                let _ = this.update(cx, |this, cx| {
                    this.ring.ticking = false;
                    cx.notify();
                });
            })
            .detach();
        }
    }

    pub(crate) fn toggle_invite(&mut self, cx: &mut Context<Self>) {
        self.ring.invite_open = !self.ring.invite_open;
        if self.ring.invite_open {
            // La gente de la organización, por si no se había traído.
            Backend::run(cx, |core| async move {
                core.comms().load_people().await;
            });
        }
        cx.notify();
    }

    /// El botón «Invitar» de la cabecera de la sala: llama a alguien a
    /// **esta** sala.
    pub(crate) fn invite_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let in_meeting = Backend::snapshot(cx).read(cx).voice.meet_id.is_some();
        let invite = self.invite_button_only(cx);
        if !in_meeting {
            return invite;
        }
        div().flex().flex_none().items_center().gap_2().child(invite).child(self.copy_link_button(cx)).into_any_element()
    }

    /// «Copiar enlace» de la reunión: el enlace de invitado, al portapapeles
    /// (`copiarEnlace` en `VoiceStage.tsx`).
    fn copy_link_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, card, accent) = (theme.border, theme.group_box, theme.accent);
        let label = tr(cx, "calls:copyLink");
        div()
            .id("voice-copy-link")
            .h_8()
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .rounded(px(6.))
            .border_1()
            .border_color(border)
            .bg(card)
            .px(px(10.))
            .text_size(px(13.))
            .hover(move |style| style.bg(accent))
            .cursor_pointer()
            .aria_label(label.clone())
            .on_click(cx.listener(|_, _, window, cx| {
                let answer = Backend::ask(cx, |core| async move { core.voice().guest_link().await });
                cx.spawn_in(window, async move |this, cx| {
                    let Ok(result) = answer.await else { return };
                    let _ = this.update_in(cx, |this, _, cx| match result {
                        Ok(link) => {
                            cx.write_to_clipboard(ClipboardItem::new_string(link));
                            let line = tr(cx, "calls:linkCopied");
                            this.say(crate::account::AccountNotice { key: "calls:linkCopied", fades: true, line: Some(line) }, cx);
                        }
                        Err(error) => {
                            let line = error_text(cx, &error, "common:misc.errSave");
                            this.say(crate::account::AccountNotice { key: "calls:copyLink", fades: true, line: Some(line) }, cx);
                        }
                    });
                })
                .detach();
            }))
            .child(Icon::new(Lucide::Link2).size(px(15.)))
            .child(label)
            .test_support()
            .into_any_element()
    }

    fn invite_button_only(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, card, accent) = (theme.border, theme.group_box, theme.accent);
        let label = tr(cx, "calls:invite");
        div()
            .id("voice-invite")
            .h_8()
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .rounded(px(6.))
            .border_1()
            .border_color(border)
            .bg(card)
            .px(px(10.))
            .text_size(px(13.))
            .hover(move |style| style.bg(accent))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| this.toggle_invite(cx)))
            .aria_label(label.clone())
            .aria_selected(self.ring.invite_open)
            .child(Icon::new(Lucide::UserPlus).size(px(15.)))
            .child(label)
            .test_support()
            .into_any_element()
    }

    /// A quién llamar: la gente de la organización que no está dentro. Sin
    /// buscador: a quien llamas por voz es casi siempre alguien con quien
    /// ya estabas hablando.
    pub(crate) fn render_invite(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.ring.invite_open {
            return None;
        }
        let theme = cx.theme();
        let (popover, border, muted, accent) = (theme.popover, theme.border, theme.muted_foreground, theme.accent);
        let people = Backend::core(cx).voice().invitable();
        let voice = Backend::core(cx).voice().state();
        let in_channel_call = voice.meet_id.is_none() && voice.space_id.is_some();
        let list: AnyElement = if people.is_empty() {
            div().px_3().py_4().text_center().leading_xs().text_color(muted).child(tr(cx, "common:misc.everyoneHere")).into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .children(people.into_iter().map(|person| {
                    let name = person.shown_name().to_string();
                    let (id, called) = (person.id.clone(), name.clone());
                    div()
                        .id(SharedString::from(format!("voice-invite-{}", person.id)))
                        .flex()
                        .items_center()
                        .gap_2p5()
                        .rounded(px(4.))
                        .px_2()
                        .py_1p5()
                        .text_size(px(13.))
                        .hover(move |style| style.bg(accent))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.ring.invite_open = false;
                            let (id, called) = (id.clone(), called.clone());
                            Backend::run(cx, move |core| async move { core.voice().ring(&id, &called).await });
                            cx.notify();
                        }))
                        .aria_label(name.clone())
                        .child(face(&name, 24., 10., cx))
                        .child(div().min_w_0().flex_1().truncate().child(name))
                        .child(Icon::new(Lucide::Phone).size_3p5().flex_none().text_color(muted))
                        .test_support()
                }))
                .into_any_element()
        };
        Some(
            div()
                .id("voice-invite-list")
                .absolute()
                .top(px(56.))
                .right_4()
                .occlude()
                .w(px(256.))
                .max_h(px(288.))
                .overflow_y_scroll()
                .rounded(px(8.))
                .border_1()
                .border_color(border)
                .bg(popover)
                .p_1()
                .shadow_lg()
                .child(list)
                .when(in_channel_call, |popover| {
                    popover.child(
                        div()
                            .id("voice-invite-outside")
                            .mt_1()
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .rounded(px(4.))
                            .border_t_1()
                            .border_color(border)
                            .px_2()
                            .py_1p5()
                            .text_size(px(13.))
                            .hover(move |style| style.bg(accent))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.ring.invite_open = false;
                                this.channel_tabs.update(cx, |tabs, cx| tabs.open_guest_from_call(window, cx));
                                cx.notify();
                            }))
                            .child(Icon::new(Lucide::Link2).size_3p5().flex_none().text_color(muted))
                            .child(tr(cx, "calls:fromCallTitle"))
                            .test_support(),
                    )
                })
                .test_support()
                .into_any_element(),
        )
    }

    /// La fila de «Llamando a X · 0:07», encima de los mandos: cancelar, y al
    /// rendirse «no contestó» con volver a llamar o quitarla.
    pub(crate) fn render_ring_row(&self, voice: &VoiceState, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ring = voice.outgoing.as_ref()?;
        let theme = cx.theme();
        let (border, sidebar, muted, danger, success, card, accent) =
            (theme.border, theme.sidebar, theme.muted_foreground, theme.danger, theme.success, theme.group_box, theme.accent);
        let lang = locale(cx);
        let (title, detail) = if ring.unanswered {
            (ring.name.clone(), tr(cx, "calls:didNotAnswer"))
        } else {
            (
                cac_core::text_with(lang, "calls:ringing", &[("name", &ring.name)]),
                cac_core::text_with(lang, "calls:callingFor", &[("clock", &ring_clock(&ring.started_at, chrono::Utc::now()))]),
            )
        };
        let (user, name) = (ring.user_id.clone(), ring.name.clone());
        let small = |id: &'static str| div().id(id).h_8().flex().items_center().gap_1p5().rounded(px(6.)).border_1().px_3().leading_xs().cursor_pointer();
        let actions: AnyElement = if ring.unanswered {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    small("voice-ring-again")
                        .border_color(border)
                        .bg(card)
                        .hover(move |style| style.bg(accent))
                        .on_click(move |_, _, cx| {
                            let (user, name) = (user.clone(), name.clone());
                            Backend::run(cx, move |core| async move { core.voice().ring(&user, &name).await })
                        })
                        .child(Icon::new(Lucide::RotateCcw).size_3p5())
                        .child(tr(cx, "calls:ringAgain"))
                        .test_support(),
                )
                .child(
                    div()
                        .id("voice-ring-dismiss")
                        .size_8()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(border)
                        .bg(card)
                        .text_color(muted)
                        .cursor_pointer()
                        .on_click(|_, _, cx| Backend::run(cx, |core| async move { core.voice().cancel_ring().await }))
                        .aria_label(tr(cx, "common:last.dismiss"))
                        .child(Icon::new(Lucide::X).size_3p5())
                        .test_support(),
                )
                .into_any_element()
        } else {
            small("voice-ring-cancel")
                .border_color(danger.opacity(0.4))
                .bg(danger.opacity(0.1))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(danger)
                .on_click(|_, _, cx| Backend::run(cx, |core| async move { core.voice().cancel_ring().await }))
                .child(Icon::new(Lucide::PhoneOff).size_3p5())
                .child(tr(cx, "calls:cancelRing"))
                .test_support()
                .into_any_element()
        };
        Some(
            div()
                .id("voice-ring-row")
                .flex()
                .flex_none()
                .items_center()
                .gap_3()
                .border_t_1()
                .border_color(border)
                .bg(sidebar)
                .px_5()
                .py(px(10.))
                .child(face(&ring.name, 36., 12., cx).map(|this| if ring.unanswered { this.opacity(0.5) } else { this.border_2().border_color(success) }))
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().id("voice-ring-title").truncate().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).aria_label(title.clone()).child(title).test_support())
                        .child(div().id("voice-ring-detail").leading_xs().text_color(muted).aria_label(detail.clone()).child(detail).test_support()),
                )
                .child(div().ml_auto().flex_none().child(actions))
                .test_support()
                .into_any_element(),
        )
    }

    /// Quién te llama, encima de todo, estés donde estés.
    pub(crate) fn render_incoming(&self, voice: &VoiceState, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ring = voice.incoming.as_ref()?;
        // Los botones llevan el timbre que se pinta, no el que haya al pulsar.
        let (accepted, declined) = (ring.clone(), ring.clone());
        let theme = cx.theme();
        let (background, card, border, muted, success, danger) = (theme.background, theme.group_box, theme.border, theme.muted_foreground, theme.success, theme.danger);
        let lang = locale(cx);
        let mut detail = match &ring.invite_id {
            Some(_) => cac_core::text_with(lang, "calls:callingYouTo", &[("title", &ring.title)]),
            None => cac_core::text_with(lang, "calls:callingYouToChannel", &[("channel", &ring.space_name)]),
        };
        let inside = voice.occupancy.get(&ring.space_id).map_or(0, Vec::len) as i64;
        if inside > 0 {
            detail.push_str(" · ");
            detail.push_str(&cac_core::text_count(lang, "calls:inVoice", inside));
        }
        Some(
            div()
                .id("voice-incoming")
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(background.opacity(0.85))
                .child(
                    div()
                        .w(px(360.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(border)
                        .bg(card)
                        .p_6()
                        .flex()
                        .flex_col()
                        .items_center()
                        .shadow_2xl()
                        // Una tarjeta por timbre: un clic empezado sobre la de uno no
                        // acaba en la del que llega encima.
                        .id(SharedString::from(ring.ring_id.clone()))
                        .child(face(&ring.from.name, 72., 20., cx).border_2().border_color(success.opacity(0.5)))
                        .child(div().id("voice-incoming-name").mt_4().text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).aria_label(ring.from.name.clone()).child(ring.from.name.clone()).test_support())
                        .child(
                            div()
                                .id("voice-incoming-detail")
                                .mt_1()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_size(px(13.))
                                .text_color(muted)
                                .aria_label(detail.clone())
                                .child(Icon::new(Lucide::Volume2).size_3p5().text_color(success))
                                .child(detail)
                                .test_support(),
                        )
                        .child(
                            div()
                                .mt_5()
                                .w_full()
                                .flex()
                                .gap(px(10.))
                                .child(
                                    div()
                                        .id("voice-incoming-decline")
                                        .h_10()
                                        .flex_1()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .gap_2()
                                        .rounded(px(8.))
                                        .border_1()
                                        .border_color(danger.opacity(0.4))
                                        .bg(danger.opacity(0.1))
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(danger)
                                        .cursor_pointer()
                                        .on_click(move |_, _, cx| {
                                            let ring = declined.clone();
                                            Backend::run(cx, |core| async move { core.voice().decline_ring(ring).await })
                                        })
                                        .child(Icon::new(Lucide::PhoneOff).size_4())
                                        .child(tr(cx, "calls:declineCall"))
                                        .test_support(),
                                )
                                .child(
                                    div()
                                        .id("voice-incoming-join")
                                        .h_10()
                                        .flex_1()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(8.))
                                        .bg(success)
                                        .text_sm()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(background)
                                        .cursor_pointer()
                                        .on_click(move |_, _, cx| {
                                            let ring = accepted.clone();
                                            // A comunicación, donde está la sala.
                                            let core = Backend::core(cx);
                                            core.comms().enter();
                                            Backend::run(cx, |core| async move { core.voice().accept_ring(ring).await });
                                        })
                                        .child(tr(cx, "calls:join"))
                                        .test_support(),
                                ),
                        ),
                )
                .test_support()
                .into_any_element(),
        )
    }

    /// «Empieza ahora»: la reunión de la agenda, encima de todo. Sin sala no
    /// hay a dónde llevar a nadie y sólo se puede descartar.
    pub(crate) fn render_meeting_start(&self, voice: &VoiceState, cx: &mut Context<Self>) -> Option<AnyElement> {
        let start = voice.meeting_start.as_ref().filter(|start| !start.expired(chrono::Utc::now()))?;
        let theme = cx.theme();
        let (background, card, border, muted, success, primary) = (theme.background, theme.group_box, theme.border, theme.muted_foreground, theme.success, theme.primary);
        let lang = locale(cx);
        let when = if start.wall_time.is_empty() { tr(cx, "calls:startsNow") } else { format!("{} · {} {}", tr(cx, "calls:startsNow"), start.wall_time, start.timezone) };
        let has_room = !start.space_id.is_empty();
        let room = if start.space_name.is_empty() { String::new() } else { format!("#{}", start.space_name) };
        let join_label = cac_core::text_with(lang, "calls:joinRoom", &[("room", &start.space_name)]);
        let button = |id: &'static str| div().id(id).h_10().flex_1().flex().items_center().justify_center().rounded(px(8.)).text_sm().font_weight(FontWeight::SEMIBOLD).cursor_pointer();
        let mut actions = div().mt_5().w_full().flex().gap(px(10.));
        if has_room {
            actions = actions
                .child(
                    button("meeting-start-join")
                        .bg(primary)
                        .text_color(theme.primary_foreground)
                        .on_click(|_, _, cx| {
                            // A comunicación, donde está la sala.
                            Backend::core(cx).comms().enter();
                            Backend::run(cx, |core| async move {
                                // Delante, el canal de la reunión y no el que
                                // ya estaba, aunque sea de otra organización
                                // (`goInOrg` en `MeetingCall.tsx`).
                                if let Some(start) = core.voice().state().meeting_start.filter(|start| !start.space_id.is_empty()) {
                                    let org_id = Some(start.org_id).filter(|id| !id.is_empty());
                                    let conversation = cac_core::Conversation::Channel { space_id: start.space_id };
                                    core.notices().open(cac_core::NoticeTarget { conversation, org_id, message_id: None }).await;
                                }
                                core.voice().start_meeting_now().await;
                            });
                        })
                        .child(join_label)
                        .test_support(),
                )
                .child(
                    button("meeting-start-dismiss")
                        .text_color(muted)
                        .on_click(|_, _, cx| Backend::core(cx).voice().dismiss_meeting_start())
                        .child(tr(cx, "calls:dismissStart"))
                        .test_support(),
                );
        } else {
            actions = actions.child(
                button("meeting-start-dismiss")
                    .border_1()
                    .border_color(border)
                    .on_click(|_, _, cx| Backend::core(cx).voice().dismiss_meeting_start())
                    .child(tr(cx, "calls:gotIt"))
                    .test_support(),
            );
        }
        Some(
            div()
                .id("meeting-start")
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(background.opacity(0.85))
                .child(
                    div()
                        .w(px(360.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(border)
                        .bg(card)
                        .p_6()
                        .flex()
                        .flex_col()
                        .items_center()
                        .shadow_2xl()
                        .child(div().id("meeting-start-title").text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).aria_label(start.title.clone()).child(start.title.clone()).test_support())
                        .child(div().id("meeting-start-when").mt_1().text_size(px(13.)).text_color(muted).aria_label(when.clone()).child(when).test_support())
                        .when(!room.is_empty(), |card| card.child(div().mt_1().flex().items_center().gap_1p5().text_size(px(13.)).text_color(muted).child(Icon::new(Lucide::Volume2).size_3p5().text_color(success)).child(room)))
                        .child(actions),
                )
                .test_support()
                .into_any_element(),
        )
    }
}
