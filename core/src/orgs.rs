//! Las organizaciones de quien está dentro, y cuál está mirando.
//!
//! Vino de `app/src/store/orgs.store.ts`. Casi todo lo demás se pide «para
//! una organización» (`?orgId=`), y la zona de la organización decide cuándo
//! es «hoy» para un vencimiento, así que esto va antes que cualquier pantalla.

use serde::{Deserialize, Serialize};

use crate::{ApiError, Core};

const STORAGE_KEY: &str = "orgs";

/// Una organización, vista por quien pregunta. Espejo de
/// `domain.OrganizationResponse`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct Organization {
    pub id: String,
    pub name: String,
    pub slug: String,
    /// El papel de quien pregunta en esta organización: `admin`, `member` o
    /// `viewer`.
    pub role: String,
    #[serde(default)]
    pub member_count: i64,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_invite_role: Option<String>,
    #[serde(default)]
    pub clients_see_only_their_space: bool,
    #[serde(default)]
    pub guests_can_use_dev_tools: bool,
    #[serde(default)]
    pub done_needs_subtasks_done: bool,
    /// La zona horaria de la organización (`America/Mexico_City`). Vacía es
    /// «no la han puesto»: entonces «hoy» es el de quien mira.
    #[serde(default)]
    pub timezone: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct OrgsState {
    pub orgs: Vec<Organization>,
    pub current_org_id: Option<String>,
    pub loading: bool,
    pub error: Option<String>,
}

