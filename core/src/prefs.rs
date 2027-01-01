//! Lo que cada persona elige de cómo ve cac: el tema y el idioma.
//!
//! Vino de `app/src/store/theme.store.ts` y `lib/locale-sync.ts`. No van al
//! mismo sitio, y es a propósito: el tema es de **esta máquina** (una pantalla
//! con luz de día y otra de noche no quieren lo mismo) y se guarda aquí; el
//! idioma es de **la persona** y se guarda en su cuenta, para que la siga a
//! cualquier dispositivo. El panel plegado o fijo también es de la máquina:
//! depende de lo ancha que sea su pantalla (`sidebar.tsx` lo guardaba en una
//! cookie del navegador, que es lo mismo).

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::texts::Locale;
use crate::Core;

/// La clave bajo la que se guarda el tema.
const THEME_KEY: &str = "theme";

/// La clave bajo la que se guarda cómo se mira «Mi trabajo».
const WORK_LAYOUT_KEY: &str = "work-layout";

/// La clave bajo la que se guarda si «Mi trabajo» se agrupa por fecha.
const WORK_BY_DATE_KEY: &str = "work-by-date";
const WORK_OPEN_SPACE_KEY: &str = "work-open-space";
const WORK_FOLDED_SPACES_KEY: &str = "work-folded-spaces";

/// La clave bajo la que se guarda si el panel va fijo o plegado.
const PANEL_KEY: &str = "panel-pinned";

/// La tecla que, con la del sistema (⌘ en un Mac, Ctrl en los demás), pliega
/// y despliega el panel: la `b` de `SIDEBAR_KEYBOARD_SHORTCUT` en
/// `app/src/components/ui/sidebar.tsx`.
const PANEL_SHORTCUT_KEY: &str = "b";

/// Las teclas que acompañan a una pulsación.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct KeysHeld {
    /// La del sistema para los atajos: ⌘ en un Mac, Ctrl en los demás.
    pub secondary: bool,
    pub shift: bool,
    pub alt: bool,
}

/// Si esa pulsación es la que pliega el panel: ⌘B o Ctrl+B, sin nada más.
///
/// Con Mayúsculas o Alt no: son otros atajos (y en un teclado con AltGr,
/// otra letra). `sidebar.tsx` sólo miraba `metaKey || ctrlKey`.
pub fn folds_panel(key: &str, held: KeysHeld) -> bool {
    held.secondary && !held.shift && !held.alt && key.eq_ignore_ascii_case(PANEL_SHORTCUT_KEY)
}

/// Si esa pulsación abre el buscador: ⌘K o Ctrl+K, sin nada más
/// (`AppLayout.tsx`).
pub fn opens_search(key: &str, held: KeysHeld) -> bool {
    held.secondary && !held.shift && !held.alt && key.eq_ignore_ascii_case("k")
}

/// Si esa pulsación abre la búsqueda de Notas: ⌘P o Ctrl+P, sin nada más
/// (`Notes.tsx`).
pub fn opens_note_search(key: &str, held: KeysHeld) -> bool {
    held.secondary && !held.shift && !held.alt && key.eq_ignore_ascii_case("p")
}

/// Hacia dónde mueve esa pulsación entre las conversaciones con algo sin
/// leer: Alt+↑ a la anterior (−1), Alt+↓ a la siguiente (1), sin nada más.
pub fn unread_step(key: &str, held: KeysHeld) -> Option<i32> {
    if !held.alt || held.secondary || held.shift {
        return None;
    }
    match key {
        "up" => Some(-1),
        "down" => Some(1),
        _ => None,
    }
}

/// Si esa pulsación silencia o activa el micrófono en una llamada: ⌘⇧M o
/// Ctrl+Mayúsculas+M (sin Mayúsculas sería la `m` de escribir).
pub fn mutes_call(key: &str, held: KeysHeld) -> bool {
    held.secondary && held.shift && !held.alt && key.eq_ignore_ascii_case("m")
}

