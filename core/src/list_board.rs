//! El tablero de una lista (`KanbanBoard.tsx`, `tasks.store.moveTask`): las
//! tarjetas de **una** lista, en el orden que les da el servidor, y soltar una
//! entre dos para reordenarla.
//!
//! «Mi trabajo» cruza listas y por eso no tiene rango; aquí sí. El rango no se
//! calcula: se mandan los vecinos (`afterId`, `beforeId`) y el servidor
//! decide, así que una soltada es una fila actualizada y no los hermanos
//! renumerados.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::error::ApiError;
use crate::mywork::board::{assignee, can_drop, card, pr_state};
use crate::mywork::{matches_filter, BoardColumn, BoardPr, BoardStatus, BoardTag, DropVerdict, MyWork, OpenTask, TaskFilter};
use crate::task::{TaskCard, TaskStatus};
use crate::texts::{text, Locale};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub struct ListHead {
    pub id: String,
    pub name: String,
}

/// Lo que contesta `GET /api/v1/task-lists/{id}/board`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub struct ListBoardData {
    pub list: ListHead,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub statuses: Vec<TaskStatus>,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub tasks: Vec<TaskCard>,
}

/// Lo que se manda al soltar: la columna de destino y sus vecinos.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct MovePlan {
    pub task_id: String,
    pub status_id: String,
    pub after_id: Option<String>,
    pub before_id: Option<String>,
}

impl MovePlan {
    pub fn body(&self) -> serde_json::Value {
        let mut body = json!({ "statusId": self.status_id });
        if let Some(after) = &self.after_id {
            body["afterId"] = json!(after);
        }
        if let Some(before) = &self.before_id {
            body["beforeId"] = json!(before);
        }
        body
    }
}

impl ListBoardData {
    fn status_of(&self, card: &TaskCard) -> Option<&TaskStatus> {
        self.statuses.iter().find(|status| status.id == card.status_id)
    }

    /// La primera columna de ese estado: por estado y no por clase, porque
    /// «Hecha» y «Cerrada» son las dos `done`.
    fn column_of(&self, status: BoardStatus) -> Option<&TaskStatus> {
        self.statuses.iter().find(|candidate| BoardStatus::of(&candidate.status) == Some(status))
    }

    fn column(&self, id: &str) -> Option<&TaskStatus> {
        self.statuses.iter().find(|candidate| candidate.id == id)
    }

    /// La tarjeta como la entiende «Mi trabajo», para reusar su pintura y la
    /// máquina de estados que decide si cae en una columna.
    fn as_task(&self, card: &TaskCard) -> OpenTask {
        let status = self.status_of(card);
        OpenTask {
            id: card.id.clone(),
            seq: card.seq,
            title: card.title.clone(),
            priority: card.priority.clone(),
            due_at: card.due_at.clone(),
            due_day: None,
            status: status.map(|status| status.status.clone()).unwrap_or_default(),
            flow: Some(card.flow.clone()).filter(|flow| !flow.is_empty()),
            status_name: status.map(|status| status.name.clone()).unwrap_or_default(),
            status_kind: status.map(|status| status.kind.clone()).unwrap_or_default(),
            list_id: self.list.id.clone(),
            list_name: self.list.name.clone(),
            space_id: String::new(),
            space_name: String::new(),
            updated_at: card.updated_at.clone(),
            autonomy: String::new(),
            subtasks_done: card.subtask_done,
            subtasks_total: card.subtask_count,
            parent_seq: None,
            parent_title: None,
            assignee: card.assignees.first().map(|person| person.name.clone().filter(|name| !name.is_empty()).unwrap_or_else(|| person.username.clone())),
            folio: None,
            tags: card.tags.clone(),
            category: card.category.clone().unwrap_or_default(),
            area: card.area.clone().unwrap_or_default(),
        }
    }

