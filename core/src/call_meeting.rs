//! Lo que le falta a una llamada para ser una reunión con gente de fuera:
//! que la agenda te avise («Empieza ahora»), invitar desde la propia llamada
//! mudándola, y sacar a un invitado.
//!
//! Vino de `components/meetings/MeetingCall.tsx` (`meeting:reminder`),
//! `GuestInviteDialog.tsx` (`moveCall`) y `calls.store.ts` (`kick`).

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::channel_tabs::{call_title, CallInvite};
use crate::error::ApiError;
use crate::stream::ServerEvent;
use crate::voice::{MeetingStart, Voice, VoicePhase};

const GUEST_PREFIX: &str = "guest:";

/// ¿Es de alguien de fuera esta identidad? Por el prefijo, como el servidor.
pub fn is_guest_identity(identity: &str) -> bool {
    identity.starts_with(GUEST_PREFIX)
}

impl MeetingStart {
    /// Una tarjeta que ya caducó no se enseña: el aviso dura un minuto y
    /// luego sólo estorba. Sin hora legible se enseña, que es lo menos malo.
    pub fn expired(&self, now: DateTime<Utc>) -> bool {
        DateTime::parse_from_rfc3339(&self.expires_at).map(|at| at.with_timezone(&Utc) <= now).unwrap_or(false)
    }
}

/// Lo que dejó invitar desde la llamada: el enlace y a cuántos del canal se
/// llevó consigo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct MovedInvite {
    pub invite: CallInvite,
    pub moved_with_me: usize,
}

impl Voice {
    pub(crate) fn meeting_event(&self, event: &ServerEvent) {
        if event.event != "meeting:reminder" {
            return;
        }
        let Ok(start) = serde_json::from_str::<MeetingStart>(&event.data) else { return };
        if start.meeting_id.is_empty() {
            return;
        }
        // Como `meetings.store.ts`: al vencer se quita del estado, no sólo
        // del pintado. Si no, la tarjeta sigue tapando la app hasta otro
        // pintado y una reunión semanal (el mismo id) no vuelve a avisar.
        if let Ok(at) = DateTime::parse_from_rfc3339(&start.expires_at) {
            let wait = (at.with_timezone(&Utc) - Utc::now()).to_std().unwrap_or_default();
            let (core, card) = (self.core.clone(), start.clone());
            crate::rt::spawn(async move {
                crate::rt::sleep(wait).await;
                let voice = core.voice();
                if voice.state().meeting_start.as_ref() == Some(&card) {
                    voice.change(|state| state.meeting_start = None);
                }
            });
        }
        self.change(|state| state.meeting_start = Some(start));
    }

    /// Cierra la tarjeta sin entrar.
    pub fn dismiss_meeting_start(&self) {
        self.change(|state| state.meeting_start = None);
    }

    /// «Entrar»: cierra la tarjeta y entra a la voz de la sala de la reunión.
    /// Devuelve la reunión para que quien pinta abra su canal; sin sala no
    /// hay a dónde ir y sólo se descarta.
    pub async fn start_meeting_now(&self) -> Option<MeetingStart> {
        let start = self.state().meeting_start?;
        self.dismiss_meeting_start();
        if start.space_id.is_empty() {
            return None;
        }
        let org = Some(start.org_id.clone()).filter(|id| !id.is_empty());
        let name = Some(start.space_name.clone()).filter(|name| !name.is_empty());
        self.join_channel(&start.space_id, org, name).await;
        Some(start)
    }