/// A qué puesto del riel lleva esa pulsación: ⌘1–⌘9 (Ctrl fuera del Mac),
/// sin nada más, como `AppRail.tsx`. El puesto, contado desde 1, no el
/// módulo. Con Alt o Mayúsculas no: el editor usa ⌘⌥1 para los títulos.
pub fn rail_slot(key: &str, held: KeysHeld) -> Option<usize> {
    if !held.secondary || held.shift || held.alt {
        return None;
    }
    key.parse::<usize>().ok().filter(|slot| (1..=9).contains(slot))
}

/// Un texto del catálogo que anuncia un atajo, dicho para este sistema.
///
/// Los catálogos los escriben como en un Mac («Plegar el panel (⌘B)»), que
/// es donde nació la app de siempre; en Linux y Windows no hay tecla ⌘ y se
/// dice «Ctrl+B».
pub fn shortcut_text(text: &str, mac: bool) -> String {
    if mac {
        text.to_string()
    } else {
        text.replace('⌘', "Ctrl+")
    }
}

/// De los idiomas que el sistema dice preferir, en su orden, cuál se toma:
/// el primero en el que cac está escrito.
///
/// macOS y Windows no dan un idioma sino una lista («francés, y si no,
/// castellano»). Quedarse con el primero a secas dejaría en inglés —el de
/// reserva— a quien tiene el castellano de segundo y lo entiende mejor. Si
/// cac no habla ninguno se devuelve el primero, que es lo que el sistema
/// dijo: `pick_locale` acaba en inglés igual.
pub fn first_spoken(preferred: &[String]) -> Option<String> {
    preferred.iter().find(|tag| Locale::from_tag(tag).is_some()).or_else(|| preferred.first()).cloned()
}

/// Cómo se mira «Mi trabajo»: las tres leen las mismas tareas ya traídas,
/// ninguna vuelve a pedirlas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[serde(rename_all = "lowercase")]
pub enum WorkLayout {
    /// En lista si nadie eligió: es la que cabe en cualquier ancho.
    #[default]
    List,
    Board,
    Calendar,
}

/// Qué tema quiere quien mira.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    /// El que diga el sistema.
    System,
    Light,
    /// Oscuro si nadie eligió: cac es una herramienta de logs, estados y
    /// líneas de tiempo.
    #[default]
    Dark,
}

/// Si toca pintar en oscuro. `system_is_dark` es lo que dice el sistema, si
/// lo dice: uno que no contesta cuenta como oscuro.
pub fn is_dark(preference: ThemePreference, system_is_dark: Option<bool>) -> bool {
    match preference {
        ThemePreference::Dark => true,
        ThemePreference::Light => false,
        ThemePreference::System => system_is_dark.unwrap_or(true),
    }
}