/// Lo que se dice de una organización debajo de su nombre: el papel de quien
/// mira, cuánta gente tiene y cuántos espacios. Lo que no se sabe (cero) no
/// se dice.
///
/// Vino de `app/src/components/OrgSwitcher.tsx`. El plural lo pone el
/// catálogo: «1 espacio» y «2 espacios» no se diferencian en una ese en todos
/// los idiomas.
pub fn org_hint(org: &Organization, spaces: usize, locale: crate::texts::Locale) -> String {
    let key = format!("common:roles.{}", org.role);
    let mut role = org.role.clone();
    if crate::texts::has_text(&key) {
        role = crate::texts::text(locale, &key);
    } else if let Some(first) = role.get_mut(0..1) {
        // Un papel que el catálogo no conoce se enseña como venga.
        first.make_ascii_uppercase();
    }
    let members = (org.member_count > 0).then(|| crate::texts::text_count(locale, "common:count.members", org.member_count));
    let spaces = (spaces > 0).then(|| crate::texts::text_count(locale, "common:count.spaces", spaces as i64));
    [Some(role).filter(|role| !role.is_empty()), members, spaces].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// Las iniciales para un avatar: las dos primeras letras de cómo se le llama
/// (su nombre, o su usuario si no lo ha puesto). Como `inicialesDe` en
/// `app/src/lib/nombres.ts`.
pub fn initials(name: Option<&str>, username: &str) -> String {
    let shown = name.map(str::trim).filter(|name| !name.is_empty()).unwrap_or(username);
    shown.chars().take(2).flat_map(char::to_uppercase).collect()
}

impl OrgsState {
    pub fn current(&self) -> Option<&Organization> {
        let id = self.current_org_id.as_deref()?;
        self.orgs.iter().find(|org| org.id == id)
    }

    /// La zona de la organización que se mira, si tiene una puesta.
    pub fn current_zone(&self) -> Option<&str> {
        self.current().map(|org| org.timezone.as_str()).filter(|zone| !zone.is_empty())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Remembered {
    current_org_id: Option<String>,
    /// Whose it was. Missing in what an older version stored.
    #[serde(default)]
    person: Option<String>,
}

/// Las organizaciones de este core.
pub struct Orgs {
    pub(crate) core: Core,
}

impl Core {
    pub fn orgs(&self) -> Orgs {
        Orgs { core: self.seated() }
    }
}

impl Orgs {
    pub fn state(&self) -> OrgsState {
        self.core.own().orgs.lock().expect("orgs lock").clone()
    }

    pub(crate) fn update(&self, change: impl FnOnce(&mut OrgsState)) {
        let state = {
            let mut state = self.core.own().orgs.lock().expect("orgs lock");
            change(&mut state);
            state.clone()
        };
        self.core.tell(|to| to.orgs_changed(state));
    }

    /// Pone la organización tal como la dejó un cambio.
    pub(crate) fn replace(&self, org: Organization) {
        self.update(|state| {
            if let Some(slot) = state.orgs.iter_mut().find(|candidate| candidate.id == org.id) {
                *slot = org;
            }
        });
    }

    /// La que se miraba la última vez, para arrancar en ella.
    pub(crate) fn restore(&self) {
        let Some(raw) = self.core.inner.storage.get(STORAGE_KEY) else { return };
        let Ok(saved) = serde_json::from_str::<Remembered>(&raw) else { return };
        let me = self.core.session().map(|session| session.id);
        if saved.person.is_some() && saved.person != me {
            return;
        }
        self.core.own().orgs.lock().expect("orgs lock").current_org_id = saved.current_org_id;
    }

    /// The one another app remembered, if the core has none yet. Whether it is
    /// theirs is known when they load.
    pub(crate) fn take_remembered(&self, org_id: &str) {
        if org_id.is_empty() || self.state().current_org_id.is_some() {
            return;
        }
        self.update(|state| state.current_org_id = Some(org_id.to_string()));
        self.remember();
    }

    pub(crate) fn remember_current(&self) {
        self.remember();
    }

    fn remember(&self) {
        let saved = Remembered { current_org_id: self.state().current_org_id, person: self.core.session().map(|session| session.id) };
        if let Ok(raw) = serde_json::to_string(&saved) {
            self.core.remember(STORAGE_KEY, &raw);
        }
    }

    /// Pide las organizaciones y decide cuál se mira.
    ///
    /// La que se miraba, si sigue siendo de esta persona; si no —la sacaron,
    /// o es la primera vez— la primera de la lista. Quedarse con una que ya
    /// no es suya dejaría todas las pantallas pidiendo datos de una
    /// organización que el servidor le niega.
    ///
    /// Un fallo queda en el estado.
    pub async fn load(&self) {
        let _ = self.try_load().await;
    }

    pub(crate) async fn try_load(&self) -> Result<(), ApiError> {
        self.update(|state| {
            state.loading = true;
            state.error = None;
        });
        match self.core.get_list::<Organization>("/api/v1/organizations/").await {
            Ok(orgs) => {
                self.update(|state| {
                    let still_mine = state
                        .current_org_id
                        .as_ref()
                        .is_some_and(|id| orgs.iter().any(|org| &org.id == id));
                    if !still_mine {
                        state.current_org_id = orgs.first().map(|org| org.id.clone());
                    }
                    state.orgs = orgs;
                    state.loading = false;
                });
                self.remember();
                Ok(())
            }
            // La lista que hubiera se queda: un fallo de red no es «no
            // perteneces a ninguna».
            Err(error) => {
                self.update(|state| {
                    state.error = Some(error.to_string());
                    state.loading = false;
                });
                if !self.core.is_gone() {
                    self.core.stream().heal_orgs();
                }
                Err(error)
            }
        }
    }

    /// Cambia de organización. Una que no es de esta persona no se acepta.
    pub fn set_current(&self, org_id: &str) -> bool {
        if !self.state().orgs.iter().any(|org| org.id == org_id) {
            return false;
        }
        self.update(|state| state.current_org_id = Some(org_id.to_string()));
        self.remember();
        true
    }
}

#[cfg(test)]
mod hint_tests {
    use super::{initials, org_hint, Organization};
    use crate::texts::Locale;

    fn org(role: &str, members: i64) -> Organization {
        serde_json::from_value(serde_json::json!({
            "id": "o1", "name": "Dwit México", "slug": "dwit", "role": role, "memberCount": members,
            "createdAt": "2026-06-09T12:00:00Z",
        }))
        .unwrap()
    }

    /// Debajo del nombre va el papel, la gente y los espacios, con su plural,
    /// y lo que no se sabe no se dice.
    ///
    /// Roturas que atrapa: «1 miembros»; «0 espacios» mientras el árbol
    /// carga; el papel en minúscula, como lo manda el servidor; separadores
    /// sueltos cuando falta una parte.
    #[test]
    fn an_organization_says_who_you_are_and_how_big_it_is() {
        assert_eq!(org_hint(&org("admin", 5), 12, Locale::Es), "Admin · 5 miembros · 12 espacios");
        assert_eq!(org_hint(&org("member", 1), 1, Locale::Es), "Miembro · 1 miembro · 1 espacio");
        assert_eq!(org_hint(&org("viewer", 1), 0, Locale::En), "Viewer · 1 member");
        assert_eq!(org_hint(&org("owner", 0), 0, Locale::Es), "Owner", "uno que el catálogo no conoce");
        assert_eq!(org_hint(&org("viewer", 0), 0, Locale::Es), "Lector");
        assert_eq!(org_hint(&org("", 2), 0, Locale::En), "2 members");
    }

    /// Roturas que atrapa: las iniciales del usuario cuando hay nombre; un
    /// avatar vacío para quien no ha puesto nombre; partir una letra con
    /// acento.
    #[test]
    fn initials_come_from_how_someone_is_called() {
        assert_eq!(initials(Some("Jose Guzman"), "romanshk"), "JO");
        assert_eq!(initials(Some("  "), "romanshk"), "RO");
        assert_eq!(initials(None, "ana"), "AN");
        assert_eq!(initials(Some("Ángel"), "x"), "ÁN");
        assert_eq!(initials(None, ""), "");
    }
}
