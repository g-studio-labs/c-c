//! El tablero de una lista (`KanbanBoard.tsx`, `tasks.store.moveTask`): las
//! tarjetas de **una** lista, en el orden que les da el servidor, y soltar una
//! entre dos para reordenarla.
//!
//! «Mi trabajo» cruza listas y por eso no tiene rango; aquí sí. El rango no se
//! calcula: se mandan los vecinos (`afterId`, `beforeId`) y el servidor
//! decide, así que una soltada es una fila actualizada y no los hermanos
//! renumerados.

use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::json;

use crate::error::ApiError;
use crate::mywork::board::{can_drop, card};
use crate::mywork::{matches_filter, BoardColumn, BoardStatus, DropVerdict, MyWork, OpenTask, TaskFilter};
use crate::task::{TaskCard, TaskStatus};
use crate::texts::{text, Locale};

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct ListHead {
    pub id: String,
    pub name: String,
}

/// Lo que contesta `GET /api/v1/task-lists/{id}/board`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct ListBoardData {
    pub list: ListHead,
    #[serde(default)]
    pub statuses: Vec<TaskStatus>,
    #[serde(default)]
    pub tasks: Vec<TaskCard>,
}

/// Lo que se manda al soltar: la columna de destino y sus vecinos.
#[derive(Debug, Clone, PartialEq, Eq)]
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

    /// La columna de ese estado: por estado y no por clase, porque «Hecha» y
    /// «Cerrada» son las dos `done`.
    fn column_of(&self, status: BoardStatus) -> Option<&TaskStatus> {
        self.statuses.iter().find(|candidate| BoardStatus::of(&candidate.status) == Some(status))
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

    /// Las cuatro columnas con sus tarjetas **en el orden del servidor**. El
    /// camino de la tarjeta no se pinta: aquí todas son de la misma lista. Los
    /// filtros de la barra (etiqueta, clase, área…) aplican igual que en «Mi
    /// trabajo»: antes se pintaban y no hacían nada.
    pub fn columns(&self, filter: &TaskFilter, locale: Locale, today: NaiveDate) -> Vec<BoardColumn> {
        BoardStatus::ALL
            .into_iter()
            .map(|status| BoardColumn {
                status,
                title: text(locale, &format!("work:status.{}", status.key())),
                cards: self
                    .tasks
                    .iter()
                    .filter(|task| self.status_of(task).and_then(|column| BoardStatus::of(&column.status)) == Some(status))
                    .map(|task| self.as_task(task))
                    .filter(|task| matches_filter(task, filter))
                    .map(|task| {
                        let mut face = card(&task, locale, today);
                        face.path = String::new();
                        face
                    })
                    .collect(),
                asked: true,
                empty_hint: text(locale, "work:myWork.nothing"),
            })
            .collect()
    }

    /// Si esa tarjeta puede acabar en esa columna. Dentro de su columna
    /// siempre: reordenar no cambia de estado.
    pub fn verdict(&self, task_id: &str, column: BoardStatus) -> Option<DropVerdict> {
        let task = self.tasks.iter().find(|task| task.id == task_id)?;
        Some(can_drop(&self.as_task(task), column))
    }

    /// Soltar esa tarjeta en esa columna, justo antes de `before` (al final
    /// si es `None`). `None` si la tarjeta o la columna no existen, o si
    /// quedaría donde ya está.
    pub fn plan(&self, task_id: &str, column: BoardStatus, before: Option<&str>) -> Option<MovePlan> {
        let target = self.column_of(column)?;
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
}
