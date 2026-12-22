//! La voz en pantalla: quién anda por cada canal, la puerta de la cabecera,
//! la sala y la llamada minimizada.
//!
//! Qué se pinta lo decide el core (`cac_core::voice`): quién cuenta, qué
//! dice la cabecera, si un fallo es de este canal. Aquí se copia cómo se ve
//! la app de Tauri (`ChannelsSection.tsx`, `VoiceBar.tsx`, `VoiceStage.tsx`,
//! `VoiceTile.tsx`, `VoiceControls.tsx`, `VoiceMini.tsx`) y se le pasa cada
//! gesto.
//!
//! El audio no pasa por aquí: lo lleva el motor (`voice_engine.rs`). El
//! vídeo, tampoco: cada vídeo es un `voice_video::VideoTile` que toma sus
//! fotogramas del motor; aquí sólo se decide dónde va.

use cac_core::{person_initials, voice_error_phrase, voice_layout, voice_room_name, voice_status, Publishing, StageItem, VideoSource, VoiceLayout, VoicePeer, VoicePhase, VoiceState, VoiceTile};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{locale, tr};
use crate::system::Os;
use crate::theme::Leading as _;
use crate::voice_video::{VideoTile, VideoWall};

/// La barra de mandos: el `h-21` de `VoiceControls.tsx`.
const CONTROLS_HEIGHT: f32 = 84.;
/// La cabecera de la sala: `h-13`.
const STAGE_HEADER_HEIGHT: f32 = 52.;

fn voice(cx: &App) -> &VoiceState {
    &Backend::snapshot(cx).read(cx).voice
}

/// Quién está en la voz de un canal, sin haber entrado.
pub fn occupants<'a>(space_id: &str, cx: &'a App) -> &'a [VoicePeer] {
    voice(cx).occupancy.get(space_id).map(Vec::as_slice).unwrap_or(&[])
}

fn peer_name(peer: &VoicePeer) -> String {
    if peer.name.is_empty() { peer.identity.clone() } else { peer.name.clone() }
}

/// Una cara redonda con iniciales (`grid size-5 rounded-full bg-accent
/// text-[10px] font-bold text-accent-foreground`).
fn face(initials: String, size: f32, text: f32, cx: &App) -> Div {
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
        .child(initials)
}

/// Junto al nombre de un canal: el altavoz verde con cuántos hay dentro, y
/// sus nombres al pasar el ratón. Va antes del contador de no leídos: una
/// conversación en curso es más urgente que un mensaje de ayer.
pub fn occupancy_count(space_id: &str, cx: &App) -> Option<AnyElement> {
    let peers = occupants(space_id, cx);
    if peers.is_empty() {
        return None;
    }
    let names: Vec<String> = peers.iter().map(peer_name).collect();
    let label = cac_core::text_with(locale(cx), "nav:comms.inVoice", &[("names", &names.join(", "))]);
    let success = cx.theme().success;
    Some(
        div()
            .id(SharedString::from(format!("comms-channel-{space_id}-voice")))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .text_size(px(10.))
            .text_color(success)
            .tooltip({
                let label = label.clone();
                move |window, cx| Tooltip::new(label.clone()).build(window, cx)
            })
            .aria_label(label)
            .child(Icon::new(Lucide::Volume2).size_3())
            .child(peers.len().to_string())
            .test_support()
            .into_any_element(),
    )
}

/// Debajo de un canal, quién está hablando ahí, con nombre y cara, como
/// cuelgan en Discord: el número dice «hay dos»; esto dice «son Marta y
/// Luis», que es con lo que uno decide si entrar.
pub fn occupancy_list(space_id: &str, cx: &App) -> Option<AnyElement> {
    let peers = occupants(space_id, cx);
    if peers.is_empty() {
        return None;
    }
    let foreground = cx.theme().foreground;
    Some(
        div()
            .id(SharedString::from(format!("comms-channel-{space_id}-voice-people")))
            .flex()
            .flex_col()
            .gap(px(2.))
            .py(px(2.))
            .pl_7()
            .children(peers.iter().map(|peer| {
                let name = peer_name(peer);
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py(px(2.))
                    .child(face(person_initials(&name), 20., 10., cx))
                    .child(div().min_w_0().truncate().leading_xs().text_color(foreground).child(name))
            }))
            .test_support()
            .into_any_element(),
    )
}

fn join_channel(space_id: String, cx: &App) {
    Backend::run(cx, move |core| async move { core.voice().join_channel(&space_id, None, None).await });
}

/// En la cabecera de un canal: entrar a su voz, o volver a la llamada que ya
/// tienes ahí con el silencio a mano (es lo único que se pide con prisa
/// desde fuera de la llamada).
pub fn voice_bar(space_id: &str, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (success, danger, muted, foreground, accent, border, card) =
        (theme.success, theme.danger, theme.muted_foreground, theme.foreground, theme.accent, theme.border, theme.group_box);
    let state = voice(cx).clone();
    if state.in_channel(space_id) {
        let mic = state.mic;
        let mute_label = format!("{} ({})", tr(cx, if mic { "common:last.mute" } else { "common:last.unmute" }), mute_shortcut());
        return div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .child(
                div()
                    .id("voice-back")
                    .h_8()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(14.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(success.opacity(0.4))
                    .bg(success.opacity(0.1))
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(success)
                    .cursor_pointer()
                    .on_click(|_, _, cx| Backend::core(cx).voice().open_stage())
                    .aria_label(tr(cx, "common:last.backToCall"))
                    .child(div().size_1p5().rounded_full().bg(success))
                    .child(tr(cx, "common:last.backToCall"))
                    .test_support(),
            )
            .child(
                div()
                    .id("voice-bar-mic")
                    .size_8()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if mic { border } else { danger.opacity(0.4) })
                    .bg(card)
                    .text_color(if mic { foreground } else { danger })
                    .hover(move |style| style.bg(accent))
                    .cursor_pointer()
                    .on_click(|_, _, cx| Backend::core(cx).voice().toggle_mic())
                    .tooltip({
                        let label = mute_label.clone();
                        move |window, cx| Tooltip::new(label.clone()).build(window, cx)
                    })
                    .aria_label(mute_label)
                    .aria_selected(!mic)
                    .child(Icon::new(if mic { Lucide::Mic } else { Lucide::MicOff }).size_3p5())
                    .test_support(),
            )
            .into_any_element();
    }
    // Sólo el fallo de **este** canal: uno de otra llamada pintaría de rojo
    // el botón de todos.
    let failure = state.error.as_ref().filter(|error| error.space_id.as_deref() == Some(space_id)).map(|error| voice_error_phrase(error, locale(cx)));
    let inside = occupants(space_id, cx).to_vec();
    let joining = state.phase == VoicePhase::Joining;
    let label = failure.clone().unwrap_or_else(|| tr(cx, "common:last.joinVoiceChannel"));
    let target = space_id.to_string();
    let lead: AnyElement = if joining {
        Spinner::new().color(muted).with_size(px(14.)).into_any_element()
    } else if !inside.is_empty() {
        div()
            .flex()
            .items_center()
            .children(inside.iter().take(3).enumerate().map(|(index, peer)| {
                face(person_initials(&peer_name(peer)), 20., 10., cx).when(index > 0, |this| this.ml(px(-6.)).border_1().border_color(theme.background))
            }))
            .into_any_element()
    } else {
        Icon::new(Lucide::Volume2).size_3p5().into_any_element()
    };
    let button = div()
        .id("voice-join")
        .h_8()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .pl_2()
        .pr_3()
        .rounded(px(8.))
        .border_1()
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .map(|this| {
            if failure.is_some() {
                this.border_color(danger.opacity(0.4)).text_color(danger)
            } else if !inside.is_empty() {
                this.border_color(success.opacity(0.4)).bg(success.opacity(0.1)).text_color(success)
            } else {
                this.border_color(border).text_color(muted).hover(move |style| style.bg(accent).text_color(foreground))
            }
        })
        .when(!joining, |this| this.cursor_pointer().on_click(move |_, _, cx| join_channel(target.clone(), cx)))
        .tooltip({
            let label = label.clone();
            move |window, cx| Tooltip::new(label.clone()).build(window, cx)
        })
        .aria_label(label)
        .child(lead)
        .child(tr(cx, "common:last.joinVoice"))
        .test_support();
    // El porqué junto al botón, no sólo en su ayuda: hasta el siguiente
    // intento sigue a la vista.
    let reason = failure.map(|reason| {
        div()
            .id("voice-join-error")
            .min_w_0()
            .max_w(px(260.))
            .truncate()
            .text_size(px(12.))
            .text_color(danger)
            .aria_label(reason.clone())
            .child(reason)
            .test_support()
    });
    div().flex().flex_none().items_center().gap_2().child(button).children(reason).into_any_element()
}

/// Cómo se nombra el atajo de silenciarse en este sistema.
fn mute_shortcut() -> &'static str {
    if Os::current() == Os::MacOs {
        "⌘⇧M"
    } else {
        "Ctrl+Shift+M"
    }
}

const MIC_FAILURES: [&str; 6] = ["voice-no-mic", "voice-mic-open", "voice-mic-busy", "voice-mic-denied", "voice-mic-timeout", "voice-mic-thread-died"];

/// La página de los ajustes de privacidad que arregla un fallo, donde el
/// sistema tiene una: «Activar micrófono» o «Activar cámara» la abre de un
/// clic, sin explicar dónde está. Un micrófono que no aparece cuenta
/// también: con el permiso quitado, Windows puede no enseñar ninguno. De la
/// cámara sólo el permiso negado: sin webcam, su botón ya sale apagado. La
/// «Grabación de pantalla» sólo existe en macOS.
pub(crate) fn settings_url(code: &str, os: Os) -> Option<&'static str> {
    if code == "voice-screen-permission" {
        return (os == Os::MacOs).then_some("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture");
    }
    let camera = code == "voice-camera-denied";
    if !camera && !MIC_FAILURES.contains(&code) {
        return None;
    }
    match (os, camera) {
        (Os::Windows, false) => Some("ms-settings:privacy-microphone"),
        (Os::MacOs, false) => Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"),
        (Os::Windows, true) => Some("ms-settings:privacy-webcam"),
        (Os::MacOs, true) => Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Camera"),
        (Os::Linux, _) => None,
    }
}

/// Cómo se llama el botón que abre esa página.
fn settings_label(code: &str) -> &'static str {
    match code {
        "voice-camera-denied" => "common:voice.enableCamera",
        "voice-screen-permission" => "common:voice.enableScreenRecording",
        _ => "common:voice.enableMic",
    }
}

/// Qué hacer ante un fallo de la voz, cuando no basta el botón de los
/// ajustes: en Linux, qué revisar; sin micrófono, conectar uno; sin motor,
/// con qué sí se puede llamar.
pub(crate) fn help_key(code: &str, os: Os) -> Option<&'static str> {
    match code {
        _ if MIC_FAILURES.contains(&code) && os == Os::Linux => Some("common:voice.micHelpLinux"),
        // La página abre, pero el interruptor que cuenta para cac (las apps
        // de escritorio) está abajo del todo y se pasa por alto.
        "voice-mic-denied" if os == Os::Windows => Some("common:voice.micDeniedWindows"),
        // Con el permiso quitado Windows esconde los micrófonos: conectar uno
        // no basta, y el botón abre la página sin decir cuál interruptor.
        "voice-no-mic" | "voice-mic-open" if os == Os::Windows => Some("common:voice.noMicWindows"),
        "voice-no-mic" => Some("common:voice.plugMic"),
        "voice-not-in-this-app" => Some("common:voice.notInThisAppHelp"),
        _ => None,
    }
}

/// En qué sistema se pinta: el de verdad, salvo en las pruebas, que miran
/// los botones de los otros.
pub struct ThisOs(pub Os);

impl Global for ThisOs {}

fn this_os(cx: &App) -> Os {
    cx.try_global::<ThisOs>().map_or_else(Os::current, |os| os.0)
}

/// Con qué se abre una página de ajustes. Existe para las pruebas: sin él se
/// abre de verdad, por `cac_mcp::host` (nunca por GPUI: ver
/// `files::open_with_system`).
pub struct SettingsOpener(pub std::sync::Arc<dyn Fn(&str) + Send + Sync>);

impl Global for SettingsOpener {}

fn open_settings(url: &'static str, cx: &mut App) {
    if let Some(opener) = cx.try_global::<SettingsOpener>().map(|opener| opener.0.clone()) {
        opener(url);
        return;
    }
    cx.background_executor()
        .spawn(async move {
            if let Err(error) = cac_mcp::host::open_settings_page(url) {
                log::warn!("voz: no se abrieron los ajustes de privacidad: {error}");
            }
        })
        .detach();
}

/// El aviso de un fallo de voz: qué pasó, qué hacer, y el botón de los
/// ajustes si su sistema lo tiene.
fn voice_notice(id: &'static str, tint: Hsla, phrase: String, code: &str, dismiss: Option<&'static str>, cx: &App) -> Stateful<Div> {
    let os = this_os(cx);
    let help = help_key(code, os).map(|key| tr(cx, key));
    let settings = settings_button(id, tint, code, |button| button.mt_1().self_start(), cx);
    notice(id, tint, phrase, help, settings, dismiss, cx)
}

/// El botón que abre los ajustes de privacidad de un fallo, si su sistema
/// los tiene (`settings_url`). `place` lo coloca en quien lo lleva.
fn settings_button(id: &'static str, tint: Hsla, code: &str, place: impl FnOnce(Stateful<Div>) -> Stateful<Div>, cx: &App) -> Option<AnyElement> {
    let url = settings_url(code, this_os(cx))?;
    let label = tr(cx, settings_label(code));
    Some(
        place(div().id(SharedString::from(format!("{id}-settings"))))
            .flex_none()
            .w_auto()
            .px_2()
            .py_1()
            .rounded(px(6.))
            .bg(tint)
            .text_color(cx.theme().primary_foreground)
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .on_click(move |_, _, cx| open_settings(url, cx))
            .aria_label(label.clone())
            .child(label)
            .test_support()
            .into_any_element(),
    )
}

/// Un aviso de la voz con su qué hacer debajo. El color del botón solo no
/// se lee (así llegó la foto de Windows de la 585).
fn notice(id: &'static str, tint: Hsla, phrase: String, help: Option<String>, action: Option<AnyElement>, dismiss: Option<&'static str>, cx: &App) -> Stateful<Div> {
    let foreground = cx.theme().foreground;
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_start()
        .gap_2()
        .rounded(px(8.))
        .border_1()
        .border_color(tint.opacity(0.4))
        .bg(tint.opacity(0.08))
        .px_3()
        .py(px(10.))
        .text_size(px(13.))
        .leading_sm()
        .child(Icon::new(Lucide::CircleAlert).size(px(15.)).flex_none().mt(px(2.)).text_color(tint))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().id(SharedString::from(format!("{id}-text"))).font_weight(FontWeight::SEMIBOLD).text_color(tint).aria_label(phrase.clone()).child(phrase).test_support())
                .children(help.map(|help| div().id(SharedString::from(format!("{id}-help"))).text_color(foreground).aria_label(help.clone()).child(help).test_support()))
                .children(action),
        )
        .children(dismiss.map(|dismiss| {
            div()
                .id(dismiss)
                .flex_none()
                .rounded(px(4.))
                .p(px(2.))
                .text_color(tint)
                .cursor_pointer()
                .on_click(|_, _, cx| Backend::core(cx).voice().clear_error())
                .aria_label(tr(cx, "common:last.dismiss"))
                .child(Icon::new(Lucide::X).size_3p5())
                .test_support()
        }))
}

/// El fallo de entrar a la voz de este canal, dicho con su qué hacer, encima
/// de lo que se escribe; hasta que se quita o se vuelve a intentar.
fn failure_banner(space_id: &str, cx: &App) -> Option<AnyElement> {
    let state = voice(cx);
    let error = state.error.as_ref().filter(|error| state.phase == VoicePhase::Out && error.space_id.as_deref() == Some(space_id))?;
    let phrase = voice_error_phrase(error, locale(cx));
    Some(voice_notice("voice-failure", cx.theme().danger, phrase, &error.code, Some("voice-failure-dismiss"), cx).mx_3().mb_2().test_support().into_any_element())
}

