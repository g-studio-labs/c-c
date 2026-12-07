//! El aviso del sistema: el globo del escritorio cuando llega un mensaje, y
//! lo que pasa al pulsarlo.
//!
//! Qué se avisa lo decide el core (`cac_core::notice`): aquí sólo se enseña,
//! en el idioma de la app, y se lleva a la conversación al pulsar. El aviso
//! lo pinta el sistema por medio de GPUI (en Linux, por D-Bus al servidor de
//! avisos del escritorio; en macOS y Windows, su centro de avisos), y el clic
//! vuelve al hilo principal con la etiqueta del aviso.
//!
//! En la app de Tauri pulsar un aviso no hacía nada.

use std::collections::HashMap;

use cac_core::{Announcement, NoticeTarget};
use gpui_kit::{App, Global, SharedString, SystemNotification, SystemNotificationResponse};

use crate::backend::Backend;
use crate::lang::locale;

/// A dónde lleva cada aviso enseñado, por su etiqueta. Una etiqueta es una
/// conversación (`chat:<espacio>`, `dm:<conversación>`), así que esto crece
/// como mucho hasta las conversaciones que se tienen.
#[derive(Default)]
struct Notifier {
    targets: HashMap<SharedString, NoticeTarget>,
    /// Los avisos que no son de una conversación (un reporte, una reunión):
    /// su enlace y su organización.
    links: HashMap<SharedString, (String, Option<String>)>,
}

/// Lo que esta sesión entregó al sistema, para el registro de «Qué te llega».
#[derive(Default)]
pub(crate) struct Deliveries(pub cac_core::DeliveryLog);

impl Global for Deliveries {}

/// Entrega un aviso al sistema y lo apunta en el registro. Todo aviso de la
/// app pasa por aquí: lo que no se apuntara no podría explicar por qué «no
/// llegó».
pub(crate) fn deliver(notification: SystemNotification, cx: &mut App) {
    if !cx.has_global::<Deliveries>() {
        cx.set_global(Deliveries::default());
    }
    let title = notification.title.to_string();
    cx.global_mut::<Deliveries>().0.record(&title, chrono::Utc::now());
    cx.show_system_notification(notification);
}

/// El aviso de prueba de «Qué te llega»: el mismo camino que los de verdad.
pub(crate) fn send_test(cx: &mut App) {
    let language = locale(cx);
    deliver(
        SystemNotification {
            tag: SharedString::from("test"),
            title: cac_core::text(language, "common:last.testTitle").into(),
            body: cac_core::text(language, "common:last.testBody").into(),
            actions: Vec::new(),
        },
        cx,
    );
}

/// Te llaman: el aviso del sistema, sin sonido propio (ya suena el timbre).
/// Pulsarlo trae la app al frente, donde está la tarjeta para entrar.
pub(crate) fn show_ring(ring: &cac_core::IncomingRing, cx: &mut App) {
    let language = locale(cx);
    let body = match &ring.invite_id {
        Some(_) => cac_core::text_with(language, "calls:callingYouTo", &[("title", &ring.title)]),
        None => cac_core::text_with(language, "calls:voiceCallIn", &[("channel", &ring.space_name)]),
    };
    deliver(
        SystemNotification {
            tag: SharedString::from(format!("ring:{}", ring.ring_id)),
            title: cac_core::text_with(language, "calls:isCalling", &[("name", &ring.from.name)]).into(),
            body: body.into(),
            actions: Vec::new(),
        },
        cx,
    );
}

/// Una reunión de la agenda empieza ahora.
pub(crate) fn show_meeting_start(start: &cac_core::MeetingStart, cx: &mut App) {
    let language = locale(cx);
    deliver(
        SystemNotification {
            tag: SharedString::from(format!("meeting:{}", start.announcement_key())),
            title: start.title.clone().into(),
            body: cac_core::text(language, "calls:startsNow").into(),
            actions: Vec::new(),
        },
        cx,
    );
}

/// Alguien pide entrar a una reunión que te toca. Pulsarlo trae la app al
/// frente, donde están «Dejar entrar» y «Rechazar».
pub(crate) fn show_knock(knock: &cac_core::GuestKnock, cx: &mut App) {
    let language = locale(cx);
    deliver(
        SystemNotification {
            tag: SharedString::from(format!("knock:{}:{}", knock.invite_id, knock.guest.id)),
            title: cac_core::text_with(language, "calls:knockTitle", &[("name", &knock.guest.name)]).into(),
            body: knock.title.clone().into(),
            actions: Vec::new(),
        },
        cx,
    );
}