    /// Las columnas **de la lista**, cada una con sus tarjetas en el orden del
    /// servidor. Una lista hecha por la API puede tener otros nombres y más
    /// de cuatro: no se pliegan a los estados, cada columna es la suya.
    /// El camino de la tarjeta no se pinta: aquí todas son de la misma lista.
    /// Los filtros de la barra (etiqueta, clase, área…) aplican igual que en
    /// «Mi trabajo»: antes se pintaban y no hacían nada.
    pub fn columns(&self, filter: &TaskFilter, locale: Locale, today: NaiveDate) -> Vec<BoardColumn> {
        let standard = self.is_standard();
        let make = |id: &str, name: Option<&str>, status: BoardStatus| BoardColumn {
            id: id.to_string(),
            key: if standard || id.is_empty() { status.key().to_string() } else { id.to_string() },
            status,
            title: match name {
                Some(name) if !standard => name.to_string(),
                _ => text(locale, &format!("work:status.{}", status.key())),
            },
            cards: self
                .tasks
                .iter()
                .filter(|task| if id.is_empty() { self.status_of(task).and_then(|column| BoardStatus::of(&column.status)) == Some(status) } else { task.status_id == id })
                .map(|task| (task, self.as_task(task)))
                .filter(|(_, task)| matches_filter(task, filter))
                .map(|(raw, task)| {
                    let mut face = card(&task, locale, today);
                    face.path = String::new();
                    face.tags = raw.tags.iter().map(|tag| BoardTag { name: tag.name.clone(), color: tag.color.clone() }).collect();
                    face.has_description = raw.has_description;
                    face.comment_count = raw.comment_count;
                    face.attachment_count = raw.attachment_count;
                    face.pr = raw.git.as_ref().filter(|git| git.prs > 0).map(|git| BoardPr { count: git.prs, state: pr_state(git.pr_badge.as_deref()).to_string() });
                    face.second_assignee = raw.assignees.get(1).map(|person| assignee(&shown(person)));
                    face
                })
                .collect(),
            asked: true,
            empty_hint: text(locale, "work:myWork.nothing"),
        };
        if self.statuses.is_empty() {
            return BoardStatus::ALL.into_iter().map(|status| make("", None, status)).collect();
        }
        self.statuses.iter().map(|column| make(&column.id, Some(&column.name), column_status(column))).collect()
    }

    /// Las cuatro de siempre, una por estado: sus nombres se dicen en el
    /// idioma de quien mira.
    fn is_standard(&self) -> bool {
        self.statuses.len() == BoardStatus::ALL.len()
            && BoardStatus::ALL.into_iter().all(|status| self.statuses.iter().filter(|column| BoardStatus::of(&column.status) == Some(status)).count() == 1)
    }

    /// Si esa tarjeta puede acabar en esa columna. Dentro de su columna
    /// siempre: reordenar no cambia de estado.
    pub fn verdict(&self, task_id: &str, column: BoardStatus) -> Option<DropVerdict> {
        let task = self.tasks.iter().find(|task| task.id == task_id)?;
        Some(can_drop(&self.as_task(task), column))
    }

    /// Lo mismo, preguntando por una columna de esta lista: dos columnas
    /// pueden compartir estado y una tarjeta sólo está «ya ahí» en la suya.
    pub fn verdict_in(&self, task_id: &str, column_id: &str) -> Option<DropVerdict> {
        let task = self.tasks.iter().find(|task| task.id == task_id)?;
        let target = self.column(column_id)?;
        if task.status_id == target.id {
            return Some(DropVerdict::Stay);
        }
        // Dos columnas del mismo estado: pasar de una a otra no cambia el
        // estado, y la máquina contestaría «ya está ahí».
        Some(match can_drop(&self.as_task(task), column_status(target)) {
            DropVerdict::Stay => DropVerdict::Move,
            other => other,
        })
    }

    /// Soltar esa tarjeta en esa columna, justo antes de `before` (al final
    /// si es `None`). `None` si la tarjeta o la columna no existen, o si
    /// quedaría donde ya está.
    pub fn plan(&self, task_id: &str, column: BoardStatus, before: Option<&str>) -> Option<MovePlan> {
        let target = self.column_of(column)?;
        self.plan_in(task_id, &target.id, before)
    }