    /// Invitar a gente de fuera desde la llamada del canal. Un invitado no
    /// puede entrar a esa sala, así que crear el enlace **muda la llamada**
    /// (`moveCall`): tú pasas a la reunión y quienes estaban contigo te
    /// siguen solos por `voice.moved`.
    pub async fn invite_from_call(&self, title: &str, ttl_hours: u32) -> Result<MovedInvite, ApiError> {
        let state = self.state();
        let (Some(space_id), true) = (state.space_id.clone(), state.meet_id.is_none() && state.phase != VoicePhase::Out) else {
            return Err(ApiError::Server { status: 400, code: "invite-invalid".into(), message: "Not in a channel call".into() });
        };
        let title = call_title(title).ok_or_else(|| ApiError::Server { status: 400, code: "invite-invalid".into(), message: "A call needs a title".into() })?;
        let org_id = state.org_id.clone().or_else(|| self.core.orgs().state().current_org_id).unwrap_or_default();
        // Cuántos estaban contigo, antes de salir del canal: al entrar a la
        // reunión la lista de gente pasa a ser la de allí.
        let moved_with_me = state.people.iter().filter(|peer| Some(peer.identity.as_str()) != state.me.as_deref() && !is_guest_identity(&peer.identity)).count();
        let body = serde_json::json!({ "orgId": org_id, "spaceId": space_id, "title": title, "ttlHours": ttl_hours, "moveCall": true });
        let invite: CallInvite = self.core.call("POST", "/api/v1/call-invites", Some(body)).await?;
        self.core.call_lists().opened(&space_id, &invite);
        self.join_meeting(&invite.id).await;
        Ok(MovedInvite { invite, moved_with_me })
    }

    /// El enlace de invitado de la reunión en la que estás (`copiarEnlace` en
    /// `VoiceStage.tsx`).
    pub async fn guest_link(&self) -> Result<String, ApiError> {
        let Some(invite_id) = self.state().meet_id else {
            return Err(ApiError::Server { status: 400, code: "invite-invalid".into(), message: "Not in a meeting".into() });
        };
        let invite: CallInvite = self.core.get(&format!("/api/v1/call-invites/{invite_id}")).await?;
        Ok(crate::channel_tabs::guest_link(self.core.base_url(), &invite.link))
    }

    /// Saca a un invitado de la reunión en la que estás. Sólo a los de fuera:
    /// a un compañero no se le quita de la llamada desde aquí.
    pub async fn remove_guest(&self, identity: &str) -> Result<(), ApiError> {
        let guest = identity.strip_prefix(GUEST_PREFIX);
        let Some((invite_id, guest)) = self.state().meet_id.zip(guest) else {
            return Err(ApiError::Server { status: 400, code: "invite-invalid".into(), message: "Only a guest can be removed".into() });
        };
        // The colon goes as it is: the server reads the path without undoing
        // the escapes, and with `%3A` it takes them for a colleague.
        let route = format!("/api/v1/call-invites/{invite_id}/participants/{GUEST_PREFIX}{}/remove", crate::chat::query_escaped(guest));
        self.core.call_ok("POST", &route, Some(serde_json::json!({}))).await
    }
}

impl MeetingStart {
    /// Qué aviso del sistema es este: la misma reunión semanal vuelve a
    /// sonar cada semana con otra hora.
    pub fn announcement_key(&self) -> String {
        format!("{}@{}", self.meeting_id, self.fires_at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Roturas que atrapa: tomar por de fuera a un compañero (le quitaría
    /// el botón de sacar a quien no toca), o a un invitado por compañero
    /// (no se le podría sacar).
    #[test]
    fn only_the_guest_prefix_marks_a_guest() {
        assert!(is_guest_identity("guest:abc"));
        assert!(!is_guest_identity("u1"));
        assert!(!is_guest_identity("xguest:abc"));
    }

    /// Roturas que atrapa: enseñar una tarjeta vencida; descartar una que
    /// aún vale; esconder la que viene sin hora legible.
    #[test]
    fn a_start_card_expires_at_its_time() {
        let at = |text: &str| DateTime::parse_from_rfc3339(text).unwrap().with_timezone(&Utc);
        let card = |expires: &str| MeetingStart { meeting_id: "m".into(), expires_at: expires.into(), ..Default::default() };
        assert!(card("2026-12-05T10:00:00Z").expired(at("2026-12-05T10:00:01Z")));
        assert!(!card("2026-12-05T10:01:00Z").expired(at("2026-12-05T10:00:01Z")));
        assert!(!card("").expired(at("2026-12-05T10:00:01Z")));
    }
}