/// Encima de lo que se escribe, en un canal donde se está hablando y tú no:
/// sin esto te enteras de la conversación en curso media hora tarde. Se va
/// en cuanto entras. Si entrar acaba de fallar, en su sitio va el porqué.
pub fn in_call_banner(space_id: &str, cx: &App) -> Option<AnyElement> {
    if let Some(failure) = failure_banner(space_id, cx) {
        return Some(failure);
    }
    let peers = occupants(space_id, cx);
    if peers.is_empty() || voice(cx).in_channel(space_id) {
        return None;
    }
    let theme = cx.theme();
    let (success, muted) = (theme.success, theme.muted_foreground);
    let names: Vec<String> = peers.iter().map(peer_name).collect();
    let people = cac_core::join_names(&names, locale(cx));
    let count = names.len() as i64;
    let phrase = cac_core::text_with(locale(cx), &format!("common:voice.inChannel_{}", if count == 1 { "one" } else { "other" }), &[("people", &people), ("count", &count.to_string())]);
    let target = space_id.to_string();
    Some(
        div()
            .id("voice-in-progress")
            .mx_3()
            .mb_2()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.))
            .rounded(px(8.))
            .border_1()
            .border_dashed()
            .border_color(success.opacity(0.3))
            .bg(success.opacity(0.05))
            .px_3()
            .py(px(10.))
            .text_size(px(13.))
            .text_color(muted)
            .child(Icon::new(Lucide::Volume2).size(px(15.)).flex_none().text_color(success))
            .child(div().id("voice-in-progress-text").min_w_0().truncate().aria_label(phrase.clone()).child(phrase).test_support())
            .child(
                div()
                    .id("voice-in-progress-join")
                    .ml_auto()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(success)
                    .cursor_pointer()
                    .on_click(move |_, _, cx| join_channel(target.clone(), cx))
                    .child(tr(cx, "common:voice.join"))
                    .test_support(),
            )
            .test_support()
            .into_any_element(),
    )
}

/// El chip REC: lo que se graba es la llamada entera, no un botón, y quien
/// mire la pantalla un segundo tiene que verlo sin buscarlo.
fn rec_chip(state: &VoiceState, cx: &App) -> Option<AnyElement> {
    let recording = state.recording.as_ref()?;
    let danger = cx.theme().danger;
    let by = state.people.iter().find(|peer| peer.identity == recording.by).map(peer_name);
    let label = match by {
        Some(name) => cac_core::text_with(locale(cx), "recordings:chip", &[("name", &name)]),
        None => tr(cx, "recordings:chipUnknown"),
    };
    Some(
        div()
            .id("voice-rec")
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .rounded_full()
            .border_1()
            .border_color(danger.opacity(0.4))
            .bg(danger.opacity(0.1))
            .px_2()
            .py(px(2.))
            .text_size(px(11.))
            .font_weight(FontWeight::BOLD)
            .text_color(danger)
            .tooltip({
                let label = label.clone();
                move |window, cx| Tooltip::new(label.clone()).build(window, cx)
            })
            .aria_label(label.clone())
            .child(div().size_1p5().rounded_full().bg(danger))
            .child(label)
            .test_support()
            .into_any_element(),
    )
}

/// Un botón de la cabecera de la sala (`h-8 rounded-md border bg-card px-2.5
/// text-[13px]`).
fn header_button(id: &'static str, icon: Lucide, label: String, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let (border, card, accent) = (theme.border, theme.group_box, theme.accent);
    div()
        .id(id)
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
        .child(Icon::new(icon).size(px(15.)))
        .child(label)
}

/// El vídeo de alguien, si está encendido y hay quien lo pinte.
fn video_of(wall: Option<&Entity<VideoWall>>, identity: &str, source: VideoSource, cx: &App) -> Option<Entity<VideoTile>> {
    wall.and_then(|wall| wall.read(cx).tile(identity, source))
}

/// Un recuadro de la sala. El borde verde es el **único** indicador de que
/// alguien habla: con cuatro recuadros lo que se busca es cuál se ha
/// encendido, y el contorno es lo más rápido de leer.
///
/// Con la cámara encendida, el vídeo tapa la cara; hasta el primer fotograma
/// se ve la cara (no hay «cargando»: en Tauri tampoco). Pulsarlo lo lleva al
/// escenario. `compact` es el de la tira del escenario (`h-30`).
fn tile(tile: &VoiceTile, video: Option<Entity<VideoTile>>, compact: bool, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (success, border, card, danger, background) = (theme.success, theme.border, theme.group_box, theme.danger, theme.background);
    let muted_label = cac_core::text_with(locale(cx), "common:voice.isMuted", &[("name", &tile.name)]);
    div()
        .id(SharedString::from(format!("voice-tile-{}", tile.identity)))
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded(px(12.))
        .border_2()
        .border_color(if tile.speaking { success } else { border })
        .bg(card)
        .aria_label(tile.name.clone())
        .aria_selected(tile.speaking)
        .when(compact, |this| this.flex_none().h(px(120.)))
        .child(if compact { face(tile.initials.clone(), 44., 14., cx) } else { face(tile.initials.clone(), 84., 24., cx) })
        .when_some(video.filter(|_| tile.camera), |this, video| {
            let identity = tile.identity.clone();
            let label = tr(cx, "calls:toStage");
            this.child(div().absolute().inset_0().child(video))
                .cursor_pointer()
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                .on_click(move |_, _, cx| Backend::core(cx).voice().toggle_focus(&identity, VideoSource::Camera))
        })
        .child(
            div()
                .absolute()
                .bottom_3()
                .left_3()
                .max_w(relative(0.7))
                .rounded_full()
                .bg(background.opacity(0.7))
                .px(px(10.))
                .py_1()
                .text_size(px(13.))
                .flex()
                .items_center()
                .gap_1p5()
                .child(div().truncate().child(tile.name.clone()))
                .when(tile.guest, |this| {
                    this.child(
                        div()
                            .flex_none()
                            .rounded_full()
                            .bg(theme.primary.opacity(0.15))
                            .px_1p5()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.primary)
                            .child(tr(cx, "calls:guestBadge")),
                    )
                }),
        )
        .when(cac_core::is_guest_identity(&tile.identity), |this| {
            let name = tile.name.clone();
            let identity = tile.identity.clone();
            let label = cac_core::text_with(locale(cx), "calls:removeGuest", &[("name", &name)]);
            this.child(
                div()
                    .id(SharedString::from(format!("voice-tile-{}-remove", tile.identity)))
                    .absolute()
                    .top_3()
                    .right_3()
                    .flex()
                    .rounded_full()
                    .bg(background.opacity(0.7))
                    .p_1p5()
                    .text_color(theme.muted_foreground)
                    .hover(move |style| style.text_color(danger))
                    .cursor_pointer()
                    .aria_label(label.clone())
                    .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                    // Sacar a alguien es de quien lo ve: se pregunta primero.
                    .on_click(move |_, window, cx| {
                        let lang = locale(cx);
                        let title = cac_core::text_with(lang, "calls:removeGuestTitle", &[("name", &name)]);
                        let body = cac_core::text(lang, "calls:removeGuestBody");
                        let (confirm, cancel) = (cac_core::text(lang, "calls:removeGuestAction"), cac_core::text(lang, "common:action.cancel"));
                        let answer = window.prompt(PromptLevel::Warning, &title, Some(&body), &[confirm.as_str(), cancel.as_str()], cx);
                        let (identity, name) = (identity.clone(), name.clone());
                        window
                            .spawn(cx, async move |cx| {
                                if answer.await != Ok(0) {
                                    return;
                                }
                                let removed = cx.update(|_, cx| Backend::ask(cx, move |core| async move { core.voice().remove_guest(&identity).await }));
                                let Ok(removed) = removed else { return };
                                // Se dice cuando el servidor lo hizo, no al pulsar.
                                if let Ok(Ok(())) = removed.await {
                                    let _ = cx.update(|_, cx| crate::account::say_org_line(cac_core::AlertText::line("calls:removed", &[("name", &name)]), cx));
                                }
                            })
                            .detach();
                    })
                    .child(Icon::new(Lucide::UserX).size(px(15.)))
                    .test_support(),
            )
        })
        // El icono y no la palabra: en un recuadro pequeño «Silenciado» tapa
        // el nombre, y el micrófono tachado se entiende en cualquier idioma.
        .when(tile.muted, |this| {
            this.child(
                div()
                    .id(SharedString::from(format!("voice-tile-{}-muted", tile.identity)))
                    .absolute()
                    .bottom_3()
                    .right_3()
                    .rounded_full()
                    .bg(background.opacity(0.7))
                    .p_1p5()
                    .text_color(danger)
                    .aria_label(muted_label)
                    .child(Icon::new(Lucide::MicOff).size(px(15.)))
                    .test_support(),
            )
        })
        .test_support()
        .into_any_element()
}

/// De qué color se enciende un mando: rojo lo que apaga algo tuyo
/// (silencio, sordera), cian lo que saca algo tuyo a la sala (cámara,
/// pantalla). El `tone` de `Round` en `VoiceControls.tsx`.
#[derive(Clone, Copy)]
enum Tone {
    Danger,
    Primary,
}

/// Un mando redondo de la barra (`Round` en `VoiceControls.tsx`): rojo
/// cuando está «activo» (silenciado, sordo).
pub(crate) fn round_button(id: &'static str, icon: Lucide, label: String, active: bool, cx: &App) -> Stateful<Div> {
    round(id, icon, label, active, cx)
}

/// El botón de grabar: un círculo relleno, y un cuadrado mientras se graba
/// (como el de `VoiceControls.tsx`, que se dibuja porque el de lucide va en
/// trazo). Gira mientras empezar o parar está en camino.
pub(crate) fn record_button(recording: bool, busy: bool, cx: &App) -> Stateful<Div> {
    let danger = cx.theme().danger;
    let content = if busy {
        div().id("voice-record-busy").child(Spinner::new().with_size(px(20.))).test_support().into_any_element()
    } else if recording {
        div().size(px(14.)).rounded(px(3.)).bg(danger).into_any_element()
    } else {
        div().size(px(16.)).rounded_full().bg(danger).into_any_element()
    };
    round_with("voice-record", content, tr(cx, if recording { "recordings:stop" } else { "recordings:record" }), recording, Tone::Danger, cx)
}

fn round(id: &'static str, icon: Lucide, label: String, active: bool, cx: &App) -> Stateful<Div> {
    round_with(id, Icon::new(icon).size_5().into_any_element(), label, active, Tone::Danger, cx)
}

fn round_with(id: &'static str, content: AnyElement, label: String, active: bool, tone: Tone, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let (border, card, foreground, accent) = (theme.border, theme.group_box, theme.foreground, theme.accent);
    let lit = match tone {
        Tone::Danger => theme.danger,
        Tone::Primary => theme.primary,
    };
    div()
        .id(id)
        .size(px(46.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .map(|this| {
            if active {
                this.border_color(lit.opacity(0.5)).bg(lit.opacity(0.15)).text_color(lit)
            } else {
                this.border_color(border).bg(card).text_color(foreground).hover(move |style| style.bg(accent))
            }
        })
        .cursor_pointer()
        .tooltip({
            let label = label.clone();
            move |window, cx| Tooltip::new(label.clone()).build(window, cx)
        })
        .aria_label(label)
        .aria_selected(active)
        .child(content)
}

/// Lo que sacas a la sala (cámara, pantalla): encendido en cian cuando ya
/// sale, y girando mientras el motor lo arranca, que abrir una cámara o
/// esperar al diálogo de la pantalla tarda. Pulsarlo mientras gira lo
/// cancela, así que ya dice «apagar».
fn publish_button(id: &'static str, publishing: Publishing, icon: Lucide, turn_on: &str, turn_off: &str, cx: &App) -> Stateful<Div> {
    let content = if publishing == Publishing::Starting {
        div().id(SharedString::from(format!("{id}-starting"))).child(Spinner::new().with_size(px(20.))).test_support().into_any_element()
    } else {
        Icon::new(icon).size_5().into_any_element()
    };
    let label = tr(cx, if publishing.is_off() { turn_on } else { turn_off });
    round_with(id, content, label, publishing == Publishing::On, Tone::Primary, cx)
}

/// Qué de lo que se publica ofrece este sistema (`cac_voice::capabilities()`),
/// puesto al arrancar. Va inyectado y no leído con `cfg!` desde la vista, para
/// probar las dos formas en Linux. Sin él (las pruebas que no lo ponen) se
/// vale lo que dice el sistema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Publishable {
    pub camera: bool,
    pub screen: bool,
}

impl From<cac_voice::Capabilities> for Publishable {
    fn from(capabilities: cac_voice::Capabilities) -> Self {
        Publishable { camera: capabilities.camera, screen: capabilities.screen.is_some() }
    }
}

impl gpui_kit::Global for Publishable {}

/// Cuántas cámaras había la última vez que se miró (al abrir la sala o los
/// ajustes). `None`: todavía no se sabe, y el botón sale activo.
pub(crate) struct KnownCameras(pub Option<usize>);

impl gpui_kit::Global for KnownCameras {}

/// El botón de cámara sale desactivado sólo cuando se sabe que no hay
/// ninguna: sin saberlo, pulsarlo da `voice-no-camera`.
pub(crate) fn camera_is_missing(known: Option<usize>) -> bool {
    known == Some(0)
}

pub(crate) fn publishable(cx: &App) -> Publishable {
    resolve_publishable(cx.try_global::<Publishable>().copied(), || {
        cx.try_global::<crate::voice_engine::Devices>().map(|devices| devices.0.capabilities())
    })
}

/// Sin lo puesto al arrancar, vale lo que dice el motor, nunca «todo»: un
/// `set_global` olvidado en `main.rs` ofrecería cámara y pantalla en Windows.
/// Sin motor tampoco, nada. El sistema va como cierre porque medirlo toma el
/// mutex del motor (y en macOS crea capturadores): con lo puesto no se toca.
fn resolve_publishable(set: Option<Publishable>, system: impl FnOnce() -> Option<cac_voice::Capabilities>) -> Publishable {
    set.or_else(|| system().map(Publishable::from)).unwrap_or(Publishable { camera: false, screen: false })
}

/// La barra de mandos: lo tuyo (micrófono, oír, ajustes) y colgar, aparte.
fn controls(state: &VoiceState, settings: Option<AnyElement>, record: Option<AnyElement>, report: Option<AnyElement>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (border, sidebar, danger, background) = (theme.border, theme.sidebar, theme.danger, theme.background);
    let (mic, deaf) = (state.mic, state.deaf);
    let publishable = publishable(cx);
    div()
        .id("voice-controls")
        .h(px(CONTROLS_HEIGHT))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(10.))
        .border_t_1()
        .border_color(border)
        .bg(sidebar)
        .child(
            round("voice-mic", if mic { Lucide::Mic } else { Lucide::MicOff }, tr(cx, if mic { "common:voice.mute" } else { "common:voice.unmute" }), !mic, cx)
                .on_click(|_, _, cx| Backend::core(cx).voice().toggle_mic())
                .test_support(),
        )
        .child(
            round(
                "voice-deaf",
                if deaf { Lucide::HeadphoneOff } else { Lucide::Headphones },
                tr(cx, if deaf { "common:voice.undeafen" } else { "common:voice.deafen" }),
                deaf,
                cx,
            )
            .on_click(|_, _, cx| Backend::core(cx).voice().toggle_deaf())
            .test_support(),
        )
        .children(publishable.camera.then(|| {
            // Sin cámara conectada, pulsarla no llevaría a nada: sale
            // apagada y el consejo dice por qué. Apagar una que ya sale
            // sigue valiendo.
            let missing = camera_is_missing(cx.try_global::<KnownCameras>().and_then(|known| known.0)) && state.camera.is_off();
            let button = publish_button(
                "voice-camera",
                state.camera,
                if state.camera.is_off() { Lucide::VideoOff } else { Lucide::Video },
                if missing { "common:voice.noCameraConnected" } else { "common:voice.cameraOn" },
                "common:voice.cameraOff",
                cx,
            );
            if missing {
                button.opacity(0.45).cursor_default().test_support()
            } else {
                button.on_click(|_, _, cx| Backend::core(cx).voice().toggle_camera()).test_support()
            }
        }))
        .children(publishable.screen.then(|| {
            publish_button("voice-share", state.sharing, Lucide::MonitorUp, "common:voice.share", "common:voice.stopSharing", cx)
                .on_click(|_, _, cx| Backend::core(cx).voice().toggle_share())
                .test_support()
        }))
        .children(crate::voice_chat::chat_button(state, cx))
        .children(record)
        .children(report)
        .children(settings)
        .child(div().mx_1p5().h_7().w(px(1.)).bg(border))
        .child(
            div()
                .id("voice-leave")
                .h(px(46.))
                .flex()
                .items_center()
                .gap_2()
                .rounded_full()
                .bg(danger)
                .px_5()
                .text_sm()
                .font_weight(FontWeight::BOLD)
                .text_color(background)
                .cursor_pointer()
                .on_click(|_, _, cx| Backend::run(cx, |core| async move { core.voice().leave().await }))
                .aria_label(tr(cx, "common:voice.leave"))
                .child(Icon::new(Lucide::PhoneOff).size_5())
                .child(tr(cx, "common:voice.leaveShort"))
                .test_support(),
        )
        .test_support()
        .into_any_element()
}