    /// Lo mismo, a una columna de esta lista por su id.
    pub fn plan_in(&self, task_id: &str, column_id: &str, before: Option<&str>) -> Option<MovePlan> {
        let target = self.column(column_id)?;
        self.tasks.iter().find(|task| task.id == task_id)?;
        let neighbours: Vec<&str> = self
            .tasks
            .iter()
            .filter(|task| task.id != task_id && task.status_id == target.id)
            .map(|task| task.id.as_str())
            .collect();
        let at = match before {
            Some(before) if before == task_id => return None,
            Some(before) => neighbours.iter().position(|id| *id == before)?,
            None => neighbours.len(),
        };
        let plan = MovePlan {
            task_id: task_id.to_string(),
            status_id: target.id.clone(),
            after_id: at.checked_sub(1).map(|index| neighbours[index].to_string()),
            before_id: neighbours.get(at).map(|id| id.to_string()),
        };
        (self.moved(&plan).tasks != self.tasks).then_some(plan)
    }

    /// El tablero tal como quedará, para pintarlo antes de que conteste el
    /// servidor.
    pub fn moved(&self, plan: &MovePlan) -> ListBoardData {
        let mut next = self.clone();
        let Some(index) = next.tasks.iter().position(|task| task.id == plan.task_id) else { return next };
        let mut task = next.tasks.remove(index);
        task.status_id = plan.status_id.clone();
        let at = match (&plan.before_id, &plan.after_id) {
            (Some(before), _) => next.tasks.iter().position(|other| other.id == *before),
            (None, Some(after)) => next.tasks.iter().position(|other| other.id == *after).map(|found| found + 1),
            (None, None) => None,
        };
        next.tasks.insert(at.unwrap_or(next.tasks.len()), task);
        next
    }
}

/// El estado de una columna: el suyo, y si no se reconoce, el que dice su
/// clase (`open`, `active`, `done`). Una columna propia nunca queda sin
/// estado al que atenerse.
fn column_status(column: &TaskStatus) -> BoardStatus {
    BoardStatus::of(&column.status).unwrap_or(match column.kind.as_str() {
        "done" => BoardStatus::Done,
        "active" => BoardStatus::InProgress,
        _ => BoardStatus::Open,
    })
}

fn shown(person: &crate::task::UserSummary) -> String {
    person.name.clone().filter(|name| !name.is_empty()).unwrap_or_else(|| person.username.clone())
}

impl MyWork {
    pub async fn list_board(&self, list_id: &str) -> Result<ListBoardData, ApiError> {
        self.core.get(&format!("/api/v1/task-lists/{list_id}/board")).await
    }

