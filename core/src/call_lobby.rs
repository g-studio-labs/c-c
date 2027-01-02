//! La sala de espera de una reunión: quien llega con el enlace pide entrar y
//! un miembro le deja o le dice que no.
//!
//! Vino de `app/src/store/calls.store.ts` (`waiting`, `onKnock`, `admit`,
//! `reject`) y del `call:knock` de `hooks/use-report-events.ts`.
//!
//! El servidor avisa a **toda la organización** (`CallInviteService.knock`):
//! decide cualquiera que esté dentro. Por eso aquí se guarda lo de cualquier
//! reunión, y quien pinta enseña la de la sala abierta y las que creaste tú.
//! Lo que llegó antes de entrar no vino por evento: al entrar a la reunión (y
//! al volver el stream) se pide la lista al servidor.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::stream::ServerEvent;
use crate::voice::{Voice, VoicePhase, VoiceState};

/// Alguien de fuera que espera (`domain.WaitingGuest`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct WaitingGuest {
    pub id: String,
    pub name: String,
    pub created_at: String,
}

/// Quién espera en una reunión.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct MeetingLobby {
    pub invite_id: String,
    pub title: String,
    /// Quién la creó: a esa persona se le avisa aunque no esté dentro.
    pub created_by: String,
    pub guests: Vec<WaitingGuest>,
}

/// Alguien acaba de llamar a la puerta de una reunión que te toca (estás en
/// ella o la creaste). Quien pinta da un aviso del sistema por cada `guest.id`.
/// Van en una lista (`VoiceState.knocks`) y no en un solo hueco: dos
/// llegadas antes de un pintado darían un solo aviso.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct GuestKnock {
    pub invite_id: String,
    pub title: String,
    pub guest: WaitingGuest,
}

/// `call:knock` (`domain.CallKnock`).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Knock {
    invite_id: String,
    title: String,
    created_by: String,
    guest: WaitingGuest,
    status: String,
}

/// Cuántas llegadas sin pintar se guardan. Quien pinta se queda con las que
/// no ha anunciado; el tope sólo evita que crezca sin fin con la app sin
/// pintar.
const KNOCKS_KEPT: usize = 16;

/// Quitar a alguien de la espera. Una reunión que se queda sin nadie se va.
fn drop_guest(state: &mut VoiceState, invite_id: &str, guest_id: &str) {
    state.knocks.retain(|knock| knock.invite_id != invite_id || knock.guest.id != guest_id);
    for lobby in state.lobbies.iter_mut().filter(|lobby| lobby.invite_id == invite_id) {
        lobby.guests.retain(|guest| guest.id != guest_id);
    }
    state.lobbies.retain(|lobby| !lobby.guests.is_empty());
}

/// Las salas de espera que se le enseñan a `me`: la de la reunión en la que
/// está y las de las reuniones que creó. La de la sala abierta va primero.
pub fn lobbies_for(state: &VoiceState, me: &str) -> Vec<MeetingLobby> {
    let here = state.meet_id.as_deref().filter(|_| state.phase != VoicePhase::Out);
    let mut shown: Vec<MeetingLobby> = state
        .lobbies
        .iter()
        .filter(|lobby| here == Some(lobby.invite_id.as_str()) || (!me.is_empty() && lobby.created_by == me))
        .cloned()
        .collect();
    shown.sort_by_key(|lobby| here != Some(lobby.invite_id.as_str()));
    shown
}

impl Voice {
    /// Pide quién espera en la reunión en la que estás. Reemplaza la lista
    /// por la del servidor (lo que se decidió durante un corte ya no está),
    /// más quien llamó a la puerta mientras la petición iba de camino: la
    /// respuesta se calculó antes de que llegara.
    pub async fn load_lobby(&self) {
        let state = self.state();
        let Some(invite) = state.meet_id.clone().filter(|_| state.phase != VoicePhase::Out) else {
            return;
        };
        let before: HashSet<String> = state.lobbies.iter().filter(|lobby| lobby.invite_id == invite).flat_map(|lobby| lobby.guests.iter().map(|guest| guest.id.clone())).collect();
        let Ok(mut guests) = self.core.get_list::<WaitingGuest>(&format!("/api/v1/call-invites/{invite}/guests")).await else {
            return;
        };
        self.change(|state| {
            let known = state.lobbies.iter().find(|lobby| lobby.invite_id == invite).cloned();
            if let Some(lobby) = &known {
                for guest in &lobby.guests {
                    if !before.contains(&guest.id) && !guests.iter().any(|known| known.id == guest.id) {
                        guests.push(guest.clone());
                    }
                }
            }
            state.lobbies.retain(|lobby| lobby.invite_id != invite);
            if guests.is_empty() {
                return;
            }
            let (title, created_by) = match known {
                Some(lobby) => (lobby.title, lobby.created_by),
                None => (state.title.clone().unwrap_or_default(), String::new()),
            };
            state.lobbies.push(MeetingLobby { invite_id: invite.clone(), title, created_by, guests });
        });
    }

