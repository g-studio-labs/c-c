//! El buscador de la barra de arriba (`CommandPalette.tsx`): una caja para
//! todo, con los aciertos separados por origen.
//!
//! El servidor los manda ya separados porque cada origen tiene su propia
//! regla de quién lo puede ver; juntarlos en una lista es invitar a una
//! consulta única. Aquí se conserva esa separación: qué grupos hay, en qué
//! orden, cuándo se pregunta y cómo se parte un fragmento resaltado.

use serde::{Deserialize, Serialize};

use crate::chat::query_escaped;
use crate::error::ApiError;
use crate::texts::{text, Locale};
use crate::Core;

/// Con menos letras no se pregunta.
pub const SEARCH_MIN_CHARS: usize = 2;

/// Un acierto tal como lo manda `GET /api/v1/search/`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default, rename = "where")]
    pub place: Option<String>,
    #[serde(default)]
    pub link: String,
    /// La org de lo encontrado; vacío en una nota, que no es de ninguna.
    #[serde(default)]
    pub org_id: Option<String>,
    /// Sólo en documentación: dónde aparece lo buscado, con `**` en lo encontrado.
    #[serde(default)]
    pub snippet: Option<String>,
    /// Sólo en un acierto de la portada: en qué pestaña.
    #[serde(default)]
    pub tab: Option<String>,
}

/// Lo que contesta el servidor. Cada lista tiene su valor por defecto: la app
/// y el backend se despliegan por separado, y un servidor viejo que no manda
/// alguna no tumba toda la búsqueda.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct SearchResults {
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub tasks: Vec<SearchHit>,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub docs: Vec<SearchHit>,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub notes: Vec<SearchHit>,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub people: Vec<SearchHit>,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub messages: Vec<SearchHit>,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub dms: Vec<SearchHit>,
}

/// Qué grupo es, para que quien pinta le ponga su icono.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub enum SearchKind {
    Tasks,
    Docs,
    Channels,
    Dms,
    Notes,
    People,
}