/// Lo que la sala lleva además de lo suyo: los ajustes de audio y llamar a
/// alguien, que pinta quien los tiene abiertos.
#[derive(Default)]
pub struct StageExtras {
    pub settings_button: Option<AnyElement>,
    pub settings_panel: Option<AnyElement>,
    pub invite_button: Option<AnyElement>,
    pub invite_panel: Option<AnyElement>,
    pub ring_row: Option<AnyElement>,
    /// Quién espera para entrar a esta reunión, encima de los mandos.
    pub lobby_row: Option<AnyElement>,
    /// El chat de la llamada, al lado de la sala (`voice_chat.rs`).
    pub chat_panel: Option<AnyElement>,
    /// El aviso de que se graba, y lo que contestó empezar o parar
    /// (`voice_recording.rs`).
    pub recording_row: Option<AnyElement>,
    /// Grabar y «Reportar audio», entre los mandos.
    pub record_button: Option<AnyElement>,
    pub report_button: Option<AnyElement>,
    /// Qué pantalla o ventana compartir (`voice_screen_picker.rs`).
    pub screen_picker: Option<AnyElement>,
    /// Los vídeos de la sala (`voice_video.rs`).
    pub video: Option<Entity<VideoWall>>,
}

/// La sala: sustituye a la conversación mientras está abierta.
pub fn stage(extras: StageExtras, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (sidebar, border, success, muted, danger) = (theme.sidebar, theme.border, theme.success, theme.muted_foreground, theme.danger);
    let state = voice(cx).clone();
    let lang = locale(cx);
    let room = voice_room_name(&state, lang);
    let status = voice_status(&state, lang);
    let wall = extras.video.as_ref();
    let body: AnyElement = if state.phase == VoicePhase::Joining {
        let joining = cac_core::text_with(lang, "calls:joiningRoom", &[("room", &room)]);
        div()
            .id("voice-joining")
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .leading_sm()
            .text_color(muted)
            .child(Spinner::new().color(muted))
            .child(joining)
            .test_support()
            .into_any_element()
    } else {
        match voice_layout(&state, lang) {
            VoiceLayout::Grid { tiles } => {
                // Solo, ocupas la sala; con más gente, de dos en dos.
                let columns = if tiles.len() > 1 { 2 } else { 1 };
                div()
                    .id("voice-grid")
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    // Como la rejilla de Tauri: el último de una fila impar se
                    // queda en su columna, no se estira a toda la fila.
                    .children(tiles.chunks(columns).map(|row| {
                        let gap = columns - row.len();
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .gap(px(14.))
                            .children(row.iter().map(|one| tile(one, video_of(wall, &one.identity, VideoSource::Camera, cx), false, cx)))
                            .children((0..gap).map(|_| div().flex_1()))
                    }))
                    .test_support()
                    .into_any_element()
            }
            VoiceLayout::Stage { on_stage, strip, faces_out } => {
                let big = stage_main(&on_stage, &strip, faces_out, state.focus.is_some(), wall, cx);
                div()
                    .id("voice-stage-layout")
                    .size_full()
                    .flex()
                    .gap(px(14.))
                    .child(big)
                    .when(faces_out, |this| {
                        this.child(
                            div()
                                .id("voice-strip")
                                .w(px(200.))
                                .flex_none()
                                .flex()
                                .flex_col()
                                .gap(px(10.))
                                .overflow_y_scroll()
                                // Quien está en grande con su cámara sale aquí con
                                // su cara: una vista no se pinta en dos sitios.
                                .children(strip.iter().map(|one| {
                                    let in_big = on_stage.source == VideoSource::Camera && on_stage.identity == one.identity;
                                    let video = if in_big { None } else { video_of(wall, &one.identity, VideoSource::Camera, cx) };
                                    tile(one, video, true, cx)
                                }))
                                .test_support(),
                        )
                    })
                    .test_support()
                    .into_any_element()
            }
        }
    };
    // Dentro sin micrófono: se dice por qué y qué hacer, sin cerrar nada.
    let listening = state.listen_only.as_ref().map(|code| {
        let reason = voice_error_phrase(&cac_core::VoiceError { code: code.clone(), message: String::new(), space_id: None }, lang);
        let phrase = cac_core::text_with(lang, "common:voice.listenOnly", &[("reason", &reason)]);
        voice_notice("voice-listen-only", theme.warning, phrase, code, None, cx).mx_4().mb_2().test_support()
    });
    let error = state.error.as_ref().map(|error| {
        let phrase = voice_error_phrase(error, lang);
        div()
            .id("voice-error")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap_2()
            .border_t_1()
            .border_color(border)
            .bg(danger.opacity(0.1))
            .px_4()
            .py_2()
            .leading_xs()
            .text_color(danger)
            .aria_label(phrase.clone())
            .child(Icon::new(Lucide::CircleAlert).size_3p5().flex_none())
            // La frase se parte en líneas: larga (la de la cámara negada), sin
            // esto echaba de la franja el botón de los ajustes.
            .child(div().min_w_0().child(phrase))
            .children(settings_button("voice-error", danger, &error.code, |button| button, cx))
            .child(
                div()
                    .id("voice-error-dismiss")
                    .ml_1()
                    .flex_none()
                    .rounded(px(4.))
                    .p(px(2.))
                    .cursor_pointer()
                    .on_click(|_, _, cx| Backend::core(cx).voice().clear_error())
                    .aria_label(tr(cx, "common:last.dismiss"))
                    .child(Icon::new(Lucide::X).size_3p5())
                    .test_support(),
            )
            .test_support()
    });
    div()
        .id("voice-stage")
        .relative()
        .size_full()
        .min_w_0()
        .flex()
        .flex_col()
        .bg(sidebar)
        .child(
            div()
                .id("voice-stage-header")
                .h(px(STAGE_HEADER_HEIGHT))
                .flex()
                .flex_none()
                .items_center()
                .gap_3()
                .px_4()
                .border_b_1()
                .border_color(border)
                .child(Icon::new(Lucide::Volume2).size_4().flex_none().text_color(success))
                .child(div().id("voice-room").truncate().text_sm().font_weight(FontWeight::SEMIBOLD).aria_label(room.clone()).child(room).test_support())
                .child(div().id("voice-status").min_w_0().truncate().text_size(px(13.)).text_color(muted).aria_label(status.clone()).child(status).test_support())
                .children(rec_chip(&state, cx))
                .child(div().flex_1())
                .children(extras.invite_button)
                .child(
                    header_button("voice-minimize", Lucide::Minimize2, tr(cx, "calls:minimize"), cx)
                        .tooltip({
                            let label = tr(cx, "common:last.backToChannel");
                            move |window, cx| Tooltip::new(label.clone()).build(window, cx)
                        })
                        .on_click(|_, _, cx| minimize_stage(Minimize::Button, cx))
                        .test_support(),
                )
                .test_support(),
        )
        .child(div().flex().flex_1().min_h_0().child(div().relative().flex_1().min_w_0().h_full().p_5().child(body)).children(extras.chat_panel))
        .children(listening)
        .children(error)
        .children(extras.lobby_row)
        .children(extras.recording_row)
        .children(extras.ring_row)
        .child(controls(&state, extras.settings_button, extras.record_button, extras.report_button, cx))
        .children(extras.invite_panel)
        .children(extras.settings_panel)
        .children(extras.screen_picker)
        .test_support()
        .into_any_element()
}

/// Lo grande del escenario: la pantalla compartida o lo que se pulsó.
///
/// Encima: arriba a la izquierda, pantalla completa; arriba a la derecha, las
/// caras (la píldora de iniciales de Tauri: quien habla en verde, los demás
/// apagados; pulsarla las saca a la tira); abajo, de quién es.
fn stage_main(on_stage: &StageItem, strip: &[VoiceTile], faces_out: bool, by_hand: bool, wall: Option<&Entity<VideoWall>>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (primary, background, success, danger) = (theme.primary, theme.background, theme.success, theme.danger);
    let lang = locale(cx);
    let caption = match (on_stage.source, on_stage.me) {
        (VideoSource::Screen, true) => tr(cx, "common:last.youAreSharing"),
        (VideoSource::Screen, false) => cac_core::text_with(lang, "calls:isSharing", &[("name", &on_stage.name)]),
        (VideoSource::Camera, _) => on_stage.name.clone(),
    };
    let picture: AnyElement = match video_of(wall, &on_stage.identity, on_stage.source, cx) {
        Some(video) => video.into_any_element(),
        None => face(person_initials(&on_stage.name), 84., 24., cx).into_any_element(),
    };
    let faces = (!faces_out).then(|| {
        div()
            .id("voice-faces")
            .absolute()
            .top_3()
            .right_3()
            .flex()
            .gap_1()
            .rounded_full()
            .bg(background.opacity(0.7))
            .p_1()
            .cursor_pointer()
            // Que no le llegue al escenario: con una cámara en grande, ese
            // clic la devolvería a la rejilla.
            .on_click(|_, _, cx| {
                cx.stop_propagation();
                Backend::core(cx).voice().show_faces();
            })
            .aria_label(tr(cx, "common:last.showParticipants"))
            .tooltip({
                let label = tr(cx, "common:last.showParticipants");
                move |window, cx| Tooltip::new(label.clone()).build(window, cx)
            })
            .children(strip.iter().map(|one| {
                div()
                    .rounded_full()
                    .map(|this| if one.speaking { this.border_2().border_color(success) } else { this.opacity(0.4) })
                    .child(face(one.initials.clone(), 28., 11., cx))
            }))
            .test_support()
    });
    let (identity, source) = (on_stage.identity.clone(), on_stage.source);
    div()
        .id("voice-stage-main")
        .relative()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded(px(12.))
        .border_2()
        .border_color(primary)
        .bg(gpui_kit::black())
        .aria_label(caption.clone())
        .child(div().absolute().inset_0().flex().items_center().justify_center().child(picture))
        // Lo que se llevó a mano vuelve a la rejilla con otro clic; una
        // pantalla compartida está ahí sola y no se puede devolver.
        .when(by_hand, |this| {
            let label = tr(cx, "calls:backToGrid");
            this.cursor_pointer()
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                .on_click(move |_, _, cx| Backend::core(cx).voice().toggle_focus(&identity, source))
        })
        .child(
            header_button("voice-fullscreen", Lucide::Maximize2, String::new(), cx)
                .absolute()
                .top_3()
                .left_3()
                .bg(background.opacity(0.7))
                .map(|this| {
                    let label = tr(cx, "calls:fullscreen");
                    this.aria_label(label.clone()).tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                })
                .on_click(|_, window, cx| {
                    cx.stop_propagation();
                    window.toggle_fullscreen();
                })
                .test_support(),
        )
        .children(faces)
        // Lo que compartes tú se para desde donde lo estás mirando, no sólo
        // desde la barra.
        .when(on_stage.source == VideoSource::Screen && on_stage.me, |this| {
            this.child(
                div()
                    .id("voice-stop-sharing")
                    .absolute()
                    .bottom_3()
                    .right_3()
                    .rounded_full()
                    .border_1()
                    .border_color(danger.opacity(0.5))
                    .bg(background.opacity(0.8))
                    .px_3()
                    .py_1()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(danger)
                    .cursor_pointer()
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                        Backend::core(cx).voice().toggle_share();
                    })
                    .aria_label(tr(cx, "common:last.stopSharing"))
                    .child(tr(cx, "common:last.stopSharing"))
                    .test_support(),
            )
        })
        .child(
            div()
                .id("voice-stage-caption")
                .absolute()
                .bottom_3()
                .left_3()
                .max_w(relative(0.7))
                .rounded_full()
                .bg(background.opacity(0.7))
                .px(px(10.))
                .py_1()
                .text_size(px(13.))
                .aria_label(caption.clone())
                .child(div().truncate().child(caption))
                .test_support(),
        )
        .test_support()
        .into_any_element()
}

/// Por qué se minimiza la sala. Va al diario: en Windows 10 minimizar
/// cerraba la app (command-and-control-589), y lo que se lee de lejos es el
/// `cac-desktop.log`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Minimize {
    /// «Minimizar», arriba a la derecha de la sala.
    Button,
    /// Se eligió una conversación del panel con la sala abierta.
    Conversation,
    /// Se abrió el muro de feedback con la sala abierta.
    Wall,
}

impl Minimize {
    fn reason(self) -> &'static str {
        match self {
            Minimize::Button => "botón Minimizar",
            Minimize::Conversation => "se eligió una conversación",
            Minimize::Wall => "se abrió el muro",
        }
    }
}

/// La línea del diario de un minimizar.
fn minimize_line(why: Minimize) -> String {
    format!("voz: minimizar la sala ({}); la ventana y la llamada siguen", why.reason())
}

/// Minimizar es plegar la **sala** a la mini, dentro de la misma ventana: ni
/// la ventana se minimiza, cierra u oculta, ni la llamada cuelga. Sólo se
/// deja de recibir el vídeo, que no se ve.
pub fn minimize_stage(why: Minimize, cx: &App) {
    let state = voice(cx);
    if state.stage_open && state.phase != VoicePhase::Out {
        log::info!("{}", minimize_line(why));
    }
    Backend::core(cx).voice().close_stage();
}

/// Vuelve a la sala desde donde se esté: a comunicación, con la sala
/// delante.
fn back_to_call(cx: &App) {
    log::info!("voz: de vuelta a la sala");
    let core = Backend::core(cx);
    core.comms().enter();
    core.voice().open_stage();
}