    pub async fn move_in_list(&self, plan: &MovePlan) -> Result<(), ApiError> {
        self.core.call_ok("POST", &format!("/api/v1/tasks/{}/move", plan.task_id), Some(plan.body())).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(id: &str, state: &str) -> TaskStatus {
        TaskStatus { id: id.into(), name: id.into(), status: state.into(), ..Default::default() }
    }

    fn task(id: &str, status_id: &str) -> TaskCard {
        TaskCard { id: id.into(), title: id.into(), status_id: status_id.into(), flow: "internal".into(), ..Default::default() }
    }

    fn board() -> ListBoardData {
        ListBoardData {
            list: ListHead { id: "l".into(), name: "Lista".into() },
            statuses: vec![status("s-open", "pending"), status("s-doing", "in_progress"), status("s-done", "resolved"), status("s-closed", "closed")],
            tasks: vec![task("a", "s-open"), task("b", "s-open"), task("c", "s-open"), task("x", "s-doing")],
        }
    }

    /// Rotura que atrapa: el tablero de una lista que pinta los filtros de la
    /// barra y no los aplica.
    #[test]
    fn a_list_board_applies_the_bar_filters() {
        let mut data = board();
        data.tasks[0].category = Some("bug".into());
        data.tasks[3].category = Some("bug".into());
        let today = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        let filter = TaskFilter { category: "bug".into(), ..Default::default() };
        let shown: Vec<String> = data.columns(&filter, Locale::Es, today).into_iter().flat_map(|column| column.cards.into_iter().map(|card| card.id)).collect();
        assert_eq!(shown, vec!["a".to_string(), "x".to_string()]);
        let all = data.columns(&TaskFilter::default(), Locale::Es, today).iter().map(|column| column.cards.len()).sum::<usize>();
        assert_eq!(all, 4);
    }

    fn order(data: &ListBoardData) -> String {
        data.tasks.iter().map(|task| format!("{}@{}", task.id, task.status_id)).collect::<Vec<_>>().join(" ")
    }

    /// Roturas que atrapa: vecinos al revés (soltar «antes de» como «después
    /// de»); contar a la propia tarjeta como vecina de sí misma; mandar los
    /// dos vecinos cuando va al final o al principio; el orden del servidor
    /// perdido al pintar.
    #[test]
    fn dropping_between_two_cards_names_both_neighbours() {
        let data = board();
        let plan = data.plan("c", BoardStatus::Open, Some("b")).unwrap();
        assert_eq!((plan.after_id.as_deref(), plan.before_id.as_deref()), (Some("a"), Some("b")));
        let first = data.plan("c", BoardStatus::Open, Some("a")).unwrap();
        assert_eq!((first.after_id, first.before_id.as_deref()), (None, Some("a")));
        let last = data.plan("a", BoardStatus::Open, None).unwrap();
        assert_eq!((last.after_id.as_deref(), last.before_id), (Some("c"), None));
        assert_eq!(order(&data.moved(&plan)), "a@s-open c@s-open b@s-open x@s-doing");
    }

    /// Roturas que atrapa: una soltada que no mueve nada y aun así pide al
    /// servidor; soltar sobre sí misma; una columna que no existe en la lista.
    #[test]
    fn dropping_where_it_already_is_asks_nothing() {
        let data = board();
        assert_eq!(data.plan("a", BoardStatus::Open, Some("b")), None, "ya va antes de b");
        assert_eq!(data.plan("c", BoardStatus::Open, None), None, "ya es la última");
        assert_eq!(data.plan("b", BoardStatus::Open, Some("b")), None);
        let mut short = board();
        short.statuses.truncate(2);
        assert_eq!(short.plan("a", BoardStatus::Done, None), None);
    }

    /// Roturas que atrapa: la tarjeta que cambia de columna sin quedar en el
    /// sitio pedido; el cuerpo con vecinos vacíos (el servidor los toma por
    /// «arriba»); las tarjetas fuera de su columna al pintar.
    #[test]
    fn moving_to_another_column_lands_where_asked_and_sends_only_real_neighbours() {
        let data = board();
        let plan = data.plan("a", BoardStatus::InProgress, None).unwrap();
        assert_eq!(plan.body(), json!({ "statusId": "s-doing", "afterId": "x" }));
        let into_empty = data.plan("a", BoardStatus::Done, None).unwrap();
        assert_eq!(into_empty.body(), json!({ "statusId": "s-done" }));
        assert_eq!(order(&data.moved(&plan)), "b@s-open c@s-open x@s-doing a@s-doing");
        let today = NaiveDate::from_ymd_opt(2026, 12, 6).unwrap();
        let columns = data.moved(&plan).columns(&TaskFilter::default(), Locale::Es, today);
        let ids = |status: BoardStatus| columns.iter().find(|column| column.status == status).unwrap().cards.iter().map(|card| card.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(BoardStatus::Open), ["b", "c"]);
        assert_eq!(ids(BoardStatus::InProgress), ["x", "a"]);
        assert!(columns[0].cards[0].path.is_empty());
    }

    /// Roturas que atrapa: reordenar dentro de la columna tratado como cambio
    /// de estado (un «Stay» rechazado); el flujo del cliente que se salta
    /// «en curso».
    #[test]
    fn the_flow_of_each_card_decides_where_it_may_fall() {
        let mut data = board();
        data.tasks[0].flow = "client".into();
        assert_eq!(data.verdict("a", BoardStatus::Open), Some(DropVerdict::Stay));
        assert!(matches!(data.verdict("a", BoardStatus::Done), Some(DropVerdict::Refused { .. })));
        assert_eq!(data.verdict("b", BoardStatus::Done), Some(DropVerdict::Move));
    }

    fn custom_board() -> ListBoardData {
        let named = |id: &str, name: &str, state: &str, kind: &str| TaskStatus { id: id.into(), name: name.into(), status: state.into(), kind: kind.into(), ..Default::default() };
        ListBoardData {
            list: ListHead { id: "l".into(), name: "Lista".into() },
            statuses: vec![
                named("c-ideas", "Ideas", "pending", "open"),
                named("c-ready", "Listas para empezar", "pending", "open"),
                named("c-review", "En revisión", "in_progress", "active"),
                named("c-weird", "Rara", "", "done"),
                named("c-shipped", "Publicadas", "resolved", "done"),
            ],
            tasks: vec![task("a", "c-ideas"), task("b", "c-ready"), task("c", "c-weird")],
        }
    }

    /// Rotura que atrapa: plegar una lista con columnas propias a los cuatro
    /// estados (cinco columnas que salen como cuatro, con los nombres de
    /// fábrica y las tarjetas de dos columnas del mismo estado mezcladas).
    #[test]
    fn a_list_with_its_own_columns_keeps_them() {
        let data = custom_board();
        let today = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        let columns = data.columns(&TaskFilter::default(), Locale::Es, today);
        let titles: Vec<&str> = columns.iter().map(|column| column.title.as_str()).collect();
        assert_eq!(titles, ["Ideas", "Listas para empezar", "En revisión", "Rara", "Publicadas"]);
        let keys: std::collections::HashSet<&str> = columns.iter().map(|column| column.key.as_str()).collect();
        assert_eq!(keys.len(), 5, "dos columnas del mismo estado no comparten identificador");
        let ids = |column: usize| columns[column].cards.iter().map(|card| card.id.as_str()).collect::<Vec<_>>();
        assert_eq!((ids(0), ids(1), ids(2)), (vec!["a"], vec!["b"], vec![]));
        assert_eq!(columns[3].status, BoardStatus::Done, "sin estado conocido manda su clase");
        assert_eq!(ids(3), vec!["c"]);
    }

    /// Rotura que atrapa: tomar por «ya está ahí» lo que pasa entre dos
    /// columnas del mismo estado (la tarjeta no se podría mover), y mandar el
    /// movimiento a la primera columna de ese estado en vez de a la pedida.
    #[test]
    fn moving_between_two_columns_of_the_same_state_is_a_move() {
        let data = custom_board();
        assert_eq!(data.verdict_in("a", "c-ideas"), Some(DropVerdict::Stay));
        assert_eq!(data.verdict_in("a", "c-ready"), Some(DropVerdict::Move));
        let plan = data.plan_in("a", "c-ready", None).unwrap();
        assert_eq!(plan.body(), json!({ "statusId": "c-ready", "afterId": "b" }));
        assert_eq!(data.plan_in("a", "nope", None), None);
    }

    /// Rotura que atrapa: dejar la tarjeta de una lista sin lo que Tauri
    /// enseña (etiquetas, cuentas, descripción, PR) o con un segundo
    /// responsable que no es el segundo.
    #[test]
    fn a_list_card_carries_tags_counts_description_pr_and_second_assignee() {
        use crate::task::{GitSummary, TaskTag, UserSummary};
        let mut data = board();
        let person = |username: &str, name: Option<&str>| UserSummary { id: username.into(), username: username.into(), name: name.map(Into::into) };
        data.tasks[0].tags = vec![TaskTag { name: "urgente".into(), color: "#ff0000".into(), ..Default::default() }];
        data.tasks[0].has_description = true;
        data.tasks[0].comment_count = 3;
        data.tasks[0].attachment_count = 2;
        data.tasks[0].git = Some(GitSummary { prs: 2, pr_badge: Some("merged".into()), ..Default::default() });
        data.tasks[0].assignees = vec![person("ana", None), person("beto", Some("Beto Ruiz"))];
        let today = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        let columns = data.columns(&TaskFilter::default(), Locale::Es, today);
        let face = &columns[0].cards[0];
        assert_eq!(face.tags, vec![BoardTag { name: "urgente".into(), color: "#ff0000".into() }]);
        assert!(face.has_description);
        assert_eq!((face.comment_count, face.attachment_count), (3, 2));
        assert_eq!(face.pr, Some(BoardPr { count: 2, state: "merged".into() }));
        assert_eq!(face.assignee.as_ref().unwrap().name, "ana");
        assert_eq!(face.second_assignee.as_ref().unwrap().name, "Beto Ruiz");
        let bare = &columns[0].cards[1];
        assert_eq!((bare.pr.clone(), bare.second_assignee.clone(), bare.tags.len()), (None, None, 0));
        data.tasks[0].git = Some(GitSummary { prs: 0, ..Default::default() });
        assert_eq!(data.columns(&TaskFilter::default(), Locale::Es, today)[0].cards[0].pr, None, "sin PR no hay chip");
    }
}