/// Un trozo de un fragmento: lo encontrado va resaltado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct SnippetPart {
    pub text: String,
    pub found: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct SearchRow {
    /// Por el enlace y no por el id: dos pestañas del mismo documento
    /// comparten id y son dos aciertos.
    pub key: String,
    pub title: String,
    pub place: String,
    pub snippet: Vec<SnippetPart>,
    pub link: String,
    pub org_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct SearchSection {
    pub kind: SearchKind,
    pub label: String,
    pub rows: Vec<SearchRow>,
}

/// Si lo escrito ya se pregunta.
pub fn search_ready(query: &str) -> bool {
    query.trim().chars().count() >= SEARCH_MIN_CHARS
}

pub fn search_route(org_id: Option<&str>, query: &str, groups: bool) -> String {
    let org = org_id.filter(|id| !id.is_empty()).map(|id| format!("orgId={}&", query_escaped(id))).unwrap_or_default();
    let groups = if groups { "groups=1&" } else { "" };
    format!("/api/v1/search/?{org}{groups}q={}", query_escaped(query))
}

/// El servidor marca lo encontrado con `**` y no con HTML a propósito: el
/// texto sale de algo que escribió cualquiera. Se parte por la marca y los
/// trozos impares son lo encontrado.
pub fn snippet_parts(snippet: &str) -> Vec<SnippetPart> {
    snippet
        .split("**")
        .enumerate()
        .filter(|(_, part)| !part.is_empty())
        .map(|(index, part)| SnippetPart { text: part.to_string(), found: index % 2 == 1 })
        .collect()
}

fn tab_name(tab: &str, locale: Locale) -> Option<String> {
    let key = match tab {
        "overview" => "work:docs.overview",
        "runbook" => "work:docs.runbook",
        "decisions" => "work:docs.decisions",
        "links" => "work:docs.links",
        _ => return None,
    };
    Some(text(locale, key))
}

fn row(hit: &SearchHit, locale: Locale) -> SearchRow {
    let place = hit
        .tab
        .as_deref()
        .and_then(|tab| tab_name(tab, locale))
        .or_else(|| hit.place.clone())
        .unwrap_or_default();
    SearchRow {
        key: hit.link.clone(),
        title: hit.title.clone(),
        place,
        snippet: hit.snippet.as_deref().map(snippet_parts).unwrap_or_default(),
        link: hit.link.clone(),
        org_id: hit.org_id.clone().filter(|id| !id.is_empty()),
    }
}

/// Los grupos con aciertos, en su orden: la documentación justo detrás de las
/// tareas, porque quien busca «cómo se despliega esto» busca documentación y
/// tenerla al final es tenerla escondida.
pub fn search_sections(results: &SearchResults, locale: Locale) -> Vec<SearchSection> {
    let groups: [(SearchKind, &str, &Vec<SearchHit>); 6] = [
        (SearchKind::Tasks, "common:palette.tasks", &results.tasks),
        (SearchKind::Docs, "common:palette.docs", &results.docs),
        (SearchKind::Channels, "common:palette.channels", &results.messages),
        (SearchKind::Dms, "common:palette.dms", &results.dms),
        (SearchKind::Notes, "common:palette.notes", &results.notes),
        (SearchKind::People, "common:palette.people", &results.people),
    ];
    groups
        .into_iter()
        .filter(|(_, _, hits)| !hits.is_empty())
        .map(|(kind, label, hits)| SearchSection { kind, label: text(locale, label), rows: hits.iter().map(|hit| row(hit, locale)).collect() })
        .collect()
}

impl Core {
    /// Busca en todo lo que se ve desde la org actual. Con menos de dos
    /// letras no pregunta nada.
    pub async fn search(&self, query: &str) -> Result<SearchResults, ApiError> {
        self.search_in(query, true).await
    }

    /// Without `groups`, what was said in a group conversation stays out.
    pub async fn search_in(&self, query: &str, groups: bool) -> Result<SearchResults, ApiError> {
        if !search_ready(query) {
            return Ok(SearchResults::default());
        }
        let org_id = self.orgs().state().current_org_id;
        self.call("GET", &search_route(org_id.as_deref(), query.trim(), groups), None).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(link: &str) -> SearchHit {
        SearchHit { title: format!("t {link}"), link: link.into(), ..SearchHit::default() }
    }

    #[test]
    fn it_asks_from_two_letters_and_not_for_blanks() {
        assert!(!search_ready(""));
        assert!(!search_ready(" a "));
        assert!(search_ready("ab"));
        assert!(search_ready(" ñu "));
    }

    #[test]
    fn the_route_carries_the_org_and_the_escaped_query() {
        assert_eq!(search_route(Some("o1"), "a b&c", true), "/api/v1/search/?orgId=o1&groups=1&q=a%20b%26c");
        assert_eq!(search_route(None, "xy", true), "/api/v1/search/?groups=1&q=xy");
        assert_eq!(search_route(Some(""), "xy", false), "/api/v1/search/?q=xy");
    }

    #[test]
    fn odd_parts_of_a_snippet_are_the_found_ones() {
        let parts = snippet_parts("antes **casa** después");
        assert_eq!(parts.iter().map(|part| (part.text.as_str(), part.found)).collect::<Vec<_>>(), [("antes ", false), ("casa", true), (" después", false)]);
        assert_eq!(snippet_parts("**solo**").len(), 1);
        assert!(snippet_parts("").is_empty());
        // Nada se toma por marcado: lo de dentro viaja como texto.
        assert_eq!(snippet_parts("<b>x</b>")[0].text, "<b>x</b>");
    }

    #[test]
    fn a_server_that_lacks_a_list_does_not_break_the_others() {
        let results: SearchResults = serde_json::from_str(r#"{"tasks":[{"kind":"task","id":"1","title":"A","link":"/tasks?task=1"}]}"#).unwrap();
        assert_eq!(results.tasks.len(), 1);
        assert!(results.docs.is_empty() && results.dms.is_empty());
    }

    #[test]
    fn the_sections_keep_the_order_and_skip_empty_groups() {
        let results = SearchResults { people: vec![hit("p")], docs: vec![hit("d")], tasks: vec![hit("t")], dms: vec![hit("m")], ..SearchResults::default() };
        let kinds: Vec<SearchKind> = search_sections(&results, Locale::Es).iter().map(|section| section.kind).collect();
        assert_eq!(kinds, [SearchKind::Tasks, SearchKind::Docs, SearchKind::Dms, SearchKind::People]);
        assert!(search_sections(&SearchResults::default(), Locale::Es).is_empty());
    }

    #[test]
    fn two_tabs_of_one_document_are_two_rows_and_say_their_tab() {
        let overview = SearchHit { id: "n1".into(), tab: Some("overview".into()), place: Some("Proyecto".into()), ..hit("/tasks?doc=list:n1&tab=overview") };
        let runbook = SearchHit { tab: Some("runbook".into()), ..overview.clone() };
        let runbook = SearchHit { link: "/tasks?doc=list:n1&tab=runbook".into(), ..runbook };
        let sections = search_sections(&SearchResults { docs: vec![overview, runbook], ..SearchResults::default() }, Locale::Es);
        let rows = &sections[0].rows;
        assert_ne!(rows[0].key, rows[1].key);
        assert_eq!(rows[0].place, text(Locale::Es, "work:docs.overview"));
        assert_eq!(rows[1].place, text(Locale::Es, "work:docs.runbook"));
        // Sin pestaña, lo que dice el servidor.
        let plain = SearchHit { place: Some("Espacio / Lista".into()), ..hit("/x") };
        let sections = search_sections(&SearchResults { tasks: vec![plain], ..SearchResults::default() }, Locale::Es);
        assert_eq!(sections[0].rows[0].place, "Espacio / Lista");
    }

    #[test]
    fn a_note_without_org_has_none() {
        let note = SearchHit { org_id: Some(String::new()), ..hit("/notes/1") };
        assert_eq!(row(&note, Locale::Es).org_id, None);
    }
}
