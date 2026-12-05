//! La sala de espera en pantalla: quién pide entrar a una reunión, con
//! «Dejar entrar» y «Rechazar», y el aviso del sistema de cada llegada.
//!
//! Como la franja de `VoiceStage.tsx` y el `call:knock` de
//! `use-report-events.ts`. Quién espera y a quién se le enseña lo decide el
//! core (`cac_core::call_lobby`).
//!
//! Dentro de la sala va encima de los mandos, como en Tauri. Fuera de ella
//! (la sala minimizada, o una reunión que creaste y en la que no estás) va
//! como tarjeta en la esquina: alguien espera delante de una puerta y no se
//! puede quedar escondido detrás de la mini.

use std::collections::HashSet;

use cac_core::{lobbies_for, MeetingLobby, VoiceState};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{locale, tr};
use crate::theme::Leading as _;
use crate::workspace::Workspace;

/// Lo que la sala de espera lleva entre pintados.
#[derive(Default)]
pub(crate) struct LobbyUi {
    /// A quién ya se le dio el aviso del sistema: uno por llegada.
    announced: HashSet<String>,
    /// Lo que no salió al decidir (no un «otro ya decidió», que no es fallo).
    pub error: Option<String>,
    /// Hay una decisión en camino: los botones no se pulsan dos veces.
    busy: Option<String>,
}

fn me(cx: &App) -> String {
    Backend::snapshot(cx).read(cx).session.as_ref().map(|session| session.id.clone()).unwrap_or_default()
}

impl Workspace {
    /// El aviso del sistema de cada llegada a una reunión que te toca. El
    /// core sólo apunta en `knocks` las que te tocan, y las guarda todas:
    /// varias pueden llegar entre dos pintados.
    pub(crate) fn sync_lobby(&mut self, voice: &VoiceState, cx: &mut Context<Self>) {
        for knock in &voice.knocks {
            let key = format!("{}:{}", knock.invite_id, knock.guest.id);
            if self.lobby.announced.insert(key) {
                crate::notifier::show_knock(knock, cx);
            }
        }
    }

