//! El filtro de una lista de tareas. Vino de `app/src/lib/task-filter.ts`.

use unicode_normalization::UnicodeNormalization;

use super::types::{OpenTask, WorkLens};
use crate::org_admin::{member_face, OrgMember};

/// El valor de «sin asignar». No puede chocar con un id: los ids son UUID.
pub const NOBODY: &str = "-";

/// Lo que filtra una lista. Vacío es «cualquiera» en cada campo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct TaskFilter {
    /// Texto del título, o el folio (`12` o `#12`).
    pub query: String,
    /// En «Mi trabajo» el responsable llega por nombre, y hace de id.
    pub assignee: String,
    pub priority: String,
    /// El id de la etiqueta.
    pub tag: String,
    /// La clasificación de un reporte (`bug`, `ui`…).
    pub category: String,
    pub area: String,
}

impl TaskFilter {
    pub fn is_filtering(&self) -> bool {
        [&self.query, &self.assignee, &self.priority, &self.tag, &self.category, &self.area].iter().any(|v| !v.trim().is_empty())
    }
}

/// How many choices narrow or widen «My work» from what it shows by default,
/// for the one filter button of a phone. The search is not counted: it is in view.
pub fn filters_set(lens: WorkLens, scoped: bool, include_closed: bool, filter: &TaskFilter) -> u32 {
    let picked = [&filter.assignee, &filter.priority, &filter.tag, &filter.category, &filter.area];
    u32::from(lens != WorkLens::default())
        + u32::from(scoped)
        + u32::from(include_closed)
        + picked.iter().filter(|value| !value.trim().is_empty()).count() as u32
}

/// Sin acentos y en minúsculas: «revision» encuentra «Revisión».
pub fn fold(text: &str) -> String {
    text.nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .collect::<String>()
        .to_lowercase()
}

// La prioridad guardada `medium` es la `normal` de la API de tareas. Se
// comparan por el mismo nombre, o una tarea que llegue con el guardado no
// saldría al filtrar por «media».
use crate::task::canonical_priority;

/// El número de un folio escrito como `12` o `#12`.
fn as_seq(query: &str) -> Option<i64> {
    let digits = query.strip_prefix('#').unwrap_or(query);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

pub fn matches_filter(task: &OpenTask, filter: &TaskFilter) -> bool {
    let query = filter.query.trim();
    if !query.is_empty() {
        // Un número es un folio, y se busca entero: «#1» no es «#12». Pero un
        // número también puede estar en el título («migrar a v2»), así que
        // cualquiera de las dos cosas vale.
        let by_seq = as_seq(query) == Some(task.seq);
        if !by_seq && !fold(&task.title).contains(&fold(query)) {
            return false;
        }
    }
    if !filter.assignee.is_empty() {
        let matches = match (filter.assignee.as_str(), task.assignee.as_deref()) {
            (NOBODY, assignee) => assignee.is_none(),
            (wanted, assignee) => assignee == Some(wanted),
        };
        if !matches {
            return false;
        }
    }
    if !filter.priority.is_empty() && canonical_priority(&task.priority) != filter.priority {
        return false;
    }
    if !filter.tag.is_empty() && !task.tags.iter().any(|tag| tag.id == filter.tag) {
        return false;
    }
    if !filter.category.is_empty() && task.category != filter.category {
        return false;
    }
    if !filter.area.is_empty() && task.area != filter.area {
        return false;
    }
    true
}

/// Las prioridades, de la peor a la mejor: el orden en que se ofrecen.
pub const PRIORITIES: [&str; 5] = ["urgent", "high", "normal", "low", "none"];

/// Una persona del desplegable: se filtra por `value` (su usuario, que es lo
/// que trae cada tarea) y se enseña `label` (su nombre).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct AssigneeOption {
    pub value: String,
    pub label: String,
}