/// Alguien empezó a grabar la llamada y quien la tiene minimizada no ve la
/// franja ni el chip: es justo quien sigue hablando sin saberlo.
pub(crate) fn show_recording_started(recording_id: &str, title: String, body: String, cx: &mut App) {
    deliver(SystemNotification { tag: SharedString::from(format!("recording:{recording_id}")), title: title.into(), body: body.into(), actions: Vec::new() }, cx);
}

impl Global for Notifier {}

/// Cuántas veces se trajo la ventana al frente: la plataforma de pruebas no
/// lo apunta, y es la mitad de lo que hace pulsar un aviso.
#[cfg(test)]
pub(crate) struct Fronted(pub usize);

#[cfg(test)]
impl Global for Fronted {}

#[cfg(test)]
pub(crate) fn times_fronted(cx: &App) -> usize {
    cx.try_global::<Fronted>().map_or(0, |fronted| fronted.0)
}

/// Lo prepara al arrancar: sin esto, pulsar un aviso no llega a nadie.
pub fn install(cx: &mut App) {
    cx.set_global(Notifier::default());
    cx.on_system_notification_response(respond);
}

/// Enseña un aviso del sistema que no es de una conversación. Pulsarlo trae
/// la app al frente y, si trae enlace, abre donde lleva.
pub(crate) fn show_alert(alert: cac_core::SystemAlert, cx: &mut App) {
    let language = locale(cx);
    let tag = SharedString::from(alert.tag.clone());
    let notification = SystemNotification { tag: tag.clone(), title: alert.title(language).into(), body: alert.body(language).into(), actions: Vec::new() };
    if !alert.link.is_empty() {
        cx.global_mut::<Notifier>().links.insert(tag, (alert.link, alert.org_id));
    }
    deliver(notification, cx);
    crate::sound::after_alert(cx);
}

/// Enseña un aviso que el core decidió dar.
pub(crate) fn show(announcement: Announcement, cx: &mut App) {
    let language = locale(cx);
    let tag = SharedString::from(announcement.tag.clone());
    let notification = SystemNotification {
        tag: tag.clone(),
        title: announcement.title(language).into(),
        body: announcement.body(language).into(),
        actions: Vec::new(),
    };
    let kind = announcement.kind;
    cx.global_mut::<Notifier>().targets.insert(tag, announcement.target);
    deliver(notification, cx);
    // Después de enseñarlo: un tono sin aviso no dice de qué es.
    crate::sound::after_notice(kind, cx);
}

/// La ventana de la app al frente: al pulsar un aviso, o porque un agente
/// pidió que se mire un pedido ya (`request:open`). Un gestor de ventanas que
/// no deja robar el foco no es un fallo: lo pedido ya está en pantalla.
pub(crate) fn bring_to_front(cx: &mut App) {
    #[cfg(test)]
    {
        let fronted = cx.try_global::<Fronted>().map_or(0, |fronted| fronted.0);
        cx.set_global(Fronted(fronted + 1));
    }
    cx.activate(true);
    if let Some(window) = cx.active_window().or_else(|| cx.windows().first().copied()) {
        let _ = window.update(cx, |_, window, _| window.activate_window());
    }
}

/// Se pulsó un aviso: la ventana al frente, y su conversación delante.
fn respond(response: SystemNotificationResponse, cx: &mut App) {
    let ring = response.tag.starts_with("ring:") || response.tag.starts_with("knock:");
    let target = cx.try_global::<Notifier>().and_then(|notifier| notifier.targets.get(&response.tag).cloned());
    let alert = cx.try_global::<Notifier>().and_then(|notifier| notifier.links.get(&response.tag).cloned());
    if target.is_none() && alert.is_none() && !ring {
        return;
    }
    bring_to_front(cx);
    if let Some((link, org_id)) = alert {
        crate::inbox::follow_alert(link, org_id.unwrap_or_default(), cx);
        return;
    }
    let Some(target) = target else { return };
    Backend::run(cx, move |core| async move {
        core.notices().open(target).await;
    });
}