    fn decide(&mut self, invite: String, guest: String, admit: bool, cx: &mut Context<Self>) {
        if self.lobby.busy.is_some() {
            return;
        }
        self.lobby.busy = Some(guest.clone());
        self.lobby.error = None;
        cx.notify();
        let answer = Backend::ask(cx, move |core| async move {
            let voice = core.voice();
            if admit {
                voice.admit_guest(&invite, &guest).await
            } else {
                voice.reject_guest(&invite, &guest).await
            }
        });
        cx.spawn(async move |this, cx| {
            let result = answer.await.unwrap_or(Ok(()));
            let _ = this.update(cx, |this, cx| {
                this.lobby.busy = None;
                if let Err(error) = result {
                    this.lobby.error = Some(cac_core::error_phrase(locale(cx), &error, Some("common:misc.errSave")));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Una reunión con quien espera: el título (si no es la sala abierta),
    /// cuántos, y una fila por persona.
    fn lobby_block(&self, lobby: &MeetingLobby, here: bool, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let (primary, muted, border, card, danger, success, background) =
            (theme.primary, theme.muted_foreground, theme.border, theme.group_box, theme.danger, theme.success, theme.background);
        let lang = locale(cx);
        let count = cac_core::text_count(lang, "calls:waitingRoom", lobby.guests.len() as i64);
        let heading = if here || lobby.title.is_empty() { count } else { format!("{} · {count}", lobby.title) };
        let busy = self.lobby.busy.clone();
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(primary).truncate().child(heading))
            .children(lobby.guests.iter().map(|guest| {
                let waiting = busy.as_deref() != Some(guest.id.as_str());
                let (invite_no, guest_no) = (lobby.invite_id.clone(), guest.id.clone());
                let (invite_yes, guest_yes) = (lobby.invite_id.clone(), guest.id.clone());
                div()
                    .id(SharedString::from(format!("voice-lobby-guest-{}", guest.id)))
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(13.))
                    .child(div().id(SharedString::from(format!("voice-lobby-name-{}", guest.id))).min_w_0().flex_1().truncate().aria_label(guest.name.clone()).child(guest.name.clone()).test_support())
                    .child(
                        div()
                            .id(SharedString::from(format!("voice-lobby-reject-{}", guest.id)))
                            .h_7()
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(border)
                            .bg(card)
                            .px_2()
                            .leading_xs()
                            .text_color(muted)
                            .hover(move |style| style.text_color(danger))
                            .when(waiting, |this| this.cursor_pointer())
                            .when(!waiting, |this| this.opacity(0.5))
                            .on_click(cx.listener(move |this, _, _, cx| this.decide(invite_no.clone(), guest_no.clone(), false, cx)))
                            .child(Icon::new(Lucide::X).size_3p5())
                            .child(tr(cx, "calls:reject"))
                            .test_support(),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("voice-lobby-admit-{}", guest.id)))
                            .h_7()
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(6.))
                            .bg(success)
                            .px_2()
                            .leading_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(background)
                            .when(waiting, |this| this.cursor_pointer())
                            .when(!waiting, |this| this.opacity(0.5))
                            .on_click(cx.listener(move |this, _, _, cx| this.decide(invite_yes.clone(), guest_yes.clone(), true, cx)))
                            .child(Icon::new(Lucide::Check).size_3p5())
                            .child(tr(cx, "calls:admit"))
                            .test_support(),
                    )
                    .test_support()
            }))
    }

    fn lobby_error(&self, cx: &App) -> Option<AnyElement> {
        let error = self.lobby.error.clone()?;
        Some(div().id("voice-lobby-error").leading_xs().text_color(cx.theme().danger).aria_label(error.clone()).child(error).test_support().into_any_element())
    }

    /// Dentro de la sala, encima de los mandos: quién espera en esta reunión.
    pub(crate) fn render_lobby_row(&self, voice: &VoiceState, cx: &mut Context<Self>) -> Option<AnyElement> {
        let here = voice.meet_id.as_deref()?;
        let lobby = voice.lobbies.iter().find(|lobby| lobby.invite_id == here && !lobby.guests.is_empty())?.clone();
        let theme = cx.theme();
        let (border, primary) = (theme.border, theme.primary);
        Some(
            div()
                .id("voice-lobby")
                .flex()
                .flex_none()
                .flex_col()
                .gap_1()
                .border_t_1()
                .border_color(border)
                .bg(primary.opacity(0.05))
                .px_4()
                .py_2()
                .child(self.lobby_block(&lobby, true, cx))
                .children(self.lobby_error(cx))
                .test_support()
                .into_any_element(),
        )
    }

    /// Fuera de la sala: las reuniones que te tocan con alguien esperando,
    /// en una tarjeta en la esquina.
    pub(crate) fn render_lobby_card(&self, voice: &VoiceState, stage_shown: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let here = voice.meet_id.as_deref().filter(|_| stage_shown);
        let lobbies: Vec<MeetingLobby> = lobbies_for(voice, &me(cx)).into_iter().filter(|lobby| Some(lobby.invite_id.as_str()) != here).collect();
        if lobbies.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let (border, card) = (theme.border, theme.group_box);
        let blocks: Vec<Div> = lobbies.iter().map(|lobby| self.lobby_block(lobby, false, cx)).collect();
        Some(
            div()
                .id("voice-lobby-card")
                .absolute()
                .bottom_4()
                .right_4()
                .w(px(340.))
                .occlude()
                .flex()
                .flex_col()
                .gap_3()
                .rounded(px(10.))
                .border_1()
                .border_color(border)
                .bg(card)
                .shadow_2xl()
                .p_4()
                .children(blocks)
                .children(self.lobby_error(cx))
                .test_support()
                .into_any_element(),
        )
    }
}