/// Qué se puede elegir en cada desplegable de filtro. Una lista vacía es «no
/// ofrezcas ese desplegable».
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct FilterOptions {
    /// Las personas, por nombre y en orden alfabético.
    pub assignees: Vec<AssigneeOption>,
    /// Si alguna tarea no tiene responsable: entonces se ofrece «sin asignar».
    pub unassigned: bool,
    pub priorities: Vec<String>,
    /// Las etiquetas que alguna tarea lleva, por nombre. Con una basta: separa
    /// las que la llevan de las que no.
    pub tags: Vec<AssigneeOption>,
    pub categories: Vec<String>,
    pub areas: Vec<String>,
}

/// Los responsables son los miembros de la organización, no los de las tareas
/// que hay cargadas: quien no tiene ninguna visible también es alguien por
/// quien filtrar (y se ve que no tiene nada). Un responsable de una tarea que
/// ya no es miembro se añade con su usuario, para que su tarea no quede sin
/// forma de encontrarse. Las prioridades sí salen de las tareas.
///
/// Un desplegable se ofrece si hay algo que separar (dos valores o más), o si
/// ya tiene algo elegido: sin eso, un filtro puesto no tendría cómo quitarse
/// cuando las tareas cambian por debajo.
pub fn filter_options(tasks: &[OpenTask], members: &[OrgMember], filter: &TaskFilter) -> FilterOptions {
    let mut people: Vec<AssigneeOption> = Vec::new();
    for member in members {
        if member.username.is_empty() || people.iter().any(|known| known.value == member.username) {
            continue;
        }
        let label = member_face(member).0;
        people.push(AssigneeOption { value: member.username.clone(), label });
    }
    let mut unassigned = false;
    let mut priorities: Vec<&str> = Vec::new();
    let mut tags: Vec<AssigneeOption> = Vec::new();
    let mut categories: Vec<String> = Vec::new();
    let mut areas: Vec<String> = Vec::new();
    for task in tasks {
        for tag in &task.tags {
            if !tags.iter().any(|known| known.value == tag.id) {
                tags.push(AssigneeOption { value: tag.id.clone(), label: tag.name.clone() });
            }
        }
        if !task.category.is_empty() && !categories.contains(&task.category) {
            categories.push(task.category.clone());
        }
        if !task.area.is_empty() && !areas.contains(&task.area) {
            areas.push(task.area.clone());
        }
        match task.assignee.as_deref() {
            Some(name) if !people.iter().any(|known| known.value == name) => {
                people.push(AssigneeOption { value: name.to_string(), label: name.to_string() })
            }
            Some(_) => {}
            None => unassigned = true,
        }
        let priority = canonical_priority(&task.priority);
        if !priorities.contains(&priority) {
            priorities.push(priority);
        }
    }
    people.sort_by_key(|person| fold(&person.label));
    tags.sort_by_key(|tag| fold(&tag.label));
    categories.sort();
    areas.sort();
    // Lo elegido se ofrece siempre: sin eso, el desplegable desaparecería con
    // el filtro puesto y no habría cómo quitarlo.
    if !filter.tag.is_empty() && !tags.iter().any(|known| known.value == filter.tag) {
        tags.push(AssigneeOption { value: filter.tag.clone(), label: filter.tag.clone() });
    }
    if !filter.category.is_empty() && !categories.contains(&filter.category) {
        categories.push(filter.category.clone());
    }
    if !filter.area.is_empty() && !areas.contains(&filter.area) {
        areas.push(filter.area.clone());
    }
    let offer = |count: usize, chosen: &str| count >= 2 || !chosen.is_empty();
    FilterOptions {
        assignees: if offer(people.len() + usize::from(unassigned), &filter.assignee) { people } else { Vec::new() },
        unassigned,
        priorities: if offer(priorities.len(), &filter.priority) {
            PRIORITIES.iter().filter(|known| priorities.contains(known)).map(|known| known.to_string()).collect()
        } else {
            Vec::new()
        },
        tags,
        categories,
        areas,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(seq: i64, title: &str, priority: &str, assignee: Option<&str>) -> OpenTask {
        serde_json::from_value(serde_json::json!({
            "id": format!("t{seq}"), "seq": seq, "title": title, "priority": priority,
            "status": "open", "statusName": "Open", "statusKind": "open",
            "listId": "l1", "listName": "L", "spaceId": "s1", "spaceName": "S",
            "updatedAt": "2026-11-14T00:00:00Z", "assignee": assignee,
        }))
        .unwrap()
    }

    fn query(text: &str) -> TaskFilter {
        TaskFilter { query: text.into(), ..TaskFilter::default() }
    }

    /// Rotura que atrapa: comparar con acentos o con mayúsculas.
    #[test]
    fn a_search_ignores_accents_and_case() {
        let review = task(3, "Revisión del Diseño", "none", None);
        assert!(matches_filter(&review, &query("revision")));
        assert!(matches_filter(&review, &query("DISEÑO")));
        assert!(!matches_filter(&review, &query("despliegue")));
    }

    /// Rotura que atrapa: buscar el folio como texto (`#1` encontraría el 12),
    /// o dejar de mirar el título cuando la búsqueda es un número.
    #[test]
    fn a_number_is_a_whole_folio_or_part_of_the_title() {
        let twelve = task(12, "Subir el backend", "none", None);
        assert!(matches_filter(&twelve, &query("#12")));
        assert!(matches_filter(&twelve, &query("12")));
        assert!(!matches_filter(&twelve, &query("#1")));
        assert!(matches_filter(&task(7, "Migrar a v2", "none", None), &query("2")));
    }

    /// Rotura que atrapa: comparar la prioridad guardada con la de la API sin
    /// pasarlas al mismo nombre.
    #[test]
    fn the_stored_medium_is_the_normal_that_is_asked_for() {
        let normal = TaskFilter { priority: "normal".into(), ..TaskFilter::default() };
        assert!(matches_filter(&task(1, "a", "medium", None), &normal));
        assert!(matches_filter(&task(1, "a", "normal", None), &normal));
        assert!(!matches_filter(&task(1, "a", "high", None), &normal));
    }

    /// Rotura que atrapa: tratar «sin asignar» como un nombre más.
    #[test]
    fn nobody_finds_what_has_no_one() {
        let nobody = TaskFilter { assignee: NOBODY.into(), ..TaskFilter::default() };
        assert!(matches_filter(&task(1, "a", "none", None), &nobody));
        assert!(!matches_filter(&task(1, "a", "none", Some("ana")), &nobody));
        let ana = TaskFilter { assignee: "ana".into(), ..TaskFilter::default() };
        assert!(matches_filter(&task(1, "a", "none", Some("ana")), &ana));
        assert!(!matches_filter(&task(1, "a", "none", Some("luis")), &ana));
    }

    fn member(username: &str, name: Option<&str>) -> OrgMember {
        OrgMember {
            user_id: format!("id-{username}"),
            username: username.into(),
            name: name.map(str::to_string),
            email: None,
            role: "member".into(),
            last_seen_at: None,
            setup_pending: false,
        }
    }

    fn labels(options: &FilterOptions) -> Vec<&str> {
        options.assignees.iter().map(|person| person.label.as_str()).collect()
    }

    /// Roturas que atrapa: sacar las personas de las tareas cargadas en vez de
    /// los miembros (Itzel, sin ninguna visible, no salía); enseñar el usuario
    /// y no el nombre; filtrar por el nombre y no por el usuario; desordenar.
    #[test]
    fn the_people_are_the_members_by_name_even_with_no_visible_task() {
        let members = [member("diegotsx", Some("Diego Torres")), member("itzel", Some("Itzel Mora")), member("ana", None)];
        let tasks = [task(1, "a", "low", Some("diegotsx")), task(2, "b", "low", None)];
        let options = filter_options(&tasks, &members, &TaskFilter::default());
        assert_eq!(labels(&options), ["ana", "Diego Torres", "Itzel Mora"]);
        let itzel = options.assignees.iter().find(|person| person.label == "Itzel Mora").unwrap();
        assert_eq!(itzel.value, "itzel", "se filtra por el usuario que trae la tarea");
        assert!(options.unassigned);
    }

    /// Roturas que atrapa: ofrecer a alguien dos veces (miembro y responsable
    /// de una tarea); perder el responsable de una tarea que ya no es miembro;
    /// enseñar el usuario provisional de quien no terminó el registro.
    #[test]
    fn a_member_is_offered_once_and_a_former_member_with_tasks_is_not_lost() {
        let pending = OrgMember { setup_pending: true, email: Some("dan@x.com".into()), ..member("pending-7f3a", None) };
        let members = [member("ana", Some("Ana")), member("ana", Some("Ana")), pending];
        let tasks = [task(1, "a", "low", Some("ana")), task(2, "b", "low", Some("gone"))];
        let options = filter_options(&tasks, &members, &TaskFilter::default());
        assert_eq!(labels(&options), ["Ana", "dan@x.com", "gone"]);
    }

    /// Rotura que atrapa: quedarse con los miembros de la organización
    /// anterior al cambiar de organización.
    #[test]
    fn another_organization_has_other_people() {
        let tcg = [member("ana", Some("Ana")), member("itzel", Some("Itzel"))];
        let dwit = [member("luis", Some("Luis")), member("rosa", Some("Rosa"))];
        assert_eq!(labels(&filter_options(&[], &tcg, &TaskFilter::default())), ["Ana", "Itzel"]);
        assert_eq!(labels(&filter_options(&[], &dwit, &TaskFilter::default())), ["Luis", "Rosa"]);
    }

    /// Roturas que atrapa: desordenar las prioridades; olvidar «sin asignar»;
    /// ofrecer la prioridad guardada `medium` aparte de `normal`.
    #[test]
    fn the_priorities_are_what_the_tasks_have() {
        let tasks = [
            task(1, "a", "low", Some("Luis")),
            task(2, "b", "urgent", Some("ana")),
            task(3, "c", "medium", Some("Luis")),
            task(4, "d", "normal", None),
        ];
        let options = filter_options(&tasks, &[], &TaskFilter::default());
        assert!(options.unassigned);
        assert_eq!(options.priorities, ["urgent", "normal", "low"]);

        let assigned = filter_options(&tasks[..3], &[], &TaskFilter::default());
        assert!(!assigned.unassigned);

        // La guardada y la de la API son la misma prioridad: no separan nada.
        let one = filter_options(&tasks[2..], &[], &TaskFilter::default());
        assert!(one.priorities.is_empty(), "ofrece {:?}", one.priorities);
    }

    /// Roturas que atrapa: un desplegable con una sola opción, que no separa
    /// nada; y un filtro ya puesto que se queda sin desplegable para quitarlo.
    #[test]
    fn a_picker_is_offered_when_it_separates_or_is_already_set() {
        let same = [task(1, "a", "high", Some("ana")), task(2, "b", "high", Some("ana"))];
        let nothing = filter_options(&same, &[], &TaskFilter::default());
        assert!(nothing.assignees.is_empty() && nothing.priorities.is_empty());

        // Cada desplegable mira lo suyo: elegir persona no ofrece prioridades.
        let person = filter_options(&same, &[], &TaskFilter { assignee: "ana".into(), ..TaskFilter::default() });
        assert_eq!(labels(&person), ["ana"]);
        assert!(person.priorities.is_empty());
        let priority = filter_options(&same, &[], &TaskFilter { priority: "high".into(), ..TaskFilter::default() });
        assert_eq!(priority.priorities, ["high"]);
        assert!(priority.assignees.is_empty());

        // Una persona y tareas sin nadie ya son dos cosas que separar.
        let mixed = [task(1, "a", "high", Some("ana")), task(2, "b", "high", None)];
        assert_eq!(labels(&filter_options(&mixed, &[], &TaskFilter::default())), ["ana"]);
    }

    /// Breaks it catches: a choice the button does not count (lens, scope,
    /// finished work or any of the five picks), or counting the search box.
    #[test]
    fn every_choice_off_the_default_is_counted_once() {
        let none = TaskFilter::default();
        assert_eq!(filters_set(WorkLens::Assigned, false, false, &none), 0);
        assert_eq!(filters_set(WorkLens::Assigned, false, false, &query("x")), 0);
        assert_eq!(filters_set(WorkLens::All, false, false, &none), 1);
        assert_eq!(filters_set(WorkLens::Assigned, true, false, &none), 1);
        assert_eq!(filters_set(WorkLens::Assigned, false, true, &none), 1);
        let picks = TaskFilter {
            query: "x".into(),
            assignee: "ana".into(),
            priority: "low".into(),
            tag: "g".into(),
            category: "bug".into(),
            area: "a".into(),
        };
        assert_eq!(filters_set(WorkLens::Created, true, true, &picks), 8);
    }

    /// Rotura que atrapa: dar por puesto un filtro de espacios.
    #[test]
    fn an_empty_filter_is_not_filtering() {
        assert!(!TaskFilter::default().is_filtering());
        assert!(!query("   ").is_filtering());
        assert!(query("x").is_filtering());
    }
    fn classified(seq: i64, tag: Option<(&str, &str)>, category: &str, area: &str) -> OpenTask {
        let mut task = task(seq, "t", "low", None);
        task.tags = tag.map(|(id, name)| crate::task::TaskTag { id: id.into(), name: name.into(), ..Default::default() }).into_iter().collect();
        task.category = category.into();
        task.area = area.into();
        task
    }

    /// Roturas que atrapa: filtrar la etiqueta por nombre y no por id; no
    /// mirar la clase o el área; que «quitar filtros» no cuente los nuevos.
    #[test]
    fn tag_kind_and_area_each_narrow_the_list() {
        let tagged = classified(1, Some(("g1", "Urgente")), "bug", "login");
        let plain = classified(2, None, "ui", "");
        let by_tag = TaskFilter { tag: "g1".into(), ..TaskFilter::default() };
        assert!(matches_filter(&tagged, &by_tag) && !matches_filter(&plain, &by_tag));
        let by_kind = TaskFilter { category: "bug".into(), ..TaskFilter::default() };
        assert!(matches_filter(&tagged, &by_kind) && !matches_filter(&plain, &by_kind));
        let by_area = TaskFilter { area: "login".into(), ..TaskFilter::default() };
        assert!(matches_filter(&tagged, &by_area) && !matches_filter(&plain, &by_area));
        assert!(by_tag.is_filtering() && by_kind.is_filtering() && by_area.is_filtering());
    }

    /// Roturas que atrapa: pedir dos valores para ofrecer etiqueta, clase o
    /// área (con uno basta, separa lo que la lleva de lo que no); ofrecer
    /// valores vacíos; perder lo elegido cuando ya no hay tareas con él.
    #[test]
    fn tag_kind_and_area_are_offered_with_one_value_and_a_chosen_one_stays() {
        let tasks = [classified(1, Some(("g1", "Urgente")), "bug", "login"), classified(2, None, "", "")];
        let options = filter_options(&tasks, &[], &TaskFilter::default());
        assert_eq!(options.tags, [AssigneeOption { value: "g1".into(), label: "Urgente".into() }]);
        assert_eq!((options.categories.as_slice(), options.areas.as_slice()), (&["bug".to_string()][..], &["login".to_string()][..]));
        let none = filter_options(&[classified(3, None, "", "")], &[], &TaskFilter::default());
        assert!(none.tags.is_empty() && none.categories.is_empty() && none.areas.is_empty());
        let kept = filter_options(&[], &[], &TaskFilter { category: "bug".into(), ..TaskFilter::default() });
        assert_eq!(kept.categories, ["bug"]);
    }
}