    /// Dejar entrar a quien espera.
    pub async fn admit_guest(&self, invite_id: &str, guest_id: &str) -> Result<(), ApiError> {
        self.decide_guest(invite_id, guest_id, "admit").await
    }

    /// Decirle que no a quien espera.
    pub async fn reject_guest(&self, invite_id: &str, guest_id: &str) -> Result<(), ApiError> {
        self.decide_guest(invite_id, guest_id, "reject").await
    }

    /// La fila se quita al contestar el servidor, no antes. Si otro miembro
    /// decidió primero (409 `guest-not-waiting`) se quita igual y sin ruido:
    /// ya no espera, que es lo que se quería.
    async fn decide_guest(&self, invite_id: &str, guest_id: &str, verb: &str) -> Result<(), ApiError> {
        let answer = self.core.call_ok("POST", &format!("/api/v1/call-invites/{invite_id}/guests/{guest_id}/{verb}"), Some(serde_json::json!({}))).await;
        let gone = match &answer {
            Ok(()) => true,
            Err(ApiError::Server { code, .. }) => code == "guest-not-waiting",
            Err(_) => false,
        };
        if gone {
            self.change(|state| drop_guest(state, invite_id, guest_id));
            return Ok(());
        }
        answer
    }

    /// Un `call:knock`: alguien llegó, o alguien ya decidió.
    fn knocked(&self, knock: Knock) {
        let me = self.core.session().map(|session| session.id).unwrap_or_default();
        self.change(|state| {
            if knock.status != "waiting" {
                drop_guest(state, &knock.invite_id, &knock.guest.id);
                return;
            }
            let here = state.phase != VoicePhase::Out && state.meet_id.as_deref() == Some(knock.invite_id.as_str());
            let lobby = match state.lobbies.iter_mut().position(|lobby| lobby.invite_id == knock.invite_id) {
                Some(at) => &mut state.lobbies[at],
                None => {
                    state.lobbies.push(MeetingLobby { invite_id: knock.invite_id.clone(), ..Default::default() });
                    state.lobbies.last_mut().expect("just pushed")
                }
            };
            lobby.title = knock.title.clone();
            lobby.created_by = knock.created_by.clone();
            if lobby.guests.iter().any(|guest| guest.id == knock.guest.id) {
                return;
            }
            lobby.guests.push(knock.guest.clone());
            if here || (!me.is_empty() && knock.created_by == me) {
                state.knocks.push(GuestKnock { invite_id: knock.invite_id, title: knock.title, guest: knock.guest });
                let extra = state.knocks.len().saturating_sub(KNOCKS_KEPT);
                state.knocks.drain(..extra);
            }
        });
    }

    pub(crate) fn lobby_event(&self, event: &ServerEvent) {
        if event.event != "call:knock" {
            return;
        }
        if let Ok(knock) = serde_json::from_str::<Knock>(&event.data) {
            if !knock.invite_id.is_empty() && !knock.guest.id.is_empty() {
                self.knocked(knock);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lobby(invite: &str, by: &str, guests: &[&str]) -> MeetingLobby {
        MeetingLobby {
            invite_id: invite.into(),
            title: format!("Reunión {invite}"),
            created_by: by.into(),
            guests: guests.iter().map(|id| WaitingGuest { id: (*id).into(), name: (*id).into(), created_at: String::new() }).collect(),
        }
    }

    /// A quién se le enseña cada sala de espera. Roturas que atrapa: enseñar
    /// la de cualquier reunión de la organización; no enseñar la tuya cuando
    /// no estás dentro; contar como «aquí» una reunión de la que ya saliste;
    /// que la de la sala abierta no vaya primero.
    #[test]
    fn whose_lobbies_are_shown() {
        let state = VoiceState {
            phase: VoicePhase::In,
            meet_id: Some("m2".into()),
            lobbies: vec![lobby("m1", "u1", &["g1"]), lobby("m2", "u9", &["g2"]), lobby("m3", "u9", &["g3"])],
            ..VoiceState::default()
        };
        let ids = |shown: Vec<MeetingLobby>| shown.into_iter().map(|lobby| lobby.invite_id).collect::<Vec<_>>();
        assert_eq!(ids(lobbies_for(&state, "u1")), ["m2", "m1"]);
        assert_eq!(ids(lobbies_for(&VoiceState { phase: VoicePhase::Out, ..state.clone() }, "u1")), ["m1"]);
        assert_eq!(ids(lobbies_for(&state, "")), ["m2"]);
    }

    /// Quitar a alguien. Rotura que atrapa: dejar una reunión vacía en la
    /// lista (pintaría un aviso sin nadie).
    #[test]
    fn an_empty_lobby_goes_away() {
        let mut state = VoiceState { lobbies: vec![lobby("m1", "u1", &["g1", "g2"]), lobby("m2", "u1", &["g1"])], ..VoiceState::default() };
        drop_guest(&mut state, "m1", "g1");
        assert_eq!(state.lobbies.len(), 2);
        assert_eq!(state.lobbies[0].guests.len(), 1);
        drop_guest(&mut state, "m2", "g1");
        assert_eq!(state.lobbies.len(), 1);
    }
}