impl Core {
    /// El tema elegido en esta máquina.
    pub fn theme(&self) -> ThemePreference {
        self.inner
            .storage
            .get(THEME_KEY)
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    /// Elige el tema, y lo recuerda.
    pub fn set_theme(&self, preference: ThemePreference) -> Result<(), ApiError> {
        let raw = serde_json::to_string(&preference).map_err(|error| ApiError::Storage(error.to_string()))?;
        self.inner.storage.set(THEME_KEY, &raw).map_err(ApiError::Storage)
    }

    /// Cómo se mira «Mi trabajo» en esta máquina. Algo guardado que ya no
    /// se sabe pintar (una vista que se quitó) cuenta como no elegido.
    pub fn work_layout(&self) -> WorkLayout {
        self.inner
            .storage
            .get(WORK_LAYOUT_KEY)
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    /// Elige cómo se mira «Mi trabajo», y lo recuerda.
    pub fn set_work_layout(&self, layout: WorkLayout) -> Result<(), ApiError> {
        let raw = serde_json::to_string(&layout).map_err(|error| ApiError::Storage(error.to_string()))?;
        self.inner.storage.set(WORK_LAYOUT_KEY, &raw).map_err(ApiError::Storage)
    }

    /// Si «Mi trabajo» se agrupa por fecha en este aparato; si nadie eligió,
    /// por espacio.
    pub fn work_by_date(&self) -> bool {
        self.inner.storage.get(WORK_BY_DATE_KEY).and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or(false)
    }

    pub fn set_work_by_date(&self, by_date: bool) -> Result<(), ApiError> {
        let raw = serde_json::to_string(&by_date).map_err(|error| ApiError::Storage(error.to_string()))?;
        self.inner.storage.set(WORK_BY_DATE_KEY, &raw).map_err(ApiError::Storage)
    }

    /// What was left folded, and showing everything, in «All my work» of that organization.
    pub fn work_folds(&self, org_id: &str) -> crate::mywork::WorkFolds {
        crate::mywork::WorkFolds {
            open: self.work_open_spaces().remove(org_id).unwrap_or_default(),
            folded: self.work_folded_spaces().remove(org_id).unwrap_or_default(),
        }
    }

    /// Folds that space down to its name, or unfolds it.
    pub fn fold_work_space(&self, org_id: &str, space_id: &str) -> Result<(), ApiError> {
        let mut folded = self.work_folded_spaces();
        let spaces = folded.entry(org_id.to_string()).or_default();
        if !spaces.remove(space_id) {
            spaces.insert(space_id.to_string());
        }
        let raw = serde_json::to_string(&folded).map_err(|error| ApiError::Storage(error.to_string()))?;
        self.inner.storage.set(WORK_FOLDED_SPACES_KEY, &raw).map_err(ApiError::Storage)
    }

    fn work_folded_spaces(&self) -> std::collections::BTreeMap<String, std::collections::BTreeSet<String>> {
        self.inner.storage.get(WORK_FOLDED_SPACES_KEY).and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default()
    }

    /// Shows every task of that space; asked again, only its first ones.
    pub fn toggle_work_space(&self, org_id: &str, space_id: &str) -> Result<(), ApiError> {
        let mut open = self.work_open_spaces();
        let spaces = open.entry(org_id.to_string()).or_default();
        if !spaces.remove(space_id) {
            spaces.insert(space_id.to_string());
        }
        let raw = serde_json::to_string(&open).map_err(|error| ApiError::Storage(error.to_string()))?;
        self.inner.storage.set(WORK_OPEN_SPACE_KEY, &raw).map_err(ApiError::Storage)
    }

    fn work_open_spaces(&self) -> std::collections::BTreeMap<String, std::collections::BTreeSet<String>> {
        /// What is stored: until 2027 an organization had a single space open.
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Stored {
            One(String),
            Many(std::collections::BTreeSet<String>),
        }
        let stored: std::collections::BTreeMap<String, Stored> =
            self.inner.storage.get(WORK_OPEN_SPACE_KEY).and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default();
        let spaces = |stored| match stored {
            Stored::One(space) => [space].into(),
            Stored::Many(spaces) => spaces,
        };
        stored.into_iter().map(|(org, stored)| (org, spaces(stored))).collect()
    }

    /// Si el panel va fijo al lado del riel. Fijo si nadie lo plegó, y
    /// también si lo guardado no se entiende: un panel escondido sin que
    /// nadie lo pidiera parece una app a la que le falta el árbol.
    pub fn panel_pinned(&self) -> bool {
        self.inner.storage.get(PANEL_KEY).and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or(true)
    }

    /// Fija el panel o lo pliega, y lo recuerda en esta máquina.
    pub fn set_panel_pinned(&self, pinned: bool) -> Result<(), ApiError> {
        let raw = serde_json::to_string(&pinned).map_err(|error| ApiError::Storage(error.to_string()))?;
        self.inner.storage.set(PANEL_KEY, &raw).map_err(ApiError::Storage)
    }

    /// El idioma que eligió quien está dentro; `None` es «el del sistema».
    pub fn locale_preference(&self) -> Option<Locale> {
        self.session().and_then(|session| session.locale).as_deref().and_then(Locale::from_tag)
    }

    /// Elige el idioma: cambia ya en esta pantalla y se guarda en la cuenta.
    ///
    /// En ese orden: quien pulsa «Español» lo ve en español aunque el
    /// servidor tarde o no conteste. Si no se pudo guardar se dice, pero lo
    /// elegido aquí se queda: es lo que la persona pidió.
    pub async fn set_locale(&self, preference: Option<Locale>) -> Result<(), ApiError> {
        let me = &self.seated();
        let Some(mut session) = me.session() else { return Err(ApiError::SessionExpired) };
        session.locale = preference.map(|locale| locale.tag().to_string());
        me.update_session(session)?;

        // Vacío es un valor, no una ausencia: es como se dice «el del sistema».
        let body = serde_json::json!({ "locale": preference.map(Locale::tag).unwrap_or("") });
        me.call_ok("PATCH", "/api/v1/auth/locale", Some(body)).await
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_plain_secondary_k_opens_the_search() {
        let held = |secondary, shift, alt| KeysHeld { secondary, shift, alt };
        assert!(opens_search("k", held(true, false, false)));
        assert!(opens_search("K", held(true, false, false)));
        assert!(!opens_search("k", held(false, false, false)));
        assert!(!opens_search("k", held(true, true, false)));
        assert!(!opens_search("k", held(true, false, true)));
        assert!(!opens_search("j", held(true, false, false)));
    }

    #[test]
    fn only_the_plain_secondary_p_opens_the_note_search() {
        let held = |secondary, shift, alt| KeysHeld { secondary, shift, alt };
        assert!(opens_note_search("p", held(true, false, false)));
        assert!(!opens_note_search("p", held(false, false, false)));
        assert!(!opens_note_search("p", held(true, true, false)));
        assert!(!opens_note_search("k", held(true, false, false)));
    }

    use super::*;

    #[test]
    fn alt_arrows_step_through_unread_and_only_those_keys_mute() {
        let held = |secondary, shift, alt| KeysHeld { secondary, shift, alt };
        assert_eq!((unread_step("up", held(false, false, true)), unread_step("down", held(false, false, true))), (Some(-1), Some(1)));
        assert_eq!(unread_step("up", held(false, false, false)), None, "la flecha sola mueve el cursor");
        assert_eq!(unread_step("up", held(true, false, true)), None);
        assert_eq!(unread_step("up", held(false, true, true)), None);
        assert_eq!(unread_step("left", held(false, false, true)), None);
        assert!(mutes_call("m", held(true, true, false)));
        assert!(mutes_call("M", held(true, true, false)));
        assert!(!mutes_call("m", held(true, false, false)));
        assert!(!mutes_call("m", held(false, true, false)));
        assert!(!mutes_call("m", held(true, true, true)));
    }

    /// Roturas que atrapa: que Ctrl+Alt+1 (el título del editor) o un 1 sin
    /// Ctrl cambien de módulo, o que el 0 lleve a algún sitio.
    #[test]
    fn only_a_bare_secondary_digit_picks_a_rail_slot() {
        let ctrl = KeysHeld { secondary: true, shift: false, alt: false };
        assert_eq!(rail_slot("1", ctrl), Some(1));
        assert_eq!(rail_slot("9", ctrl), Some(9));
        assert_eq!(rail_slot("0", ctrl), None);
        assert_eq!(rail_slot("b", ctrl), None);
        assert_eq!(rail_slot("1", KeysHeld { alt: true, ..ctrl }), None);
        assert_eq!(rail_slot("1", KeysHeld { shift: true, ..ctrl }), None);
        assert_eq!(rail_slot("1", KeysHeld { secondary: false, ..ctrl }), None);
    }
}