/// La llamada minimizada, al pie del panel: lo único que te dice que tienes
/// el micrófono abierto mientras miras otra cosa. Se queda al navegar.
pub fn mini(cx: &App) -> Option<AnyElement> {
    let state = voice(cx).clone();
    if state.phase == VoicePhase::Out {
        return None;
    }
    let theme = cx.theme();
    let (success, danger, muted, foreground, border, card) = (theme.success, theme.danger, theme.muted_foreground, theme.foreground, theme.border, theme.group_box);
    let lang = locale(cx);
    let name = voice_room_name(&state, lang);
    // De qué organización es, cuando no es la de la pantalla: «general» a
    // secas no dice a cuál de tus clientes estás hablando.
    let other_org = {
        let orgs = &Backend::snapshot(cx).read(cx).orgs;
        state.org_id.as_ref().filter(|id| orgs.current_org_id.as_ref() != Some(*id)).and_then(|id| orgs.orgs.iter().find(|org| &org.id == id)).map(|org| org.name.clone())
    };
    let line = tr(cx, if state.phase == VoicePhase::Joining { "common:servers.connecting" } else { "common:servers.voiceConnected" });
    let mic = state.mic;
    Some(
        div()
            .id("voice-mini")
            .m_2()
            .flex()
            .flex_none()
            .flex_col()
            .gap_2()
            .rounded(px(8.))
            .border_1()
            .border_color(success.opacity(0.35))
            .bg(success.opacity(0.07))
            .p_2()
            .px(px(10.))
            .child(
                div()
                    .id("voice-mini-back")
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .on_click(|_, _, cx| back_to_call(cx))
                    .aria_label(tr(cx, "common:servers.backToCall"))
                    .child(div().size_1p5().flex_none().rounded_full().bg(success))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(div().id("voice-mini-name").truncate().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(success).aria_label(name.clone()).child(name).test_support())
                            .children(other_org.map(|org| {
                                let said = cac_core::text_with(lang, "common:servers.inOrg", &[("org", &org)]);
                                div().id("voice-mini-org").truncate().leading_xs().text_color(foreground.opacity(0.8)).aria_label(said.clone()).child(said).test_support()
                            }))
                            .child(div().leading_xs().text_color(muted).child(line))
                            .children(rec_chip(&state, cx).map(|chip| div().mt_1().flex().child(chip))),
                    )
                    .test_support(),
            )
            .child(
                div()
                    .flex()
                    .gap_1p5()
                    .child(
                        div()
                            .id("voice-mini-mic")
                            .h_7()
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap_1p5()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(if mic { border } else { danger.opacity(0.4) })
                            .bg(card)
                            .leading_xs()
                            .text_color(if mic { foreground } else { danger })
                            .cursor_pointer()
                            .on_click(|_, _, cx| Backend::core(cx).voice().toggle_mic())
                            .aria_selected(!mic)
                            .child(Icon::new(if mic { Lucide::Mic } else { Lucide::MicOff }).size_3p5())
                            .child(tr(cx, if mic { "common:servers.mute" } else { "common:servers.unmute" }))
                            .test_support(),
                    )
                    .child(
                        div()
                            .id("voice-mini-leave")
                            .h_7()
                            .w(px(34.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(danger.opacity(0.4))
                            .bg(danger.opacity(0.1))
                            .text_color(danger)
                            .cursor_pointer()
                            .on_click(|_, _, cx| Backend::run(cx, |core| async move { core.voice().leave().await }))
                            .tooltip({
                                let label = tr(cx, "common:servers.disconnect");
                                move |window, cx| Tooltip::new(label.clone()).build(window, cx)
                            })
                            .aria_label(tr(cx, "common:servers.disconnect"))
                            .child(Icon::new(Lucide::PhoneOff).size_3p5())
                            .test_support(),
                    ),
            )
            .test_support()
            .into_any_element(),
    )
}

/// Con el panel plegado no cabe la caja, pero desaparecer no es una opción:
/// plegar el panel es justo lo que hace quien va a olvidarse de que tiene el
/// micrófono abierto. Queda el punto verde en el riel.
pub fn mini_dot(cx: &App) -> Option<AnyElement> {
    let state = voice(cx);
    if state.phase == VoicePhase::Out {
        return None;
    }
    let success = cx.theme().success;
    let name = voice_room_name(state, locale(cx));
    let label = format!("{} · {name}", tr(cx, "common:servers.voiceConnected"));
    Some(
        div()
            .id("voice-mini-dot")
            .my_1()
            .size_8()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .border_1()
            .border_color(success.opacity(0.35))
            .bg(success.opacity(0.07))
            .cursor_pointer()
            .on_click(|_, _, cx| back_to_call(cx))
            .tooltip({
                let label = label.clone();
                move |window, cx| Tooltip::new(label.clone()).build(window, cx)
            })
            .aria_label(tr(cx, "common:servers.backToCall"))
            .child(div().size_2().rounded_full().bg(success))
            .test_support()
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    // Sin `use super::*`: ver la nota en `shell.rs`.
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::{minimize_line, voice, Minimize};
    use crate::backend::Backend;
    use crate::testing::{ok, sign_in, wait_until, FakeServer};
    use crate::workspace::Workspace;
    use crate::voice_video::{Feeds, Frame, VideoFeeds, Wake};
    use cac_core::{ScreenSource, ScreenSources, VideoSource, VoiceEngine, VoiceEvent, VoiceFuture, VoicePhase};
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{px, size, AnyWindowHandle, AppContext, Bounds, Point, TestAppContext, WindowBounds, WindowOptions};
    use serde_json::{json, Value};
    use wiremock::matchers::{method, path, query_param};
    use wiremock::Mock;

    /// Un motor que apunta lo que se le pide y contesta en el acto.
    #[derive(Default)]
    pub(crate) struct FakeEngine {
        pub calls: Mutex<Vec<String>>,
        pub fail: Mutex<Option<String>>,
        /// Lo que se le dijo de mirar el vídeo, aparte de `calls`.
        pub video: Mutex<Vec<bool>>,
        /// Las pantallas y ventanas que dice tener.
        pub sources: Mutex<ScreenSources>,
    }

    impl VoiceEngine for FakeEngine {
        fn join(&self, _url: String, token: String, _noise: bool) -> VoiceFuture<Result<String, String>> {
            self.calls.lock().unwrap().push(format!("join {token}"));
            let fail = self.fail.lock().unwrap().clone();
            Box::pin(async move { fail.map_or(Ok("u1".to_string()), Err) })
        }
        fn leave(&self) -> VoiceFuture<()> {
            self.calls.lock().unwrap().push("leave".into());
            Box::pin(async {})
        }
        fn set_mic(&self, on: bool) {
            self.calls.lock().unwrap().push(format!("mic {on}"));
        }
        fn set_deaf(&self, on: bool) {
            self.calls.lock().unwrap().push(format!("deaf {on}"));
        }
        fn set_noise_suppression(&self, _on: bool) {}
        fn watch_video(&self, on: bool) {
            self.video.lock().unwrap().push(on);
        }
        fn set_camera(&self, on: bool) {
            self.calls.lock().unwrap().push(format!("camera {on}"));
        }
        fn screen_sources(&self) -> ScreenSources {
            self.sources.lock().unwrap().clone()
        }
        fn share_screen(&self, source: Option<ScreenSource>) {
            self.calls.lock().unwrap().push(format!("share {}", source.map_or("system".to_string(), |source| source.id)));
        }
        fn stop_share(&self) {
            self.calls.lock().unwrap().push("stop share".into());
        }
    }

    /// Fotogramas de mentira: los que se le dejan, de uno en uno, y apunta
    /// los tamaños que le dicen.
    #[derive(Default)]
    struct FakeFeeds {
        frames: Mutex<std::collections::HashMap<(String, VideoSource), Frame>>,
        taken: Mutex<usize>,
        targets: Mutex<Vec<(String, u32, u32)>>,
        wake: Mutex<Option<Wake>>,
    }

    impl FakeFeeds {
        fn push(&self, identity: &str, source: VideoSource, fill: u8) {
            self.push_sized(identity, source, (4, 2), fill);
        }

        fn push_sized(&self, identity: &str, source: VideoSource, (width, height): (u32, u32), fill: u8) {
            let frame = Frame { width, height, bgra: vec![fill; (width * height * 4) as usize] };
            self.frames.lock().unwrap().insert((identity.into(), source), frame);
            if let Some(wake) = self.wake.lock().unwrap().clone() {
                wake();
            }
        }
    }

    impl Feeds for FakeFeeds {
        fn take(&self, identity: &str, source: VideoSource) -> Option<Frame> {
            let frame = self.frames.lock().unwrap().remove(&(identity.to_string(), source));
            if frame.is_some() {
                *self.taken.lock().unwrap() += 1;
            }
            frame
        }
        fn set_target(&self, identity: &str, _source: VideoSource, width: u32, height: u32) {
            self.targets.lock().unwrap().push((identity.into(), width, height));
        }
        fn on_frame(&self, wake: Wake) {
            *self.wake.lock().unwrap() = Some(wake);
        }
    }

    fn get(route: &str) -> wiremock::MockBuilder {
        Mock::given(method("GET")).and(path(route.to_string()))
    }

    fn space(id: &str, name: &str, kind: Option<&str>) -> Value {
        json!({ "id": id, "orgId": "o1", "name": name, "color": "#888", "kind": kind, "folders": [],
            "lists": [{ "id": format!("l-{id}"), "name": "Lista", "openCount": 1, "taskCount": 1 }], "people": [] })
    }

    /// Una organización con la sala general y «Producto» (`a`), donde Luis
    /// está hablando.
    fn server() -> FakeServer {
        let server = FakeServer::start();
        let org = json!({ "id": "o1", "name": "G Studio", "slug": "g", "role": "member", "memberCount": 3, "createdAt": "2026-06-09T12:00:00Z", "timezone": "" });
        server.mount(get("/api/v1/organizations/").respond_with(ok(json!([org]))));
        server.mount(get("/api/v1/task-spaces/").and(query_param("orgId", "o1")).respond_with(ok(json!([space("a", "Producto", None), space("g", "General", Some("general"))]))));
        server.mount(get("/api/v1/docs/").respond_with(ok(json!({}))));
        server.mount(get("/api/v1/tasks/").respond_with(ok(json!([]))));
        server.mount(get("/api/v1/chat/unread").respond_with(ok(json!([]))));
        server.mount(get("/api/v1/chat/latest").respond_with(ok(json!([]))));
        server.mount(get("/api/v1/dm/").respond_with(ok(json!([]))));
        server.mount(get("/api/v1/chat/voice-presence").respond_with(ok(json!({ "a": [{ "identity": "u2", "name": "Luis Mora" }] }))));
        server.mount(
            Mock::given(method("POST"))
                .and(path("/api/v1/task-spaces/a/voice/token"))
                .respond_with(ok(json!({ "url": "wss://sfu", "token": "t-a", "room": "voice:a", "orgId": "o1", "spaceName": "Producto" }))),
        );
        server
    }

    fn open(server: &FakeServer, cx: &mut TestAppContext) -> (AnyWindowHandle, Arc<FakeEngine>) {
        let (window, engine, _) = open_workspace(server, cx);
        (window, engine)
    }

    fn open_workspace(server: &FakeServer, cx: &mut TestAppContext) -> (AnyWindowHandle, Arc<FakeEngine>, gpui_kit::Entity<Workspace>) {
        open_polling_every(server, Duration::from_millis(100), cx)
    }

    fn open_polling_every(server: &FakeServer, every: Duration, cx: &mut TestAppContext) -> (AnyWindowHandle, Arc<FakeEngine>, gpui_kit::Entity<Workspace>) {
        let engine = Arc::new(FakeEngine::default());
        let (window, workspace) = open_with_engine(server, every, Some(engine.clone()), cx);
        (window, engine, workspace)
    }

    /// Sin motor es como abre la nativa en macOS y Windows, hoy.
    fn open_with_engine(server: &FakeServer, every: Duration, engine: Option<Arc<FakeEngine>>, cx: &mut TestAppContext) -> (AnyWindowHandle, gpui_kit::Entity<Workspace>) {
        server.install_with(cx, move |config| config.voice_presence_every = every);
        if let Some(engine) = engine {
            cx.update(|cx| {
                Backend::core(cx).set_voice_engine(engine);
                // Lo que la prueba da por hecho: un sistema que publica todo.
                cx.set_global(super::Publishable { camera: true, screen: true });
            });
        }
        sign_in(cx);
        let window = cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds { origin: Point::default(), size: size(px(1100.), px(760.)) })),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(window, cx))).expect("open test window")
        });
        (window.0, window.1)
    }

    fn on_screen(window: AnyWindowHandle, id: &str, cx: &mut TestAppContext) -> bool {
        let id = gpui_kit::SharedString::from(id.to_string());
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .unwrap()
    }

    fn bounds(window: AnyWindowHandle, id: &str, cx: &mut TestAppContext) -> gpui_kit::Bounds<gpui_kit::Pixels> {
        let id = gpui_kit::SharedString::from(id.to_string());
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find(id).bounds()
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

    fn label(window: AnyWindowHandle, id: &str, cx: &mut TestAppContext) -> String {
        let id = gpui_kit::SharedString::from(id.to_string());
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).and_then(|found| found.label().map(str::to_string)).unwrap_or_default()
        })
        .unwrap()
    }

    fn stop(cx: &mut TestAppContext) {
        cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
    }

    /// Entra a comunicación y pone delante «Producto».
    fn to_product(window: AnyWindowHandle, cx: &mut TestAppContext) {
        wait_until(cx, "el árbol llega", |cx| on_screen(window, "tree-a", cx));
        click(window, "rail-comms", cx);
        wait_until(cx, "la lista de canales", |cx| on_screen(window, "comms-channel-a", cx));
        click(window, "comms-channel-a", cx);
        wait_until(cx, "la cabecera de Producto", |cx| label(window, "conversation-title", cx).contains("Producto"));
    }

    /// Quién anda por la voz de un canal se ve sin entrar: en su fila, con
    /// su nombre debajo, en la puerta de la cabecera y encima de lo que se
    /// escribe. Y sólo se pregunta mientras se mira comunicación.
    ///
    /// Roturas que atrapa: no preguntar nunca, o seguir preguntando en
    /// «Trabajo»; perder los nombres; el aviso de «están hablando» sin el
    /// verbo en plural correcto.
    #[gpui_kit::test]
    fn a_channel_shows_who_is_talking_in_it(cx: &mut TestAppContext) {
        let server = server();
        let (window, _) = open(&server, cx);
        to_product(window, cx);
        wait_until(cx, "Luis, en la fila", |cx| on_screen(window, "comms-channel-a-voice", cx));
        assert_eq!(label(window, "comms-channel-a-voice", cx), "En la voz: Luis Mora");
        assert!(on_screen(window, "comms-channel-a-voice-people", cx));
        assert!(on_screen(window, "voice-join", cx));
        assert_eq!(label(window, "voice-in-progress-text", cx), "Luis Mora está hablando en este canal.");

        click(window, "rail-work", cx);
        wait_until(cx, "de vuelta en Trabajo", |cx| !on_screen(window, "comms-channel-a", cx));
        let asked = server.hits("/api/v1/chat/voice-presence");
        std::thread::sleep(Duration::from_millis(500));
        cx.run_until_parked();
        // La pregunta que ya había salido al irse puede llegar todavía: parar
        // es no hacer más, no deshacer la que va de camino. Con un respiro
        // fijo para que llegara, en una máquina cargada llegaba después.
        assert!(server.hits("/api/v1/chat/voice-presence") <= asked + 1, "fuera de comunicación no se pregunta");
        stop(cx);
    }

    /// Entrar abre la sala en lugar de la conversación y pliega el panel;
    /// silenciarse se ve en tu recuadro; minimizar devuelve el canal y el
    /// panel con la llamada viva al pie, que sigue al ir a «Trabajo» y desde
    /// la que se vuelve; colgar lo quita todo.
    ///
    /// Roturas que atrapa: la sala que no se abre o no sustituye a la
    /// conversación; el panel que no se pliega o no vuelve; un botón de
    /// silencio que no llega al motor; minimizar que cuelga; la mini que
    /// desaparece al navegar; colgar sin avisar al motor.
    #[gpui_kit::test]
    fn joining_minimizing_and_leaving(cx: &mut TestAppContext) {
        let server = server();
        let (window, engine) = open(&server, cx);
        to_product(window, cx);
        assert!(on_screen(window, "comms-panel", cx), "el panel, fijo");

        click(window, "voice-join", cx);
        wait_until(cx, "dentro de la sala", |cx| on_screen(window, "voice-tile-u1", cx));
        assert!(!on_screen(window, "conversation", cx), "la sala ocupa el sitio de la conversación");
        assert!(!on_screen(window, "comms-panel", cx), "el panel se pliega");
        assert_eq!(label(window, "voice-room", cx), "Producto");
        wait_until(cx, "el micrófono, abierto al terminar de entrar", |_| engine.calls.lock().unwrap().clone() == ["join t-a", "deaf false", "mic true"]);

        click(window, "voice-mic", cx);
        wait_until(cx, "tu recuadro dice que estás mudo", |cx| on_screen(window, "voice-tile-u1-muted", cx));
        assert_eq!(engine.calls.lock().unwrap().last().unwrap(), "mic false");

        click(window, "voice-minimize", cx);
        wait_until(cx, "de vuelta al canal", |cx| on_screen(window, "conversation", cx));
        assert!(on_screen(window, "comms-panel", cx), "el panel vuelve");
        assert!(on_screen(window, "voice-mini", cx) && on_screen(window, "voice-back", cx));
        assert!(!engine.calls.lock().unwrap().contains(&"leave".to_string()), "minimizar no cuelga");

        click(window, "rail-work", cx);
        wait_until(cx, "en Trabajo", |cx| on_screen(window, "tree-a", cx));
        assert!(on_screen(window, "voice-mini", cx), "la llamada sigue a la vista");
        click(window, "voice-mini-back", cx);
        wait_until(cx, "de vuelta en la sala", |cx| on_screen(window, "voice-stage", cx));

        click(window, "voice-leave", cx);
        wait_until(cx, "fuera", |cx| !on_screen(window, "voice-stage", cx) && !on_screen(window, "voice-mini", cx));
        assert_eq!(engine.calls.lock().unwrap().last().unwrap(), "leave");
        assert!(on_screen(window, "comms-panel", cx), "y el panel, como estaba");
        stop(cx);
    }

    /// Si durante la llamada se toca el panel a mano, cerrar la sala lo deja
    /// como lo dejaste.
    /// Rotura que atrapa: devolver el panel aunque lo hayas plegado tú.
    #[gpui_kit::test]
    fn the_panel_you_touched_stays_as_you_left_it(cx: &mut TestAppContext) {
        let server = server();
        let (window, _) = open(&server, cx);
        to_product(window, cx);
        click(window, "voice-join", cx);
        wait_until(cx, "dentro", |cx| on_screen(window, "voice-stage", cx));
        // Fijarlo y volver a plegarlo, desde el riel.
        click(window, "rail-comms", cx);
        wait_until(cx, "fijado", |cx| on_screen(window, "comms-panel", cx));
        click(window, "rail-comms", cx);
        click(window, "voice-minimize", cx);
        wait_until(cx, "el canal", |cx| on_screen(window, "conversation", cx));
        assert!(!on_screen(window, "comms-panel", cx), "plegado, como lo dejaste");
        assert!(on_screen(window, "voice-mini-dot", cx), "con el punto verde en el riel");
        stop(cx);
    }

    fn ring_player(cx: &mut TestAppContext) -> Arc<crate::sound::tests::Recording> {
        let played = Arc::new(crate::sound::tests::Recording::default());
        cx.update(|cx| crate::sound::install(played.clone(), cx));
        played
    }

    fn requests(server: &FakeServer, verb: &str, route: &str) -> usize {
        server.requests().iter().filter(|request| request.method.as_str() == verb && request.url.path() == route).count()
    }

    /// Llamar a alguien desde la sala: «Invitar» ofrece a quien no está,
    /// llamar suena el tono de llamada con «Llamando a…», y cancelar le calla
    /// el teléfono y el tono.
    ///
    /// Roturas que atrapa: ofrecer a quien ya está dentro; no llamar; no sonar
    /// el tono de llamada, o seguir sonando al cancelar; cancelar sin avisar
    /// al servidor.
    #[gpui_kit::test]
    fn ringing_someone_from_the_room(cx: &mut TestAppContext) {
        let server = server();
        let people = json!([{ "id": "u1", "username": "ana" }, { "id": "u2", "username": "luis", "name": "Luis Mora" }, { "id": "u3", "username": "eva", "name": "Eva Paz" }]);
        server.mount(get("/api/v1/users/search").respond_with(ok(people)));
        server.mount(Mock::given(method("POST")).and(path("/api/v1/task-spaces/a/voice/ring")).respond_with(ok(json!({ "ringId": "r1" }))));
        server.mount(Mock::given(method("DELETE")).and(path("/api/v1/task-spaces/a/voice/ring/u3")).respond_with(ok(json!(null))));
        let (window, _) = open(&server, cx);
        let played = ring_player(cx);
        to_product(window, cx);
        click(window, "voice-join", cx);
        wait_until(cx, "dentro", |cx| on_screen(window, "voice-stage", cx));
        cx.update(|cx| Backend::core(cx).voice().engine_event(cac_core::VoiceEvent::Joined { identity: "u2".into(), name: "Luis Mora".into() }));

        click(window, "voice-invite", cx);
        wait_until(cx, "la gente", |cx| on_screen(window, "voice-invite-u3", cx));
        assert!(!on_screen(window, "voice-invite-u2", cx), "Luis ya está dentro");
        assert!(!on_screen(window, "voice-invite-u1", cx), "ni tú");
        click(window, "voice-invite-u3", cx);
        wait_until(cx, "llamando", |cx| label(window, "voice-ring-title", cx) == "Llamando a Eva Paz");
        // Lo que dura la llamada, en minutos y segundos: en una máquina
        // cargada ya podían ser más de nueve segundos.
        assert!(label(window, "voice-ring-detail", cx).starts_with("Llamando · 0:"));
        // La fila sale en el acto; el timbre lo pide el core en su hilo.
        wait_until(cx, "se le pide al servidor", |_| requests(&server, "POST", "/api/v1/task-spaces/a/voice/ring") == 1);
        assert_eq!(played.1.lock().unwrap().last().copied().flatten(), Some(cac_core::RingTone::Outgoing));

        click(window, "voice-ring-cancel", cx);
        wait_until(cx, "sin fila", |cx| !on_screen(window, "voice-ring-row", cx));
        wait_until(cx, "le calla el teléfono", |_| requests(&server, "DELETE", "/api/v1/task-spaces/a/voice/ring/u3") == 1);
        assert_eq!(played.1.lock().unwrap().last().copied(), Some(None), "y el tono para");
        stop(cx);
    }

    fn ring_from_luis(cx: &mut TestAppContext) {
        let expires = (chrono::Utc::now() + chrono::Duration::seconds(30)).to_rfc3339();
        let data = json!({ "ringId": format!("r-{expires}"), "spaceId": "a", "orgId": "o1", "spaceName": "Producto", "from": { "id": "u2", "name": "Luis Mora" }, "expiresAt": expires });
        cx.update(|cx| Backend::run(cx, move |core| async move { core.stream().deliver(cac_core::ServerEvent { event: "voice.ring".into(), data: data.to_string() }) }));
    }

    /// Te llaman: la tarjeta sale encima de todo aunque estés en «Trabajo»,
    /// suena el tono de te llaman y avisa al sistema una vez; rechazar la
    /// quita, calla el tono y se lo dice a quien llamaba; aceptar entra.
    ///
    /// Roturas que atrapa: la tarjeta sólo en comunicación; sin tono, o un
    /// tono que no para; un aviso del sistema por pintado; rechazar sin
    /// avisar; aceptar sin entrar.
    #[gpui_kit::test]
    fn being_rung(cx: &mut TestAppContext) {
        let server = server();
        server.mount(Mock::given(method("POST")).and(path("/api/v1/task-spaces/a/voice/ring/u2/decline")).respond_with(ok(json!(null))));
        let (window, engine) = open(&server, cx);
        let played = ring_player(cx);
        wait_until(cx, "el árbol", |cx| on_screen(window, "tree-a", cx));

        ring_from_luis(cx);
        wait_until(cx, "la tarjeta", |cx| on_screen(window, "voice-incoming", cx));
        assert_eq!(label(window, "voice-incoming-name", cx), "Luis Mora");
        assert_eq!(label(window, "voice-incoming-detail", cx), "Te llama a #Producto");
        assert_eq!(played.1.lock().unwrap().last().copied().flatten(), Some(cac_core::RingTone::Incoming));
        for _ in 0..3 {
            cx.run_until_parked();
            let _ = on_screen(window, "voice-incoming", cx);
        }
        let shown = cx.shown_system_notifications();
        assert_eq!(shown.iter().filter(|notice| notice.title.as_ref() == "Luis Mora te llama").count(), 1, "un aviso, no uno por pintado");

        click(window, "voice-incoming-decline", cx);
        wait_until(cx, "sin tarjeta", |cx| !on_screen(window, "voice-incoming", cx));
        wait_until(cx, "se lo dice a Luis", |_| requests(&server, "POST", "/api/v1/task-spaces/a/voice/ring/u2/decline") == 1);
        assert_eq!(played.1.lock().unwrap().last().copied(), Some(None));

        ring_from_luis(cx);
        wait_until(cx, "otra vez", |cx| on_screen(window, "voice-incoming-join", cx));
        click(window, "voice-incoming-join", cx);
        wait_until(cx, "en la sala", |cx| on_screen(window, "voice-stage", cx));
        // La sala sale al empezar a entrar, antes de que el motor reciba el
        // «join»: con la caja cargada se miraba antes de que llegara.
        wait_until(cx, "entra con el motor", |_| engine.calls.lock().unwrap().first().is_some_and(|call| call == "join t-a"));
        stop(cx);
    }

    fn knock(invite: &str, by: &str, guest: &str, name: &str, status: &str, cx: &mut TestAppContext) {
        let data = json!({ "inviteId": invite, "title": "Con el cliente", "createdBy": by, "guest": { "id": guest, "name": name, "createdAt": "2026-12-05T10:00:00Z" }, "status": status });
        cx.update(|cx| Backend::run(cx, move |core| async move { core.stream().deliver(cac_core::ServerEvent { event: "call:knock".into(), data: data.to_string() }) }));
    }

    /// La sala de espera. Fuera de la sala, quien pide entrar a una reunión
    /// que creaste sale en una tarjeta con un aviso del sistema, y «Dejar
    /// entrar» llama a su ruta y la quita; la reunión de otro no se enseña.
    /// Dentro de la reunión, quien esperaba antes de entrar sale en la sala,
    /// y si otro ya decidió, se va solo.
    ///
    /// Roturas que atrapa: avisar sólo dentro de la sala; enseñar la reunión
    /// de cualquiera; un aviso del sistema por pintado; un solo aviso para
    /// dos que llegan entre dos pintados; un botón que no llama
    /// al servidor; no pedir al entrar quién esperaba ya; quedarse con quien
    /// otro ya dejó pasar.
    #[gpui_kit::test]
    fn the_waiting_room(cx: &mut TestAppContext) {
        let server = server();
        server.mount(Mock::given(method("POST")).and(path("/api/v1/call-invites/m9/guests/g1/admit")).respond_with(ok(json!(null))));
        let meet = json!({ "url": "wss://sfu", "token": "t-meet", "room": "meet:m1", "orgId": "o1", "spaceId": "a", "inviteId": "m1", "title": "Con el cliente" });
        server.mount(Mock::given(method("POST")).and(path("/api/v1/call-invites/m1/voice/token")).respond_with(ok(meet)));
        server.mount(get("/api/v1/call-invites/m1/guests").respond_with(ok(json!([{ "id": "g5", "name": "Marta", "createdAt": "2026-12-05T10:00:00Z" }]))));
        let (window, _, workspace) = open_workspace(&server, cx);
        wait_until(cx, "el árbol", |cx| on_screen(window, "tree-a", cx));

        knock("m7", "u9", "g7", "Pepe", "waiting", cx);
        knock("m9", "u1", "g1", "Lola", "waiting", cx);
        wait_until(cx, "la tarjeta", |cx| on_screen(window, "voice-lobby-card", cx));
        assert_eq!(label(window, "voice-lobby-name-g1", cx), "Lola");
        assert!(!on_screen(window, "voice-lobby-name-g7", cx), "la reunión de otro no");
        for _ in 0..3 {
            cx.run_until_parked();
            let _ = on_screen(window, "voice-lobby-card", cx);
        }
        let shown = cx.shown_system_notifications();
        assert_eq!(shown.iter().filter(|notice| notice.title.as_ref() == "Lola quiere entrar").count(), 1, "un aviso, no uno por pintado");
        assert!(!shown.iter().any(|notice| notice.title.as_ref() == "Pepe quiere entrar"));

        // Dos llegadas entre dos pintados llegan juntas en un mismo estado (en
        // producción el bucle de `Backend::install` aplica la cola entera
        // antes del siguiente fotograma; la plataforma de pruebas pinta cada
        // una por separado, así que se le da el estado ya junto).
        let arrived = |guest: &str, name: &str| cac_core::GuestKnock {
            invite_id: "m9".into(),
            title: "Con el cliente".into(),
            guest: cac_core::WaitingGuest { id: guest.into(), name: name.into(), created_at: String::new() },
        };
        let together = cac_core::VoiceState { knocks: vec![arrived("g2", "Rosa"), arrived("g3", "Lupe")], ..cac_core::VoiceState::default() };
        workspace.update(cx, |workspace, cx| workspace.sync_lobby(&together, cx));
        let shown = cx.shown_system_notifications();
        for name in ["Rosa", "Lupe"] {
            assert_eq!(shown.iter().filter(|notice| notice.title.as_ref() == format!("{name} quiere entrar")).count(), 1, "el aviso de {name}");
        }

        click(window, "voice-lobby-admit-g1", cx);
        wait_until(cx, "se le pide al servidor", |_| requests(&server, "POST", "/api/v1/call-invites/m9/guests/g1/admit") == 1);
        wait_until(cx, "sin tarjeta", |cx| !on_screen(window, "voice-lobby-card", cx));

        cx.update(|cx| {
            Backend::core(cx).comms().enter();
            Backend::run(cx, |core| async move { core.voice().join_meeting("m1").await });
        });
        wait_until(cx, "quien esperaba antes, en la sala", |cx| on_screen(window, "voice-stage", cx) && label(window, "voice-lobby-name-g5", cx) == "Marta");
        assert!(!on_screen(window, "voice-lobby-card", cx), "en la sala no hay tarjeta aparte");
        knock("m1", "u9", "g5", "", "admitted", cx);
        wait_until(cx, "otro ya decidió", |cx| !on_screen(window, "voice-lobby", cx));
        stop(cx);
    }

    /// El chat de la llamada: el botón de los mandos abre el panel con lo ya
    /// escrito, lo de los demás sin papelera y lo tuyo con ella; Enter manda lo
    /// escrito, la papelera retira lo tuyo, y cerrar el panel lo esconde.
    ///
    /// Roturas que atrapa: un botón que no abre; no pedir el chat al entrar;
    /// ofrecer retirar lo de otro; una caja que no manda; una papelera que no
    /// llama al servidor.
    #[gpui_kit::test]
    fn the_call_chat_panel(cx: &mut TestAppContext) {
        let server = server();
        let meet = json!({ "url": "wss://sfu", "token": "t-meet", "room": "meet:m1", "orgId": "o1", "spaceId": "a", "inviteId": "m1", "title": "Con el cliente", "sessionId": "cs1" });
        server.mount(Mock::given(method("POST")).and(path("/api/v1/call-invites/m1/voice/token")).respond_with(ok(meet)));
        server.mount(get("/api/v1/call-invites/m1/guests").respond_with(ok(json!([]))));
        let said = json!([
            { "id": "c1", "sessionId": "cs1", "authorUserId": "u2", "authorName": "Luis Mora", "body": "Hola", "createdAt": "2026-12-05T10:00:00Z" },
            { "id": "c2", "sessionId": "cs1", "authorUserId": "u1", "authorName": "Ana Ruiz", "body": "Buenas", "createdAt": "2026-12-05T10:01:00Z" }
        ]);
        server.mount(get("/api/v1/call-sessions/cs1/messages").respond_with(ok(said)));
        server.mount(Mock::given(method("POST")).and(path("/api/v1/call-sessions/cs1/messages")).respond_with(ok(json!(null))));
        server.mount(Mock::given(method("DELETE")).and(path("/api/v1/call-sessions/cs1/messages/c2")).respond_with(ok(json!(null))));
        let (window, _) = open(&server, cx);
        wait_until(cx, "el árbol", |cx| on_screen(window, "tree-a", cx));
        cx.update(|cx| {
            Backend::core(cx).comms().enter();
            Backend::run(cx, |core| async move { core.voice().join_meeting("m1").await });
        });
        wait_until(cx, "el botón del chat", |cx| on_screen(window, "voice-chat", cx));
        assert!(!on_screen(window, "call-chat", cx), "cerrado hasta que se pulsa");

        click(window, "voice-chat", cx);
        wait_until(cx, "lo ya escrito", |cx| label(window, "call-chat-body-c1", cx) == "Hola");
        assert!(!on_screen(window, "call-chat-withdraw-c1", cx), "lo de otro no se retira");
        assert!(on_screen(window, "call-chat-withdraw-c2", cx), "lo tuyo sí");

        {
            let id = gpui_kit::SharedString::from("call-chat-input");
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.click(id, cx);
                window.input("Me oyen", cx);
            })
            .unwrap();
        }
        cx.update_window(window, |_, window, cx| window.press("enter", cx)).unwrap();
        wait_until(cx, "se manda", |_| requests(&server, "POST", "/api/v1/call-sessions/cs1/messages") == 1);
        click(window, "call-chat-withdraw-c2", cx);
        wait_until(cx, "se retira", |_| requests(&server, "DELETE", "/api/v1/call-sessions/cs1/messages/c2") == 1);

        click(window, "call-chat-close", cx);
        wait_until(cx, "cerrado", |cx| !on_screen(window, "call-chat", cx));
        stop(cx);
    }

    /// Invitar desde la llamada cierra el diálogo y dice que el enlace está
    /// copiado y cuántos del canal vinieron contigo.
    ///
    /// Rotura que atrapa: cerrar callado, con el enlace que hay que mandar en
    /// el portapapeles sin que nadie lo sepa (o sin contar quién vino).
    #[gpui_kit::test]
    fn inviting_from_the_call_says_the_link_is_copied(cx: &mut TestAppContext) {
        let server = server();
        let invite = json!({ "id": "m1", "orgId": "o1", "spaceId": "a", "title": "Con el cliente", "expiresAt": "2026-12-06T10:00:00Z", "link": "tok" });
        server.mount(Mock::given(method("POST")).and(path("/api/v1/call-invites")).respond_with(ok(invite)));
        let meet = json!({ "url": "wss://sfu", "token": "t-meet", "room": "meet:m1", "orgId": "o1", "spaceId": "a", "inviteId": "m1", "title": "Con el cliente" });
        server.mount(Mock::given(method("POST")).and(path("/api/v1/call-invites/m1/voice/token")).respond_with(ok(meet)));
        server.mount(get("/api/v1/call-invites/m1/guests").respond_with(ok(json!([]))));
        let (window, _, workspace) = open_workspace(&server, cx);
        to_product(window, cx);
        click(window, "voice-join", cx);
        wait_until(cx, "dentro", |cx| on_screen(window, "voice-stage", cx));
        tell(cx, VoiceEvent::Joined { identity: "u2".into(), name: "Luis Mora".into() });

        click(window, "voice-invite", cx);
        wait_until(cx, "invitar a alguien de fuera", |cx| on_screen(window, "voice-invite-outside", cx));
        click(window, "voice-invite-outside", cx);
        wait_until(cx, "el diálogo", |cx| on_screen(window, "guest-call-title", cx));
        {
            let id = gpui_kit::SharedString::from("guest-call-title");
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.click(id, cx);
                window.input("Con el cliente", cx);
            })
            .unwrap();
        }
        click(window, "guest-call-create", cx);
        let said = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).account_notice.as_ref().and_then(|notice| notice.line.clone())).unwrap_or_default();
        wait_until(cx, "se dice", |cx| !said(cx).is_empty());
        assert_eq!(said(cx), "Enlace copiado. Quien lo tenga puede entrar hasta que caduque. La llamada se mudó: 1 persona del canal viene contigo.");
        assert!(!on_screen(window, "guest-call-title", cx), "el diálogo se cerró");
        stop(cx);
    }

    /// La reunión semanal repite id: su aviso del sistema es por reunión y
    /// hora, así que la semana siguiente vuelve a sonar; la misma no suena
    /// dos veces.
    ///
    /// Rotura que atrapa: la clave sólo por `meeting_id`, que calla la
    /// reunión de la semana siguiente si la app se quedó abierta.
    #[gpui_kit::test]
    fn a_weekly_meeting_is_announced_again_at_its_new_time(cx: &mut TestAppContext) {
        let server = server();
        let (window, _, workspace) = open_workspace(&server, cx);
        wait_until(cx, "el árbol", |cx| on_screen(window, "tree-a", cx));
        let at = |fires: &str| cac_core::VoiceState {
            meeting_start: Some(cac_core::MeetingStart { meeting_id: "mt1".into(), title: "Lunes".into(), fires_at: fires.into(), ..Default::default() }),
            ..cac_core::VoiceState::default()
        };
        for state in [at("2026-12-07T15:00:00Z"), at("2026-12-07T15:00:00Z"), at("2026-12-14T15:00:00Z")] {
            workspace.update(cx, |workspace, cx| workspace.sync_ring(&state, cx));
        }
        let shown = cx.shown_system_notifications();
        assert_eq!(shown.iter().filter(|notice| notice.title.as_ref() == "Lunes").count(), 2);
        stop(cx);
    }

    /// Lo que se dejó escrito en el chat de una llamada no aparece en el de
    /// la siguiente.
    ///
    /// Sin llamada guardada el chat sigue: queda sólo «Chat del canal».
    ///
    /// Roturas que atrapa: esconder el botón sin `sessionId` (se pierde el
    /// chat de la sala); ofrecer «Llamada» sin llamada; no tener caja para
    /// escribir al canal.
    #[gpui_kit::test]
    fn without_a_saved_call_the_channel_chat_remains(cx: &mut TestAppContext) {
        let server = server();
        let (window, _) = open(&server, cx);
        to_product(window, cx);
        click(window, "voice-join", cx);
        wait_until(cx, "dentro de la sala", |cx| on_screen(window, "voice-tile-u1", cx));
        wait_until(cx, "el botón del chat", |cx| on_screen(window, "voice-chat", cx));
        click(window, "voice-chat", cx);
        wait_until(cx, "la pestaña del canal", |cx| on_screen(window, "call-chat-tab-channel", cx));
        assert!(!on_screen(window, "call-chat-tab-call", cx), "sin llamada guardada no hay «Llamada»");
        wait_until(cx, "la caja del canal", |cx| on_screen(window, "call-channel-input", cx));
        stop(cx);
    }

    /// Rotura que atrapa: una sola caja para todas las llamadas, que manda a
    /// la nueva lo que era para la otra.
    #[gpui_kit::test]
    fn the_call_chat_draft_stays_with_its_call(cx: &mut TestAppContext) {
        let server = server();
        for (invite, session) in [("m1", "cs1"), ("m2", "cs2")] {
            let meet = json!({ "url": "wss://sfu", "token": "t-meet", "room": format!("meet:{invite}"), "orgId": "o1", "spaceId": "a", "inviteId": invite, "title": "Reunión", "sessionId": session });
            server.mount(Mock::given(method("POST")).and(path(format!("/api/v1/call-invites/{invite}/voice/token"))).respond_with(ok(meet)));
            server.mount(get(&format!("/api/v1/call-invites/{invite}/guests")).respond_with(ok(json!([]))));
            server.mount(get(&format!("/api/v1/call-sessions/{session}/messages")).respond_with(ok(json!([]))));
        }
        let (window, _, workspace) = open_workspace(&server, cx);
        wait_until(cx, "el árbol", |cx| on_screen(window, "tree-a", cx));
        let join = |invite: &'static str, cx: &mut TestAppContext| {
            cx.update(|cx| {
                Backend::core(cx).comms().enter();
                Backend::run(cx, move |core| async move { core.voice().join_meeting(invite).await });
            })
        };
        join("m1", cx);
        wait_until(cx, "el botón del chat", |cx| on_screen(window, "voice-chat", cx));
        click(window, "voice-chat", cx);
        wait_until(cx, "el panel", |cx| on_screen(window, "call-chat-input", cx));
        {
            let id = gpui_kit::SharedString::from("call-chat-input");
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.click(id, cx);
                window.input("a medias", cx);
            })
            .unwrap();
        }
        let draft = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).call_chat.draft(cx));
        assert_eq!(draft(cx), "a medias");

        join("m2", cx);
        wait_until(cx, "en la otra llamada", |cx| cx.update(|cx| Backend::core(cx).voice().state().session_id.as_deref() == Some("cs2")));
        cx.update(|cx| Backend::core(cx).voice().set_chat_open(true));
        wait_until(cx, "el panel de la otra", |cx| on_screen(window, "call-chat-input", cx));
        assert_eq!(draft(cx), "", "lo escrito era para la otra llamada");
        stop(cx);
    }

    /// Un fallo al entrar se dice en la puerta de ese canal, en castellano.
    /// Rotura que atrapa: un botón que no hace nada y no dice por qué.
    #[gpui_kit::test]
    fn a_failure_to_join_is_said_at_the_door(cx: &mut TestAppContext) {
        let server = server();
        let (window, engine) = open(&server, cx);
        *engine.fail.lock().unwrap() = Some("voice-no-mic".into());
        to_product(window, cx);
        click(window, "voice-join", cx);
        wait_until(cx, "el fallo", |cx| label(window, "voice-join", cx) == "No se encontró ningún micrófono.");
        assert_eq!(label(window, "voice-join-error", cx), "No se encontró ningún micrófono.", "el porqué sólo estaba en la ayuda del botón");
        assert!(on_screen(window, "conversation", cx), "la sala se cierra");
        // Y en un aviso que se lee, con qué hacer, hasta que se quita.
        assert_eq!(label(window, "voice-failure-text", cx), "No se encontró ningún micrófono.");
        let help = super::help_key("voice-no-mic", crate::system::Os::current()).expect("sin micrófono hay algo que hacer");
        assert_eq!(label(window, "voice-failure-help", cx), cac_core::text(cac_core::Locale::Es, help));
        click(window, "voice-failure-dismiss", cx);
        wait_until(cx, "el aviso se quita", |cx| !on_screen(window, "voice-failure", cx));
        assert_eq!(label(window, "voice-join", cx), "Entrar al canal de voz", "quitar el aviso deja el botón en rojo");
        stop(cx);
    }

    /// Sin motor (la nativa en Windows, hoy) el botón lo dice en el acto y
    /// sin abrir la sala; el aviso dice con qué sí se puede llamar.
    ///
    /// Roturas que atrapa: el parpadeo de la 585 (la sala se abre y se
    /// cierra sola); un aviso sin qué hacer.
    #[gpui_kit::test]
    fn without_an_engine_the_door_says_so_without_a_flicker(cx: &mut TestAppContext) {
        let server = server();
        let (window, _) = open_with_engine(&server, Duration::from_millis(100), None, cx);
        to_product(window, cx);
        click(window, "voice-join", cx);
        wait_until(cx, "el fallo", |cx| on_screen(window, "voice-failure", cx));
        assert!(!on_screen(window, "voice-stage", cx), "la sala se abrió sin motor");
        assert_eq!(label(window, "voice-failure-text", cx), "Las llamadas todavía no están en esta app.");
        assert_eq!(label(window, "voice-failure-help", cx), cac_core::text(cac_core::Locale::Es, "common:voice.notInThisAppHelp"));
        assert_eq!(requests(&server, "POST", "/api/v1/task-spaces/a/voice/token"), 0, "pidió el pase sin motor con el que entrar");
        stop(cx);
    }

    /// Sin micrófono se entra a escuchar, y la sala dice por qué y qué hacer.
    ///
    /// Roturas que atrapa: quedarse dentro sin saber que nadie te oye; un
    /// aviso que no dice el motivo o no dice qué hacer.
    #[gpui_kit::test]
    fn without_a_microphone_the_stage_says_you_only_listen(cx: &mut TestAppContext) {
        let server = server();
        let (window, _engine) = open(&server, cx);
        to_product(window, cx);
        click(window, "voice-join", cx);
        wait_until(cx, "dentro de la sala", |cx| on_screen(window, "voice-tile-u1", cx));
        assert!(!on_screen(window, "voice-listen-only", cx), "con micrófono dice que sólo escuchas");
        tell(cx, VoiceEvent::MicUnavailable { code: "voice-mic-open".into() });
        wait_until(cx, "el aviso", |cx| on_screen(window, "voice-listen-only", cx));
        let reason = cac_core::text(cac_core::Locale::Es, "errors:voice-mic-open");
        assert_eq!(label(window, "voice-listen-only-text", cx), format!("Estás sólo escuchando: {reason}"));
        let help = super::help_key("voice-mic-open", crate::system::Os::current()).expect("sin permiso hay algo que hacer");
        assert_eq!(label(window, "voice-listen-only-help", cx), cac_core::text(cac_core::Locale::Es, help));
        stop(cx);
    }

    /// «Activar micrófono» abre de un clic la página de los ajustes del
    /// micrófono de su sistema; en Linux, que no la tiene, se dice qué
    /// revisar.
    ///
    /// Roturas que atrapa: un botón que abre la página de otro sistema, o
    /// ninguna; ofrecerlo en Linux, donde no hay página que abrir; quitar en
    /// Linux el qué revisar.
    #[gpui_kit::test]
    fn the_enable_microphone_button_opens_the_systems_page(cx: &mut TestAppContext) {
        use crate::system::Os;
        let server = server();
        let (window, engine) = open(&server, cx);
        let opened = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = opened.clone();
        cx.update(|cx| {
            cx.set_global(super::ThisOs(Os::Windows));
            cx.set_global(super::SettingsOpener(Arc::new(move |url| seen.lock().unwrap().push(url.to_string()))));
        });
        *engine.fail.lock().unwrap() = Some("voice-mic-open".into());
        to_product(window, cx);
        click(window, "voice-join", cx);
        wait_until(cx, "el aviso", |cx| on_screen(window, "voice-failure-settings", cx));
        assert_eq!(label(window, "voice-failure-settings", cx), "Activar micrófono");
        click(window, "voice-failure-settings", cx);
        assert_eq!(*opened.lock().unwrap(), ["ms-settings:privacy-microphone"]);

        cx.update(|cx| cx.set_global(super::ThisOs(Os::MacOs)));
        click(window, "voice-failure-settings", cx);
        assert_eq!(opened.lock().unwrap().last().map(String::as_str), Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"));

        cx.update(|cx| cx.set_global(super::ThisOs(Os::Linux)));
        assert!(!on_screen(window, "voice-failure-settings", cx), "en Linux ofrece una página que no existe");
        assert_eq!(label(window, "voice-failure-help", cx), cac_core::text(cac_core::Locale::Es, "common:voice.micHelpLinux"));
        stop(cx);
    }

    /// Qué se ofrece ante cada fallo, en cada sistema.
    ///
    /// Roturas que atrapa: perder el botón para un fallo del micrófono
    /// («no hay» incluido: sin permiso, Windows puede no enseñar ninguno) o
    /// para la cámara negada o la grabación de pantalla de macOS; llevar la
    /// cámara o la pantalla a los ajustes del micrófono;
    /// ofrecerlo para un fallo que no arreglan esos ajustes; quedarse sin qué
    /// hacer cuando no hay micrófono o no hay motor.
    #[test]
    fn each_failure_offers_what_its_system_can_do() {
        use super::{help_key, settings_label, settings_url};
        use crate::system::Os;
        for code in ["voice-no-mic", "voice-mic-open", "voice-mic-busy", "voice-mic-denied", "voice-mic-timeout", "voice-mic-thread-died"] {
            assert_eq!(settings_url(code, Os::Windows), Some("ms-settings:privacy-microphone"), "{code}");
            assert_eq!(settings_url(code, Os::MacOs), Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"), "{code}");
            assert_eq!(settings_url(code, Os::Linux), None, "{code}");
            assert_eq!(settings_label(code), "common:voice.enableMic", "{code}");
            assert_eq!(help_key(code, Os::Linux), Some("common:voice.micHelpLinux"), "{code}");
        }
        assert_eq!(help_key("voice-no-mic", Os::Windows), Some("common:voice.noMicWindows"), "Windows esconde los micrófonos sin el permiso de las apps de escritorio");
        assert_eq!(help_key("voice-mic-open", Os::Windows), Some("common:voice.noMicWindows"));
        assert_eq!(help_key("voice-no-mic", Os::MacOs), Some("common:voice.plugMic"));
        assert_eq!(help_key("voice-mic-open", Os::MacOs), None, "con botón, sin instrucciones");
        assert_eq!(help_key("voice-mic-denied", Os::Windows), Some("common:voice.micDeniedWindows"), "sin decir qué interruptor, se enciende el de las apps de la tienda");
        assert_eq!(help_key("voice-mic-denied", Os::MacOs), None, "en macOS la página ya enseña a cac con su interruptor");
        assert_eq!(help_key("voice-not-in-this-app", Os::Windows), Some("common:voice.notInThisAppHelp"));
        assert_eq!((help_key("voice-connect", Os::Windows), settings_url("voice-connect", Os::Windows)), (None, None));
        assert_eq!(settings_url("voice-camera-denied", Os::Windows), Some("ms-settings:privacy-webcam"));
        assert_eq!(settings_url("voice-camera-denied", Os::MacOs), Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Camera"));
        assert_eq!(settings_url("voice-camera-denied", Os::Linux), None);
        assert_eq!(settings_label("voice-camera-denied"), "common:voice.enableCamera", "el botón de la cámara no dice «micrófono»");
        assert_eq!(settings_url("voice-screen-permission", Os::MacOs), Some("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"));
        assert_eq!(settings_url("voice-screen-permission", Os::Windows), None, "sólo macOS tiene «Grabación de pantalla»");
        assert_eq!(settings_url("voice-screen-permission", Os::Linux), None);
        assert_eq!(settings_label("voice-screen-permission"), "common:voice.enableScreenRecording", "el botón de la pantalla no dice «micrófono»");
        assert_eq!(settings_url("voice-screen-denied", Os::MacOs), None, "el portal o el sistema negándola no se arregla en Ajustes");
        for code in ["voice-no-camera", "voice-camera-busy", "voice-camera-thread-died"] {
            assert_eq!(settings_url(code, Os::Windows), None, "{code}: no lo arreglan los ajustes de privacidad");
        }
    }

    /// Entra a «Producto» con Luis y Eva dentro y vídeo de mentira.
    fn in_a_call_with_video(cx: &mut TestAppContext) -> (FakeServer, AnyWindowHandle, Arc<FakeEngine>, Arc<FakeFeeds>, gpui_kit::Entity<Workspace>) {
        let server = server();
        let feeds = Arc::new(FakeFeeds::default());
        // Sin sondeo que repinte cada poco: un fotograma tiene que pintarse
        // porque llegó, no porque otra cosa repintó la ventana.
        let (window, engine, workspace) = open_polling_every(&server, Duration::from_secs(3600), cx);
        let installed = feeds.clone();
        cx.update(|cx| cx.set_global(VideoFeeds(installed)));
        to_product(window, cx);
        click(window, "voice-join", cx);
        wait_until(cx, "dentro de la sala", |cx| on_screen(window, "voice-tile-u1", cx));
        for (identity, name) in [("u2", "Luis Mora"), ("u3", "Eva")] {
            tell(cx, VoiceEvent::Joined { identity: identity.into(), name: name.into() });
        }
        (server, window, engine, feeds, workspace)
    }

    fn tell(cx: &mut TestAppContext, event: VoiceEvent) {
        cx.update(|cx| Backend::core(cx).voice().engine_event(event));
    }

    fn video(cx: &mut TestAppContext, identity: &str, source: VideoSource, enabled: bool) {
        tell(cx, VoiceEvent::Video { identity: identity.into(), source, enabled });
    }

    /// Lo que sabe el recuadro de vídeo de alguien: (si tiene imagen, cuántas
    /// pintó, cuántas tiró del atlas).
    fn picture(workspace: &gpui_kit::Entity<Workspace>, identity: &str, source: VideoSource, cx: &mut TestAppContext) -> Option<(bool, usize, usize)> {
        cx.update(|cx| {
            let wall = workspace.read(cx).video.clone();
            let tile = wall.read(cx).tile(identity, source)?;
            let tile = tile.read(cx);
            Some((tile.has_picture(), tile.painted, tile.dropped))
        })
    }

    /// El fondo desenfocado de un recuadro: (si lo tiene, cuántos tiró del
    /// atlas).
    fn backdrop(workspace: &gpui_kit::Entity<Workspace>, identity: &str, source: VideoSource, cx: &mut TestAppContext) -> Option<(bool, usize)> {
        cx.update(|cx| {
            let wall = workspace.read(cx).video.clone();
            let tile = wall.read(cx).tile(identity, source)?;
            let tile = tile.read(cx);
            Some((tile.has_backdrop(), tile.blurred_dropped))
        })
    }

    /// Una cámara que se enciende tapa la cara con su vídeo, entero y sobre
    /// su fondo desenfocado; cada fotograma nuevo tira el anterior (y su
    /// fondo) del atlas, el motor se entera de a qué tamaño se ve, y apagarla
    /// devuelve la cara.
    ///
    /// Roturas que atrapa: no pintar el vídeo de una cámara encendida; una
    /// cámara sin fondo; no tirar la imagen o el fondo anteriores (la memoria
    /// crece a gigas en segundos); no
    /// decirle el tamaño al motor (convierte el vídeo entero); dejar el
    /// vídeo, o su último fotograma, cuando la cámara se apaga; no repintar
    /// al llegar un fotograma.
    #[gpui_kit::test]
    fn a_camera_covers_the_face_and_turning_it_off_brings_it_back(cx: &mut TestAppContext) {
        let (_server, window, _, feeds, workspace) = in_a_call_with_video(cx);
        assert!(!on_screen(window, "voice-video-u2-camera", cx), "sin cámara, la cara");

        video(cx, "u2", VideoSource::Camera, true);
        wait_until(cx, "el vídeo de Luis en su recuadro", |cx| on_screen(window, "voice-video-u2-camera", cx));
        feeds.push("u2", VideoSource::Camera, 1);
        wait_until(cx, "su primer fotograma, pintado", |cx| picture(&workspace, "u2", VideoSource::Camera, cx).is_some_and(|(shown, _, _)| shown));
        // Que llegue un fotograma avisa a su recuadro: sin eso se queda en el
        // primero hasta que otra cosa repinte la ventana. Se cuenta el aviso y
        // no el pintado, porque la ventana se repinta sola de vez en cuando.
        let told = Arc::new(Mutex::new(0usize));
        let counter = told.clone();
        let _watching = cx.update(|cx| {
            let tile = workspace.read(cx).video.read(cx).tile("u2", VideoSource::Camera).unwrap();
            cx.observe(&tile, move |_, _| *counter.lock().unwrap() += 1)
        });
        feeds.push("u2", VideoSource::Camera, 2);
        wait_until(cx, "el aviso al recuadro", |_| *told.lock().unwrap() > 0);
        wait_until(cx, "el segundo, pintado", |cx| picture(&workspace, "u2", VideoSource::Camera, cx).is_some_and(|(_, painted, _)| painted == 2));
        assert_eq!(picture(&workspace, "u2", VideoSource::Camera, cx).unwrap().2, 1, "el primero salió del atlas");
        assert_eq!(backdrop(&workspace, "u2", VideoSource::Camera, cx), Some((true, 1)), "con su fondo, y el anterior también salió");
        assert!(
            feeds.targets.lock().unwrap().iter().any(|(who, width, height)| who == "u2" && *width > 0 && *height > 0),
            "el motor sabe a qué tamaño se ve"
        );

        video(cx, "u2", VideoSource::Camera, false);
        wait_until(cx, "la cara de vuelta", |cx| !on_screen(window, "voice-video-u2-camera", cx));
        assert!(picture(&workspace, "u2", VideoSource::Camera, cx).is_none(), "su recuadro de vídeo se soltó");
        stop(cx);
    }

    /// La imagen de una cámara ocupa justo su recuadro, también la de un
    /// móvil en vertical en uno ancho; dentro, `video_fit` la deja entera.
    ///
    /// Roturas que atrapa: la imagen con `size_full` sin más (`img` le pone
    /// la proporción del vídeo y crece de alto hasta tres veces el recuadro,
    /// que la recorta: así una cámara vertical a pantalla completa era una
    /// nariz, 19-nov); clavada a los bordes sin tamaño (se queda con el ancho
    /// de su proporción, pegada a la izquierda).
    #[gpui_kit::test]
    fn a_tall_camera_gets_exactly_its_tile(cx: &mut TestAppContext) {
        let (_server, window, _, feeds, workspace) = in_a_call_with_video(cx);
        video(cx, "u2", VideoSource::Camera, true);
        wait_until(cx, "el vídeo de Luis en su recuadro", |cx| on_screen(window, "voice-video-u2-camera", cx));
        feeds.push_sized("u2", VideoSource::Camera, (2, 8), 1);
        wait_until(cx, "su fotograma, pintado", |cx| picture(&workspace, "u2", VideoSource::Camera, cx).is_some_and(|(shown, _, _)| shown));
        let tile = bounds(window, "voice-video-u2-camera", cx);
        let image = bounds(window, "voice-video-u2-camera-picture", cx);
        assert!(tile.size.width > tile.size.height, "el recuadro es ancho: {tile:?}");
        assert_eq!(image, tile, "la imagen ocupa su recuadro, ni más alta ni más estrecha");
        stop(cx);
    }

    /// Una pantalla compartida va al escenario con quién la comparte; las
    /// caras pasan a la tira; pulsar una cámara la lleva al escenario y
    /// pulsar el escenario la devuelve; minimizar deja de mirar el vídeo.
    ///
    /// Roturas que atrapa: una pantalla que se queda en la rejilla; una
    /// pantalla con fondo de colores; el rótulo sin nombre; la píldora que no abre la tira; el clic que no
    /// lleva una cámara al escenario, o el que no la devuelve; minimizar sin
    /// decirle al motor que nadie mira.
    #[gpui_kit::test]
    fn a_shared_screen_takes_the_stage_and_a_click_takes_a_camera_there(cx: &mut TestAppContext) {
        let (_server, window, _, feeds, workspace) = in_a_call_with_video(cx);
        video(cx, "u2", VideoSource::Screen, true);
        video(cx, "u3", VideoSource::Camera, true);
        wait_until(cx, "la pantalla de Luis, en grande", |cx| on_screen(window, "voice-stage-main", cx));
        assert_eq!(label(window, "voice-stage-caption", cx), "Luis Mora está compartiendo");
        assert!(on_screen(window, "voice-video-u2-screen", cx));
        feeds.push("u2", VideoSource::Screen, 1);
        wait_until(cx, "la pantalla, pintada", |cx| picture(&workspace, "u2", VideoSource::Screen, cx).is_some_and(|(shown, _, _)| shown));
        assert_eq!(backdrop(&workspace, "u2", VideoSource::Screen, cx), Some((false, 0)), "una pantalla va sobre negro");
        assert!(!on_screen(window, "voice-strip", cx), "las caras, en su píldora");

        click(window, "voice-faces", cx);
        wait_until(cx, "la tira", |cx| on_screen(window, "voice-strip", cx));
        click(window, "voice-tile-u3", cx);
        wait_until(cx, "Eva en grande", |cx| label(window, "voice-stage-caption", cx) == "Eva");
        assert!(on_screen(window, "voice-video-u3-camera", cx));

        click(window, "voice-stage-main", cx);
        wait_until(cx, "de vuelta a la pantalla", |cx| label(window, "voice-stage-caption", cx) == "Luis Mora está compartiendo");
        stop(cx);
    }

    /// Con una cámara llevada a mano al escenario, abrir la tira de caras la
    /// deja donde está.
    /// Rotura que atrapa: que el clic en la píldora le llegue también al
    /// escenario y lo devuelva a la rejilla (pasó en Xvfb el 19-nov).
    #[gpui_kit::test]
    fn opening_the_faces_keeps_a_camera_on_the_stage(cx: &mut TestAppContext) {
        let (_server, window, engine, _, workspace) = in_a_call_with_video(cx);
        video(cx, "u3", VideoSource::Camera, true);
        wait_until(cx, "la cámara de Eva", |cx| on_screen(window, "voice-video-u3-camera", cx));
        click(window, "voice-tile-u3", cx);
        wait_until(cx, "Eva en grande", |cx| label(window, "voice-stage-caption", cx) == "Eva");
        click(window, "voice-faces", cx);
        wait_until(cx, "la tira", |cx| on_screen(window, "voice-strip", cx));
        assert_eq!(label(window, "voice-stage-caption", cx), "Eva", "sigue en grande");

        // Y minimizar deja de mirar el vídeo.
        click(window, "voice-minimize", cx);
        wait_until(cx, "minimizada", |cx| on_screen(window, "voice-mini", cx));
        assert_eq!(*engine.video.lock().unwrap(), [true, false]);
        assert!(picture(&workspace, "u2", VideoSource::Screen, cx).is_none(), "sin sala a la vista, ningún vídeo pintándose");
        stop(cx);
    }

    /// «Minimizar» pliega la sala dentro de la misma ventana: la ventana
    /// sigue abierta y es la misma, la llamada sigue dentro y sin colgar, y
    /// sólo se deja de recibir el vídeo. Igual en los tres sistemas: no hay
    /// rama por sistema en este camino (command-and-control-589).
    ///
    /// Roturas que atrapa: el botón que cierra u oculta la ventana
    /// (`remove_window`) en lugar de plegar la sala; minimizar que cuelga o
    /// sale de la llamada; minimizar que no pliega la sala.
    #[gpui_kit::test]
    fn minimizing_folds_the_stage_and_keeps_the_window_and_the_call(cx: &mut TestAppContext) {
        let (_server, window, engine, _, _workspace) = in_a_call_with_video(cx);
        let windows_before = cx.update(|cx| cx.windows().len());

        click(window, "voice-minimize", cx);
        wait_until(cx, "la mini", |cx| on_screen(window, "voice-mini", cx));
        assert_eq!(cx.update(|cx| cx.windows().len()), windows_before, "minimizar la sala no cierra ninguna ventana");
        assert!(cx.update(|cx| cx.windows().contains(&window)), "la ventana es la misma");
        assert!(!on_screen(window, "voice-stage", cx), "la sala, plegada");
        let state = cx.update(|cx| voice(cx).clone());
        assert!(state.phase != VoicePhase::Out && !state.stage_open, "la llamada sigue, con la sala plegada");
        assert!(!engine.calls.lock().unwrap().contains(&"leave".to_string()), "minimizar no cuelga");
        assert_eq!(engine.video.lock().unwrap().last(), Some(&false), "sólo deja de recibir el vídeo");
        stop(cx);
    }

    /// El diario dice que se minimizó y por qué, y que la ventana y la llamada
    /// siguen: es lo que se lee en el `cac-desktop.log` de quien está lejos.
    ///
    /// Rotura que atrapa: una línea sin el motivo, o dos motivos que se leen
    /// igual.
    #[test]
    fn the_log_says_why_the_stage_was_minimized() {
        let lines: Vec<String> = [Minimize::Button, Minimize::Conversation, Minimize::Wall].into_iter().map(minimize_line).collect();
        assert!(lines[0].contains("minimizar la sala") && lines[0].contains("botón Minimizar"), "{}", lines[0]);
        assert!(lines[1].contains("conversación") && lines[2].contains("muro"), "{lines:?}");
        assert!(lines.iter().all(|line| line.contains("la ventana y la llamada siguen")), "{lines:?}");
        assert!(lines[0] != lines[1] && lines[1] != lines[2] && lines[0] != lines[2], "{lines:?}");
    }

    /// Sin el global puesto al arrancar manda el sistema, no «todo».
    ///
    /// Rotura que atrapa: volver al respaldo «todo a `true`» (un `set_global`
    /// olvidado en `main.rs` ofrecería cámara y pantalla en Windows y macOS), o
    /// que lo puesto no gane al sistema.
    #[test]
    fn without_the_global_the_system_decides() {
        let none = cac_voice::Capabilities { camera: false, screen: None };
        assert_eq!(super::resolve_publishable(None, || Some(none)), super::Publishable { camera: false, screen: false });
        let all = cac_voice::Capabilities { camera: true, screen: Some(cac_voice::ScreenChooser::App) };
        assert_eq!(super::resolve_publishable(None, || Some(all)), super::Publishable { camera: true, screen: true });
        let system = cac_voice::Capabilities { camera: false, screen: Some(cac_voice::ScreenChooser::System) };
        assert_eq!(super::resolve_publishable(None, || Some(system)), super::Publishable { camera: false, screen: true });
        assert_eq!(super::resolve_publishable(Some(super::Publishable { camera: true, screen: false }), || Some(none)), super::Publishable { camera: true, screen: false });
        assert_eq!(super::resolve_publishable(None, || None), super::Publishable { camera: false, screen: false }, "sin motor, nada");
    }

    /// Con lo puesto al arrancar no se mide: medir toma el mutex del motor y,
    /// en macOS, crea capturadores desde el hilo de GPUI.
    ///
    /// Rotura que atrapa: volver a medir el sistema en cada pintado aunque el
    /// global ya esté puesto.
    #[test]
    fn a_set_global_is_never_measured_again() {
        let calls = std::cell::Cell::new(0);
        let measure = || {
            calls.set(calls.get() + 1);
            None
        };
        let set = super::Publishable { camera: true, screen: false };
        assert_eq!(super::resolve_publishable(Some(set), measure), set);
        assert_eq!(calls.get(), 0, "con el global puesto no se mide");
        super::resolve_publishable(None, measure);
        assert_eq!(calls.get(), 1, "sin global sí se pregunta, una vez");
    }

    /// Dentro de la sala, con lo que el sistema dice que puede publicar.
    fn in_a_room_that_can(publishable: super::Publishable, cx: &mut TestAppContext) -> (FakeServer, AnyWindowHandle) {
        let server = server();
        let (window, _engine, _) = open_polling_every(&server, Duration::from_secs(3600), cx);
        cx.update(|cx| cx.set_global(publishable));
        to_product(window, cx);
        click(window, "voice-join", cx);
        wait_until(cx, "dentro de la sala", |cx| on_screen(window, "voice-tile-u1", cx));
        (server, window)
    }

    /// Los botones de cámara y pantalla salen según lo que el sistema pueda
    /// publicar: sin cámara ni pantalla (Windows, macOS) la sala sólo tiene
    /// micrófono, oír y colgar; con ellas, todo.
    ///
    /// Roturas que atrapa: pintarlos siempre (en Windows darían un error al
    /// pulsarlos); apagar uno por el otro; ignorar lo inyectado y mirar el
    /// sistema donde corre la prueba.
    #[gpui_kit::test]
    fn the_room_offers_only_what_the_system_can_publish(cx: &mut TestAppContext) {
        let (_server, window) = in_a_room_that_can(super::Publishable { camera: false, screen: false }, cx);
        assert!(on_screen(window, "voice-mic", cx) && on_screen(window, "voice-deaf", cx) && on_screen(window, "voice-leave", cx));
        assert!(!on_screen(window, "voice-camera", cx), "sin cámara, sin su botón");
        assert!(!on_screen(window, "voice-share", cx), "sin pantalla, sin su botón");
        stop(cx);

        let (_server, window) = in_a_room_that_can(super::Publishable { camera: true, screen: false }, cx);
        assert!(on_screen(window, "voice-camera", cx));
        assert!(!on_screen(window, "voice-share", cx));
        stop(cx);

        let (_server, window) = in_a_room_that_can(super::Publishable { camera: false, screen: true }, cx);
        assert!(!on_screen(window, "voice-camera", cx));
        assert!(on_screen(window, "voice-share", cx));
        stop(cx);

        let (_server, window) = in_a_room_that_can(super::Publishable { camera: true, screen: true }, cx);
        assert!(on_screen(window, "voice-camera", cx) && on_screen(window, "voice-share", cx));
        stop(cx);
    }

    /// Sin webcam conectada (la lista ya se conoce y viene vacía) el botón de
    /// cámara sale apagado y dice por qué; sin saberlo, o con una cámara,
    /// está activo y llega al motor.
    ///
    /// Roturas que atrapa: ocultarlo; dejarlo activo sin cámara (daría
    /// `voice-no-camera` al pulsarlo); apagarlo sin saber todavía; apagarlo
    /// con una cámara.
    #[gpui_kit::test]
    fn without_a_webcam_the_camera_button_says_why(cx: &mut TestAppContext) {
        assert!(super::camera_is_missing(Some(0)));
        assert!(!super::camera_is_missing(None));
        assert!(!super::camera_is_missing(Some(1)));

        let (_server, window, engine, _, workspace) = in_a_call_with_video(cx);
        assert_eq!(label(window, "voice-camera", cx), "Encender tu cámara", "sin saberlo, activo");
        cx.update(|cx| cx.set_global(super::KnownCameras(Some(0))));
        workspace.update(cx, |_, cx| cx.notify());
        wait_until(cx, "apagado con su motivo", |cx| label(window, "voice-camera", cx) == "No hay ninguna cámara conectada");
        click(window, "voice-camera", cx);
        cx.run_until_parked();
        assert_ne!(last_call(&engine), "camera true", "apagado no llega al motor");
        cx.update(|cx| cx.set_global(super::KnownCameras(Some(1))));
        workspace.update(cx, |_, cx| cx.notify());
        wait_until(cx, "activo con una cámara", |cx| label(window, "voice-camera", cx) == "Encender tu cámara");
        click(window, "voice-camera", cx);
        wait_until(cx, "llega al motor", |_| last_call(&engine) == "camera true");
        stop(cx);
    }

    /// Al abrir la sala se mira qué cámaras hay, sin abrir antes los
    /// ajustes: en una máquina sin webcam (el Windows 10 del 29-nov) el
    /// botón de cámara ya sale apagado y dice por qué; con una, activo.
    ///
    /// Roturas que atrapa: no listar al abrir la sala (el botón sale activo
    /// y pulsarlo da `voice-no-camera`); listar sin contar las cámaras que
    /// vinieron.
    #[gpui_kit::test]
    fn opening_the_room_finds_out_there_is_no_webcam(cx: &mut TestAppContext) {
        for (cameras, expected) in [(Vec::new(), "No hay ninguna cámara conectada"), (vec!["Integrated"], "Encender tu cámara")] {
            let cameras: Vec<cac_voice::Device> = cameras.into_iter().map(|name| cac_voice::Device { id: name.into(), name: name.into(), current: true }).collect();
            let server = server();
            let (window, _engine, _) = open_polling_every(&server, Duration::from_secs(3600), cx);
            cx.update(|cx| {
                cx.set_global(super::Publishable { camera: true, screen: false });
                cx.set_global(crate::voice_settings::DeviceLister(Arc::new(move || cac_voice::Devices { cameras: cameras.clone(), ..Default::default() })));
            });
            to_product(window, cx);
            click(window, "voice-join", cx);
            wait_until(cx, "dentro de la sala", |cx| on_screen(window, "voice-tile-u1", cx));
            wait_until(cx, expected, |cx| label(window, "voice-camera", cx) == expected);
            assert!(!on_screen(window, "voice-settings-cameras", cx), "lo supo sin abrir los ajustes");
            stop(cx);
        }
    }

    fn source(id: &str, title: &str) -> ScreenSource {
        ScreenSource { id: id.into(), title: title.into() }
    }

    fn last_call(engine: &FakeEngine) -> String {
        engine.calls.lock().unwrap().last().cloned().unwrap_or_default()
    }

    /// Pulsar la cámara se la pide al motor y gira hasta que contesta; con
    /// su sí, tu recuadro enseña tu vídeo y el botón se enciende; volver a
    /// pulsarla la apaga ya, sin esperar.
    ///
    /// Roturas que atrapa: un botón que no llega al motor; darla por
    /// encendida antes de que conteste (sin giro); tu recuadro sin tu vídeo;
    /// apagar esperando al motor.
    #[gpui_kit::test]
    fn the_camera_waits_for_the_engine_and_shows_in_your_tile(cx: &mut TestAppContext) {
        let (_server, window, engine, _, _) = in_a_call_with_video(cx);
        assert_eq!(label(window, "voice-camera", cx), "Encender tu cámara");

        click(window, "voice-camera", cx);
        wait_until(cx, "gira mientras arranca", |cx| on_screen(window, "voice-camera-starting", cx));
        assert_eq!(last_call(&engine), "camera true");
        assert_eq!(label(window, "voice-camera", cx), "Apagar tu cámara", "pulsarla mientras gira la cancela");
        assert!(!on_screen(window, "voice-video-u1-camera", cx), "sin el sí del motor no hay vídeo");

        video(cx, "u1", VideoSource::Camera, true);
        wait_until(cx, "tu vídeo en tu recuadro", |cx| on_screen(window, "voice-video-u1-camera", cx));
        assert!(!on_screen(window, "voice-camera-starting", cx), "ya no gira");
        assert_eq!(label(window, "voice-camera", cx), "Apagar tu cámara");

        click(window, "voice-camera", cx);
        wait_until(cx, "apagada en el acto", |cx| !on_screen(window, "voice-video-u1-camera", cx));
        assert_eq!(last_call(&engine), "camera false");
        assert_eq!(label(window, "voice-camera", cx), "Encender tu cámara");
        stop(cx);
    }

    /// Si la cámara no sale, el botón vuelve a apagado y la sala dice por
    /// qué.
    /// Rotura que atrapa: un botón que se queda girando, o que vuelve sin
    /// decir nada.
    #[gpui_kit::test]
    fn a_camera_that_fails_puts_the_button_back_and_says_why(cx: &mut TestAppContext) {
        let (_server, window, _, _, _) = in_a_call_with_video(cx);
        click(window, "voice-camera", cx);
        wait_until(cx, "arrancando", |cx| on_screen(window, "voice-camera-starting", cx));
        tell(cx, VoiceEvent::VideoFailed { source: VideoSource::Camera, code: "voice-camera-busy".into() });
        wait_until(cx, "la frase", |cx| label(window, "voice-error", cx) == "Otro programa está usando la cámara.");
        assert!(!on_screen(window, "voice-camera-starting", cx));
        assert_eq!(label(window, "voice-camera", cx), "Encender tu cámara");
        stop(cx);
    }

    /// Con la cámara negada por el sistema, la sala lo dice y «Activar
    /// cámara» abre la página de privacidad de la cámara de su sistema; en
    /// Linux no hay página, y un fallo que no es de permiso no la ofrece.
    ///
    /// Roturas que atrapa: el aviso dentro de la sala sin el botón; un botón
    /// que abre los ajustes del micrófono, o los de otro sistema; ofrecerlo
    /// en Linux, o para una cámara ocupada.
    #[gpui_kit::test]
    fn a_denied_camera_opens_the_camera_privacy_page(cx: &mut TestAppContext) {
        use crate::system::Os;
        let (_server, window, _, _, _) = in_a_call_with_video(cx);
        let opened = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = opened.clone();
        cx.update(|cx| {
            cx.set_global(super::ThisOs(Os::Windows));
            cx.set_global(super::SettingsOpener(Arc::new(move |url| seen.lock().unwrap().push(url.to_string()))));
        });
        click(window, "voice-camera", cx);
        wait_until(cx, "arrancando", |cx| on_screen(window, "voice-camera-starting", cx));
        tell(cx, VoiceEvent::VideoFailed { source: VideoSource::Camera, code: "voice-camera-denied".into() });
        wait_until(cx, "el botón", |cx| on_screen(window, "voice-error-settings", cx));
        assert_eq!(label(window, "voice-error", cx), cac_core::text(cac_core::Locale::Es, "errors:voice-camera-denied"));
        assert_eq!(label(window, "voice-error-settings", cx), "Activar cámara");
        click(window, "voice-error-settings", cx);
        assert_eq!(*opened.lock().unwrap(), ["ms-settings:privacy-webcam"]);

        cx.update(|cx| cx.set_global(super::ThisOs(Os::MacOs)));
        click(window, "voice-error-settings", cx);
        assert_eq!(opened.lock().unwrap().last().map(String::as_str), Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Camera"));

        cx.update(|cx| cx.set_global(super::ThisOs(Os::Linux)));
        assert!(!on_screen(window, "voice-error-settings", cx), "en Linux ofrece una página que no existe");

        cx.update(|cx| cx.set_global(super::ThisOs(Os::Windows)));
        click(window, "voice-camera", cx);
        wait_until(cx, "arrancando otra vez", |cx| on_screen(window, "voice-camera-starting", cx));
        tell(cx, VoiceEvent::VideoFailed { source: VideoSource::Camera, code: "voice-camera-busy".into() });
        wait_until(cx, "ocupada", |cx| label(window, "voice-error", cx) == "Otro programa está usando la cámara.");
        assert!(!on_screen(window, "voice-error-settings", cx), "una cámara ocupada no se arregla en los ajustes de privacidad");
        stop(cx);
    }

    /// macOS sin «Grabación de pantalla» (12 y 13, sin el selector de
    /// Apple): la sala lo dice y «Activar grabación de pantalla» abre esa
    /// página de Ajustes. Cerrar el selector de Apple sin elegir apaga el
    /// botón sin aviso.
    ///
    /// Roturas que atrapa: el aviso sin el botón, o con uno que abre los
    /// ajustes del micrófono o dice «micrófono»; quedarse girando tras
    /// cancelar el selector, o enseñar un fallo a quien sólo cambió de idea.
    #[gpui_kit::test]
    fn macos_screen_recording_and_closing_apples_picker(cx: &mut TestAppContext) {
        use crate::system::Os;
        let (_server, window, engine, _, _) = in_a_call_with_video(cx);
        let opened = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = opened.clone();
        cx.update(|cx| {
            cx.set_global(super::ThisOs(Os::MacOs));
            cx.set_global(super::SettingsOpener(Arc::new(move |url| seen.lock().unwrap().push(url.to_string()))));
        });
        click(window, "voice-share", cx);
        wait_until(cx, "pidiendo", |cx| on_screen(window, "voice-share-starting", cx));
        assert_eq!(last_call(&engine), "share system", "sin dónde elegir, elige el sistema");
        tell(cx, VoiceEvent::VideoFailed { source: VideoSource::Screen, code: "voice-screen-permission".into() });
        wait_until(cx, "el botón", |cx| on_screen(window, "voice-error-settings", cx));
        assert_eq!(label(window, "voice-error", cx), cac_core::text(cac_core::Locale::Es, "errors:voice-screen-permission"));
        assert_eq!(label(window, "voice-error-settings", cx), "Activar grabación de pantalla");
        click(window, "voice-error-settings", cx);
        assert_eq!(*opened.lock().unwrap(), ["x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"]);

        click(window, "voice-share", cx);
        wait_until(cx, "pidiendo otra vez", |cx| on_screen(window, "voice-share-starting", cx));
        tell(cx, VoiceEvent::VideoFailed { source: VideoSource::Screen, code: cac_core::voice::SHARE_CANCELLED.into() });
        wait_until(cx, "apagado", |cx| !on_screen(window, "voice-share-starting", cx));
        assert!(!on_screen(window, "voice-error", cx), "cancelar no es un fallo");
        stop(cx);
    }

    /// Con varias pantallas y ventanas, compartir abre el selector, con las
    /// pantallas por su número y las ventanas por su título; Escape lo
    /// cierra sin compartir nada, cerrar la sala también, y pulsar una
    /// ventana manda esa al motor.
    ///
    /// Roturas que atrapa: compartir sin preguntar; un selector sin las
    /// ventanas; una pantalla con el nombre del capturador («screen»);
    /// Escape que no cierra, o que comparte; el selector que vuelve al abrir
    /// otra vez la sala; mandar otra fuente que la pulsada; el selector que
    /// se queda abierto después de elegir.
    #[gpui_kit::test]
    fn several_sources_open_the_picker_and_the_one_picked_is_shared(cx: &mut TestAppContext) {
        let (_server, window, engine, _, _) = in_a_call_with_video(cx);
        *engine.sources.lock().unwrap() = ScreenSources { screens: vec![source("screen:1", "screen"), source("screen:2", "screen")], windows: vec![source("window:7", "Notas — Editor")] };

        click(window, "voice-share", cx);
        wait_until(cx, "el selector", |cx| on_screen(window, "voice-picker", cx));
        assert_eq!(label(window, "voice-picker-title", cx), "¿Qué compartes?");
        assert_eq!(label(window, "voice-pick-screen:2", cx), "Pantalla 2");
        assert_eq!(label(window, "voice-pick-window:7", cx), "Notas — Editor");
        assert!(!last_call(&engine).starts_with("share"), "sin elegir no se comparte");

        cx.simulate_keystrokes(window, "escape");
        wait_until(cx, "Escape lo cierra", |cx| !on_screen(window, "voice-picker", cx));
        assert!(!engine.calls.lock().unwrap().iter().any(|call| call.starts_with("share")), "y no comparte nada");

        // Cerrar la sala con el selector abierto no lo deja pendiente.
        click(window, "voice-share", cx);
        wait_until(cx, "abierto", |cx| on_screen(window, "voice-picker", cx));
        cx.update(|cx| Backend::core(cx).voice().close_stage());
        wait_until(cx, "minimizada", |cx| on_screen(window, "voice-mini", cx));
        cx.update(|cx| Backend::core(cx).voice().open_stage());
        wait_until(cx, "de vuelta", |cx| on_screen(window, "voice-share", cx));
        assert!(!on_screen(window, "voice-picker", cx), "el selector no vuelve solo");

        click(window, "voice-share", cx);
        wait_until(cx, "otra vez", |cx| on_screen(window, "voice-picker", cx));
        click(window, "voice-pick-window:7", cx);
        wait_until(cx, "cerrado al elegir", |cx| !on_screen(window, "voice-picker", cx));
        assert_eq!(last_call(&engine), "share window:7");
        assert!(on_screen(window, "voice-share-starting", cx), "y espera al motor");
        stop(cx);
    }

    /// Con la sala abierta, el muro se pone delante de ella: la sala se
    /// minimiza y la llamada sigue.
    ///
    /// Roturas que atrapa: la fila del muro que deja la sala cubriéndolo.
    #[gpui_kit::test]
    fn the_wall_row_minimizes_the_stage(cx: &mut TestAppContext) {
        let (_server, window, _, _, _) = in_a_call_with_video(cx);
        assert!(on_screen(window, "voice-grid", cx));
        // Abrir la sala pliega el panel: se fija desde el riel.
        click(window, "rail-comms", cx);
        wait_until(cx, "el panel", |cx| on_screen(window, "comms-wall", cx));
        click(window, "comms-wall", cx);
        wait_until(cx, "el muro delante", |cx| on_screen(window, "wall", cx));
        assert!(!on_screen(window, "voice-grid", cx) && on_screen(window, "voice-mini", cx), "la sala sigue cubriendo el muro");
        stop(cx);
    }

    /// Lo que compartes tú va al escenario con «Estás compartiendo» y su
    /// botón de parar; pararlo se lo dice al motor y la sala vuelve a la
    /// rejilla. Con una sola pantalla se comparte sin preguntar.
    ///
    /// Roturas que atrapa: preguntar con una sola fuente; tu pantalla sin
    /// botón de parar, o un botón que no para; el escenario que se queda con
    /// tu pantalla después de pararla.
    #[gpui_kit::test]
    fn stopping_your_share_from_the_stage_goes_back_to_the_grid(cx: &mut TestAppContext) {
        let (_server, window, engine, _, _) = in_a_call_with_video(cx);
        *engine.sources.lock().unwrap() = ScreenSources { screens: vec![source("screen:1", "screen")], windows: vec![] };

        click(window, "voice-share", cx);
        wait_until(cx, "pedida sin preguntar", |_| last_call(&engine) == "share screen:1");
        assert!(!on_screen(window, "voice-picker", cx));
        video(cx, "u1", VideoSource::Screen, true);
        wait_until(cx, "tu pantalla, en grande", |cx| label(window, "voice-stage-caption", cx) == "Estás compartiendo");
        assert_eq!(label(window, "voice-share", cx), "Dejar de compartir la pantalla");

        click(window, "voice-stop-sharing", cx);
        wait_until(cx, "la rejilla", |cx| on_screen(window, "voice-grid", cx));
        assert_eq!(last_call(&engine), "stop share");
        assert_eq!(label(window, "voice-share", cx), "Compartir tu pantalla");
        stop(cx);
    }

    /// Elegir una cámara en los ajustes la deja apuntada para la próxima
    /// vez, sin tocar el micrófono ni el altavoz elegidos.
    /// Roturas que atrapa: no guardarla; guardarla como micrófono o altavoz.
    #[gpui_kit::test]
    fn the_camera_chosen_in_settings_is_remembered(cx: &mut TestAppContext) {
        use crate::voice_settings::{DeviceLists, DeviceRow};
        let (_server, window, _, _, workspace) = in_a_call_with_video(cx);
        cx.update(|cx| Backend::core(cx).voice().choose_device(false, Some("mic-1".into())));
        let row = |name: &str, current: bool| DeviceRow { id: name.into(), name: name.into(), current };
        workspace.update(cx, |workspace, cx| {
            workspace.voice_settings.open = true;
            workspace.voice_settings.lists = Some(DeviceLists { cameras: vec![row("Integrated", true), row("Logitech C920", false)], ..DeviceLists::default() });
            cx.notify();
        });
        wait_until(cx, "el grupo Cámara", |cx| on_screen(window, "voice-device-camera-Logitech C920", cx));

        click(window, "voice-device-camera-Logitech C920", cx);
        let choices = cx.update(|cx| Backend::core(cx).voice().device_choices());
        assert_eq!(choices.camera.as_deref(), Some("Logitech C920"));
        assert_eq!((choices.input.as_deref(), choices.output.as_deref()), (Some("mic-1"), None), "lo demás, como estaba");
        stop(cx);
    }
}
