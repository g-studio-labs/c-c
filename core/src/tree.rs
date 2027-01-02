//! El árbol de espacios, carpetas y listas de una organización.
//!
//! Vino de `fetchTree` en `app/src/store/tasks.store.ts` y de los tipos de
//! `app/src/types/task.ts`. Crear, renombrar y borrar nodos vino de las
//! «tree mutations» del mismo store y de lo que ofrece cada menú en
//! `app/src/components/tree/SpacesNavigator.tsx`.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::nav::NodeKind;
use crate::texts::{error_phrase, text, text_count, text_with, Locale};
use crate::{AskError, Core};

/// Una lista de tareas, con sus cuentas. Espejo de `domain.ListSummary`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct ListSummary {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub open_count: i64,
    /// Si la lista es el canal de un cliente, cuál: lo ve alguien de fuera.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(default)]
    pub task_count: i64,
}

/// Una carpeta: listas y más carpetas. Espejo de `domain.FolderTree`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct FolderTree {
    pub id: String,
    pub name: String,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub folders: Vec<FolderTree>,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub lists: Vec<ListSummary>,
}

/// Quién está en un espacio. Espejo de `domain.SpacePerson`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct SpacePerson {
    pub user_id: String,
    /// Para buscar, mencionar e identificar.
    pub username: String,
    /// Para enseñar. Puede faltar: quien pinte cae al usuario.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Un espacio entero. Espejo de `domain.SpaceTree`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct SpaceTree {
    pub id: String,
    /// La clave con la que se nombran sus tareas (`command-and-control`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub org_id: String,
    pub name: String,
    #[serde(default)]
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    /// `general` es la sala general de la organización: un canal, sin tareas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub folders: Vec<FolderTree>,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub lists: Vec<ListSummary>,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub people: Vec<SpacePerson>,
}

impl SpaceTree {
    /// La sala general no sale en el árbol: es un canal, no tiene tareas.
    pub fn is_general(&self) -> bool {
        self.kind.as_deref() == Some("general")
    }
}

/// Lo que se sabe del documento de un nodo sin cargarlo. Espejo de
/// `domain.DocMark`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct DocMark {
    /// Si hay algo escrito. Una portada vacía con páginas debajo **está**
    /// escrita: lo decide el servidor.
    #[serde(default)]
    pub written: bool,
    /// La línea que el documento fija sobre el tablero de su lista.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_line: Option<String>,
    /// Lleva demasiado sin que nadie lo confirme.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maintainer_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maintainer_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewed_at: Option<String>,
    /// Si alguien pidió cambios y no se ha vuelto a pedir revisión.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes_requested: Option<crate::doc_header::DocChangesRequested>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<i64>,
}

/// Una carpeta del árbol, cuelgue de donde cuelgue.
pub fn find_folder<'a>(spaces: &'a [SpaceTree], folder_id: &str) -> Option<&'a FolderTree> {
    fn within<'a>(folders: &'a [FolderTree], folder_id: &str) -> Option<&'a FolderTree> {
        folders.iter().find_map(|folder| {
            if folder.id == folder_id {
                return Some(folder);
            }
            within(&folder.folders, folder_id)
        })
    }
    spaces.iter().find_map(|space| within(&space.folders, folder_id))
}

/// Una lista del árbol, cuelgue de donde cuelgue.
pub fn find_list<'a>(spaces: &'a [SpaceTree], list_id: &str) -> Option<&'a ListSummary> {
    fn within<'a>(folders: &'a [FolderTree], lists: &'a [ListSummary], id: &str) -> Option<&'a ListSummary> {
        lists.iter().find(|list| list.id == id).or_else(|| folders.iter().find_map(|folder| within(&folder.folders, &folder.lists, id)))
    }
    spaces.iter().find_map(|space| within(&space.folders, &space.lists, list_id))
}

/// Cómo se llama ahora un nodo de esa clase, esté donde esté del árbol.
/// `None` si ya no está.
///
/// Con la clase además del id: una lista y una carpeta son de tablas
/// distintas y nada impide que compartan id.
pub fn node_name(spaces: &[SpaceTree], kind: NodeKind, id: &str) -> Option<String> {
    match kind {
        NodeKind::Space => spaces.iter().find(|space| space.id == id).map(|space| space.name.clone()),
        NodeKind::Folder => find_folder(spaces, id).map(|folder| folder.name.clone()),
        NodeKind::List => find_list(spaces, id).map(|list| list.name.clone()),
    }
}

/// Las listas que cuelgan de una carpeta, también las de sus subcarpetas a
/// cualquier profundidad. `None` si la carpeta no está en el árbol, que no es
/// lo mismo que estar vacía.
///
/// Es lo que quiere decir «las tareas de una carpeta»: una tarea sabe su
/// lista y su espacio, no su carpeta.
pub fn folder_list_ids(spaces: &[SpaceTree], folder_id: &str) -> Option<HashSet<String>> {
    fn collect(folder: &FolderTree, out: &mut HashSet<String>) {
        out.extend(folder.lists.iter().map(|list| list.id.clone()));
        for inner in &folder.folders {
            collect(inner, out);
        }
    }
    let folder = find_folder(spaces, folder_id)?;
    let mut ids = HashSet::new();
    collect(folder, &mut ids);
    Some(ids)
}

// ── Crear, renombrar y borrar nodos ─────────────────────────────────────

/// Lo que el menú de una fila («···») puede ofrecer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum NodeAction {
    OpenDocs,
    NewFolder,
    NewList,
    Rename,
    /// Sólo un espacio: su color (`setSpaceColor`) y su clave (`setSpaceKey`).
    Color,
    Key,
    MoveUp,
    MoveDown,
    /// Ordenar A–Z lo que cuelga del nodo.
    Sort,
    Duplicate,
    /// Pasarlo a otro espacio; la pantalla ofrece cuáles (`space_choices`).
    MoveToSpace,
    /// El canal del cliente: en un espacio, abrirlo y sus reglas; en una
    /// lista, de quién es y qué cae en ella (`ChannelDialog.tsx`).
    Channel,
    Delete,
}

/// Si ese papel puede cambiar el árbol: `admin` y `member`, y un
/// superadmin en cualquier organización. Un `viewer` mira.
///
/// Espejo de `OrgRole.CanWrite` (`backend/internal/core/domain/
/// organization.go`) y de `authorizeOrg` (`backend/internal/adapters/handler/
/// task.go`), que es por donde pasan todas las rutas de aquí abajo. El
/// servidor lo vuelve a decir (403 `viewer-read-only`); esto es para no
/// ofrecer lo que va a rechazar.
pub fn can_edit_tree(role: &str, superadmin: bool) -> bool {
    superadmin || matches!(role, "admin" | "member")
}

/// Qué ofrece el menú de un nodo, en su orden, a quien lo abre.
///
/// La documentación, a cualquiera. Lo demás, a quien puede cambiar el árbol:
/// carpetas y listas nuevas dentro de un espacio o de una carpeta (una lista
/// guarda tareas, no nodos), renombrar y borrar. El orden es el de los menús
/// de `SpacesNavigator.tsx`, con borrar al final.
pub fn node_menu(kind: NodeKind, can_edit: bool) -> Vec<NodeAction> {
    let mut actions = vec![NodeAction::OpenDocs];
    if !can_edit {
        return actions;
    }
    if kind != NodeKind::List {
        actions.extend([NodeAction::NewFolder, NodeAction::NewList]);
    }
    actions.push(NodeAction::Rename);
    if kind == NodeKind::Space {
        actions.extend([NodeAction::Color, NodeAction::Key]);
    }
    // Una carpeta no lleva canal: las listas de dentro, sí.
    if kind != NodeKind::Folder {
        actions.push(NodeAction::Channel);
    }
    // El orden es el de los menús de `SpacesNavigator.tsx`. La lista se sube
    // y se baja aquí porque no hay arrastre.
    match kind {
        NodeKind::Space => actions.extend([NodeAction::MoveUp, NodeAction::MoveDown, NodeAction::Sort]),
        NodeKind::Folder => actions.extend([NodeAction::MoveUp, NodeAction::MoveDown, NodeAction::Duplicate, NodeAction::Sort, NodeAction::MoveToSpace]),
        NodeKind::List => actions.extend([NodeAction::MoveUp, NodeAction::MoveDown, NodeAction::MoveToSpace]),
    }
    actions.push(NodeAction::Delete);
    actions
}

/// A qué espacios se puede pasar una carpeta o una lista: a todos menos al
/// que ya está (no hace nada) y a la sala general (no acepta listas ni
/// carpetas, y el servidor lo rechazaría). Cruzar de espacio es deliberado:
/// puede cambiar qué cliente ve el trabajo.
pub fn space_choices(spaces: &[SpaceTree], kind: NodeKind, id: &str) -> Vec<(String, String)> {
    let current = space_of(spaces, kind, id).map(|space| space.id.as_str());
    spaces
        .iter()
        .filter(|space| !space.is_general() && Some(space.id.as_str()) != current)
        .map(|space| (space.id.clone(), space.name.clone()))
        .collect()
}

/// El cuerpo con el que se sube o se baja una lista un puesto entre sus
/// hermanas: de dónde cuelga, y delante o detrás de cuál va. `None` si ya
/// está en el borde (o no está): no hay nada que pedir.
pub fn list_step_body(spaces: &[SpaceTree], id: &str, up: bool) -> Option<serde_json::Value> {
    fn step(siblings: &[ListSummary], id: &str, up: bool) -> Option<serde_json::Value> {
        let at = siblings.iter().position(|list| list.id == id)?;
        let (key, other) = if up { ("beforeId", at.checked_sub(1)?) } else { ("afterId", at + 1) };
        let other = siblings.get(other)?;
        Some(serde_json::json!({ key: other.id }))
    }
    fn within(folders: &[FolderTree], id: &str, up: bool) -> Option<serde_json::Value> {
        folders.iter().find_map(|folder| {
            if folder.lists.iter().any(|list| list.id == id) {
                return step(&folder.lists, id, up).map(|mut body| {
                    body["folderId"] = serde_json::json!(folder.id);
                    body
                });
            }
            within(&folder.folders, id, up)
        })
    }
    for space in spaces {
        if space.lists.iter().any(|list| list.id == id) {
            return step(&space.lists, id, up).map(|mut body| {
                body["folderId"] = serde_json::Value::Null;
                body
            });
        }
        if let Some(body) = within(&space.folders, id, up) {
            return Some(body);
        }
    }
    None
}

/// Dónde cae un nodo soltado sobre otro: antes, después (hermanos) o dentro
/// (sólo una carpeta). Son las tres zonas de `Reorderable` en
/// `SpacesNavigator.tsx`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[serde(rename_all = "lowercase")]
pub enum DropWhere {
    Before,
    After,
    Inside,
}

/// Dónde cuelga un nodo: su espacio y su carpeta (`None` si cuelga del
/// espacio).
fn placement<'a>(spaces: &'a [SpaceTree], kind: NodeKind, id: &str) -> Option<(&'a str, Option<&'a str>)> {
    fn within<'a>(folders: &'a [FolderTree], parent: Option<&'a str>, kind: NodeKind, id: &str) -> Option<Option<&'a str>> {
        folders.iter().find_map(|folder| {
            if kind == NodeKind::Folder && folder.id == id {
                return Some(parent);
            }
            if kind == NodeKind::List && folder.lists.iter().any(|list| list.id == id) {
                return Some(Some(folder.id.as_str()));
            }
            within(&folder.folders, Some(folder.id.as_str()), kind, id)
        })
    }
    spaces.iter().find_map(|space| {
        if kind == NodeKind::List && space.lists.iter().any(|list| list.id == id) {
            return Some((space.id.as_str(), None));
        }
        within(&space.folders, None, kind, id).map(|parent| (space.id.as_str(), parent))
    })
}

/// El cuerpo del `POST …/move` al soltar un nodo sobre otro, o `None` si el
/// gesto no vale. No vale: arrastrar un espacio, soltar sobre un espacio,
/// sobre sí mismo o dentro de una lista, cruzar de espacio (para eso está
/// «Mover a otro espacio»: puede cambiar qué cliente ve el trabajo) ni meter
/// una carpeta en lo que cuelga de ella. En la web esto se queda mudo: la
/// zona roja ya lo dijo.
pub fn drop_body(spaces: &[SpaceTree], dragged: (NodeKind, &str), target: (NodeKind, &str), at: DropWhere) -> Option<serde_json::Value> {
    if dragged.0 == NodeKind::Space || target.0 == NodeKind::Space || dragged == target {
        return None;
    }
    if at == DropWhere::Inside && target.0 != NodeKind::Folder {
        return None;
    }
    let (dragged_space, _) = placement(spaces, dragged.0, dragged.1)?;
    let (target_space, target_parent) = placement(spaces, target.0, target.1)?;
    if dragged_space != target_space {
        return None;
    }
    if dragged.0 == NodeKind::Folder {
        let folder = find_folder(spaces, dragged.1)?;
        let mut below = HashSet::from([folder.id.as_str()]);
        fn collect<'a>(folder: &'a FolderTree, out: &mut HashSet<&'a str>) {
            for inner in &folder.folders {
                out.insert(inner.id.as_str());
                collect(inner, out);
            }
        }
        collect(folder, &mut below);
        if (target.0 == NodeKind::Folder && below.contains(target.1)) || target_parent.is_some_and(|parent| below.contains(parent)) {
            return None;
        }
    }
    let parent = if at == DropWhere::Inside { Some(target.1) } else { target_parent };
    let mut body = serde_json::json!({ "folderId": parent });
    match at {
        DropWhere::Before => body["beforeId"] = serde_json::json!(target.1),
        DropWhere::After => body["afterId"] = serde_json::json!(target.1),
        DropWhere::Inside => {}
    }
    Some(body)
}

/// Lo más largo que puede ser el nombre de un nodo, en caracteres: el
/// `max=120` de `CreateSpaceRequest`, `CreateFolderRequest`,
/// `CreateListRequest` y `RenameRequest` (`backend/internal/core/domain/
/// task.go`).
pub const MAX_NODE_NAME: usize = 120;

/// Por qué no se hizo un cambio en el árbol.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TreeEditError {
    /// El nombre está en blanco.
    #[error("empty-name")]
    EmptyName,
    #[error("name-too-long")]
    NameTooLong,
    /// La clave de un espacio no cumple las reglas del servidor.
    #[error("invalid-space-key")]
    InvalidKey,
    /// Quien lo pide sólo puede mirar en esta organización.
    #[error("viewer-read-only")]
    ReadOnly,
    /// No hay organización cargada en la que crear.
    #[error("no-organization")]
    NoOrganization,
    /// El nodo (o aquél en el que se iba a crear) ya no está en el árbol.
    #[error("node-gone")]
    NodeGone,
    /// La carpeta tiene carpetas dentro: ver `Tree::delete`.
    #[error("folder-has-folders")]
    FolderHasFolders,
    /// Lo que dijo el servidor, o que no contestó.
    #[error(transparent)]
    Api(#[from] ApiError),
}

/// Lo más largo que admite la clave de un espacio.
pub const MAX_SPACE_KEY: usize = 60;

/// Los colores que se ofrecen para un espacio: hex y la clave de su nombre
/// (`PALETTE` en `color-swatches.tsx`). Una paleta fija: un tono medio se ve
/// igual de bien en claro que en oscuro.
pub const SPACE_COLORS: [(&str, &str); 10] = [
    ("#3B82F6", "common:colors.blue"),
    ("#06B6D4", "common:colors.cyan"),
    ("#14B8A6", "common:colors.teal"),
    ("#22C55E", "common:colors.green"),
    ("#EAB308", "common:colors.yellow"),
    ("#F97316", "common:colors.orange"),
    ("#EF4444", "common:colors.red"),
    ("#EC4899", "common:colors.pink"),
    ("#8B5CF6", "common:colors.violet"),
    ("#64748B", "common:colors.slate"),
];

/// La clave tal como se va a mandar, con las reglas de `ValidSpaceKey`
/// (`backend/internal/core/domain/space_key.go`): palabras en minúsculas y
/// números, cada una empezando por letra, unidas por guiones. `cac` es el
/// prefijo de las referencias por número y no se da.
pub fn clean_space_key(raw: &str) -> Result<String, TreeEditError> {
    let key = raw.trim().to_lowercase();
    let word_ok = |word: &str| word.chars().next().is_some_and(|first| first.is_ascii_lowercase()) && word.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    if key.is_empty() || key.len() > MAX_SPACE_KEY || key == "cac" || !key.split('-').all(word_ok) {
        return Err(TreeEditError::InvalidKey);
    }
    Ok(key)
}

/// El nombre tal como se va a mandar: sin los espacios de los lados.
/// En blanco o demasiado largo no se manda.
pub fn clean_node_name(raw: &str) -> Result<String, TreeEditError> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(TreeEditError::EmptyName);
    }
    if name.chars().count() > MAX_NODE_NAME {
        return Err(TreeEditError::NameTooLong);
    }
    Ok(name.to_string())
}

/// Un fallo al cambiar el árbol, dicho para quien lo lee. `fallback_key` es
/// la frase para un error del servidor que el catálogo no conoce («No se
/// pudo borrar»).
pub fn tree_edit_phrase(locale: Locale, error: &TreeEditError, fallback_key: &str) -> String {
    match error {
        // El campo vacío se queda abierto y ya dice qué espera.
        TreeEditError::EmptyName => String::new(),
        TreeEditError::NameTooLong => text_with(locale, "work:tree.nameTooLong", &[("max", &MAX_NODE_NAME.to_string())]),
        TreeEditError::InvalidKey => text_with(locale, "work:tree.spaceKeyInvalid", &[("max", &MAX_SPACE_KEY.to_string())]),
        TreeEditError::ReadOnly => text(locale, "errors:viewer-read-only"),
        TreeEditError::NoOrganization => text(locale, "work:tree.pickOrg"),
        TreeEditError::NodeGone => text(locale, "work:tree.nodeGone"),
        TreeEditError::FolderHasFolders => text(locale, "work:tree.folderHasFolders"),
        TreeEditError::Api(error) => error_phrase(locale, error, Some(fallback_key)),
    }
}

/// El espacio del que cuelga un nodo (él mismo, si es un espacio).
fn space_of<'a>(spaces: &'a [SpaceTree], kind: NodeKind, id: &str) -> Option<&'a SpaceTree> {
    spaces.iter().find(|space| node_name(std::slice::from_ref(space), kind, id).is_some())
}

/// Cuántas carpetas, listas y tareas hay bajo unas carpetas y unas listas,
/// a cualquier profundidad.
fn contents(folders: &[FolderTree], lists: &[ListSummary]) -> (i64, i64, i64) {
    let mut total = (folders.len() as i64, lists.len() as i64, lists.iter().map(|list| list.task_count).sum::<i64>());
    for folder in folders {
        let inner = contents(&folder.folders, &folder.lists);
        total = (total.0 + inner.0, total.1 + inner.1, total.2 + inner.2);
    }
    total
}

/// Lo que se le pregunta a quien va a borrar un nodo.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct DeleteNotice {
    /// «¿Borrar la lista «Pendientes»?»: nombra el nodo.
    pub title: String,
    /// Qué se va con él, con sus cuentas. Si no se puede borrar, por qué.
    pub body: String,
    /// Lo que dice el botón que borra.
    pub confirm: String,
    /// `false`: no se puede borrar, y entonces no hay nada que confirmar.
    pub allowed: bool,
}

/// Qué preguntar antes de borrar ese nodo. `None` si ya no está en el árbol.
///
/// Los textos son los de `SpacesNavigator.tsx`, y además se dice **cuánto**
/// se va: «Borra sus carpetas, sus listas y todas las tareas de dentro» no
/// distingue un espacio de pruebas de uno con cuatrocientas tareas. Y si la
/// lista o el espacio lo ve un cliente, se dice.
///
/// Lo que hace el servidor con cada uno (`backend/internal/core/repository/
/// task.go`): un espacio se lleva carpetas, listas y tareas; una lista, sus
/// tareas y sus columnas; una carpeta no borra nada —sus listas suben al
/// espacio—, pero **no mira si tiene carpetas dentro**: se quedarían
/// apuntando a un padre que no existe, y el árbol se construye bajando desde
/// el espacio, así que dejarían de pintarse con todo lo suyo. Por eso una
/// carpeta con carpetas dentro no se deja borrar desde aquí.
pub fn delete_notice(spaces: &[SpaceTree], kind: NodeKind, id: &str, locale: Locale) -> Option<DeleteNotice> {
    let name = node_name(spaces, kind, id)?;
    let named = |key: &str| text_with(locale, key, &[("name", &name)]);
    let counted = |counts: [(&str, i64); 3]| {
        let said: Vec<String> = counts.into_iter().filter(|(_, count)| *count > 0).map(|(key, count)| text_count(locale, key, count)).collect();
        if said.is_empty() { text(locale, "work:tree.empty") } else { said.join(" · ") }
    };
    let (folders_key, lists_key, tasks_key) = ("common:count.folders", "common:count.lists", "common:count.tasks");
    Some(match kind {
        NodeKind::Space => {
            let space = spaces.iter().find(|space| space.id == id)?;
            let (folders, lists, tasks) = contents(&space.folders, &space.lists);
            let mut body = format!("{}\n{}", text(locale, "work:tree.deleteSpaceBody"), counted([(folders_key, folders), (lists_key, lists), (tasks_key, tasks)]));
            if space.project_id.is_some() {
                body = format!("{body}\n{}", text(locale, "work:tree.clientSeesSpace"));
            }
            DeleteNotice { title: named("work:tree.deleteSpaceTitle"), body, confirm: text(locale, "work:tree.deleteSpace"), allowed: true }
        }
        NodeKind::Folder => {
            let folder = find_folder(spaces, id)?;
            if !folder.folders.is_empty() {
                return Some(DeleteNotice {
                    title: named("work:tree.deleteFolderTitle"),
                    body: text(locale, "work:tree.folderHasFolders"),
                    confirm: text(locale, "work:tree.deleteFolder"),
                    allowed: false,
                });
            }
            let lists = folder.lists.len() as i64;
            let body = format!("{}\n{}", text(locale, "work:tree.deleteFolderBody"), counted([(folders_key, 0), (lists_key, lists), (tasks_key, 0)]));
            DeleteNotice { title: named("work:tree.deleteFolderTitle"), body, confirm: text(locale, "work:tree.deleteFolder"), allowed: true }
        }
        NodeKind::List => {
            let list = find_list(spaces, id)?;
            let mut body = text_count(locale, "common:count.deletesTasks", list.task_count);
            if list.project_id.is_some() {
                body = format!("{body}\n{}", text(locale, "work:tree.clientSeesList"));
            }
            DeleteNotice { title: named("work:tree.deleteListTitle"), body, confirm: text(locale, "work:tree.deleteList"), allowed: true }
        }
    })
}

/// Con qué clave nombra el servidor el documento de un nodo: `list:<id>`.
/// La línea que el documento de una lista fija sobre su tablero
/// (`PinnedLine.tsx`): sale de las marcas que el árbol ya trae, sin pedir el
/// documento. Una línea en blanco no se enseña.
pub fn list_pinned_line(marks: &HashMap<String, DocMark>, list_id: &str) -> Option<String> {
    let line = marks.get(&doc_key(NodeKind::List, list_id))?.pinned_line.as_deref()?.trim();
    (!line.is_empty()).then(|| line.to_string())
}

pub fn doc_key(kind: NodeKind, id: &str) -> String {
    let kind = match kind {
        NodeKind::Space => "space",
        NodeKind::Folder => "folder",
        NodeKind::List => "list",
    };
    format!("{kind}:{id}")
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct TreeState {
    /// Los espacios que se pintan: sin la sala general.
    pub spaces: Vec<SpaceTree>,
    /// De qué organización es lo cargado.
    pub org_id: Option<String>,
    pub loading: bool,
    pub error: Option<String>,
    /// Qué nodos tienen documento, por su clave (`doc_key`).
    #[serde(default)]
    pub doc_marks: HashMap<String, DocMark>,
    /// Lo que alguien abrió (`true`) o cerró (`false`) a mano en esta
    /// organización, por id de nodo. Lo demás sigue la regla de `tree_rows`.
    #[serde(default)]
    pub decided: HashMap<String, bool>,
    /// The organization's general room: a channel with no tasks, so it is not
    /// among `spaces`. For whoever lists the channels from the tree.
    #[serde(default)]
    pub general: Option<SpaceTree>,
    /// `error` whole: its code finds the phrase, its status says if it is the server.
    #[serde(default)]
    pub failure: Option<AskError>,
}

impl TreeState {
    /// La marca del documento de un nodo, si tiene algo escrito.
    pub fn written_doc(&self, kind: NodeKind, id: &str) -> Option<&DocMark> {
        self.doc_marks.get(&doc_key(kind, id)).filter(|mark| mark.written)
    }
}

/// How long the counts wait for the burst to end: tidying a board is one.
const RECOUNT_AFTER: Duration = Duration::from_millis(800);

/// El árbol de este core.
pub struct Tree {
    pub(crate) core: Core,
}

impl Core {
    pub fn tree(&self) -> Tree {
        Tree { core: self.seated() }
    }
}

impl Tree {
    pub fn state(&self) -> TreeState {
        self.core.own().tree.lock().expect("tree lock").clone()
    }

    /// El espacio del que cuelga un nodo (él mismo, si es un espacio).
    pub fn space_id_of(&self, kind: NodeKind, id: &str) -> Option<String> {
        space_of(&self.state().spaces, kind, id).map(|space| space.id.clone())
    }

    pub(crate) fn update(&self, change: impl FnOnce(&mut TreeState)) {
        let state = {
            let mut state = self.core.own().tree.lock().expect("tree lock");
            change(&mut state);
            state.clone()
        };
        self.core.tell(|to| to.tree_changed(state));
    }

    pub(crate) fn forget(&self) {
        self.update(|state| *state = TreeState::default());
    }

    pub async fn load(&self, org_id: &str) {
        let decided = self.decided_for(org_id);
        self.update(|state| {
            state.decided = decided;
            // Al cambiar de organización, el árbol de la anterior no se
            // enseña mientras llega el nuevo: sus listas no existen aquí, y
            // un clic en una acotaría «Mi trabajo» a algo de otra organización.
            if state.org_id.as_deref() != Some(org_id) {
                state.spaces = Vec::new();
                state.doc_marks = HashMap::new();
                state.general = None;
            }
            state.org_id = Some(org_id.to_string());
            state.loading = true;
            state.error = None;
            state.failure = None;
        });
        let path = format!("/api/v1/task-spaces/?orgId={org_id}");
        let answer = self.core.get::<Vec<SpaceTree>>(&path).await;
        // La respuesta de una organización que ya no es la que se mira no se
        // pinta. Hasta el 18-nov-2026 se pintaba: cambiar de organización
        // mientras llegaba el árbol de la anterior dejaba ese árbol bajo el
        // nombre de la nueva.
        let stale = self.state().org_id.as_deref() != Some(org_id);
        match answer {
            Ok(spaces) => {
                // Antes de quitar la sala general: no se pinta en el árbol,
                // pero es un canal y lo que tenga sin leer cuenta. Cada uno
                // lo apunta bajo su organización, así que llegar tarde no
                // estorba.
                self.core.counters().spaces_loaded(org_id, spaces.iter().map(|space| space.id.clone()).collect());
                self.core.comms().spaces_loaded(org_id, &spaces);
                if stale {
                    return;
                }
                let (general, spaces): (Vec<_>, Vec<_>) = spaces.into_iter().partition(SpaceTree::is_general);
                self.core.open_list().tree_arrived(&spaces);
                self.update(|state| {
                    state.general = general.into_iter().next();
                    state.spaces = spaces;
                    state.loading = false;
                });
                // El ámbito de «Mi trabajo» es un nodo de este árbol: con
                // uno nuevo hay que volver a mirar si sigue y cómo se llama.
                if self.core.my_work().tree_reloaded() && self.core.my_work().state().loaded_key.is_some() {
                    self.core.my_work().ensure_loaded(Some(org_id.to_string())).await;
                }
            }
            Err(_) if stale => {}
            Err(error) => self.update(|state| {
                state.error = Some(error.to_string());
                state.failure = Some((&error).into());
                state.loading = false;
            }),
        }
    }

    /// Something happened to a task, and every list carries its own counts:
    /// the tree is asked for again once the burst is over. Only if there is a
    /// tree to correct.
    pub(crate) fn recount_soon(&self) {
        let Some(org_id) = self.state().org_id else { return };
        let turn = self.core.own().tree_recounts.fetch_add(1, Ordering::SeqCst) + 1;
        let tree = self.core.tree();
        crate::rt::spawn(async move {
            crate::rt::sleep(RECOUNT_AFTER).await;
            let latest = tree.core.own().tree_recounts.load(Ordering::SeqCst) == turn;
            if latest && tree.state().org_id.as_deref() == Some(org_id.as_str()) {
                tree.load(&org_id).await;
            }
        });
    }

    /// Trae qué nodos tienen documento.
    ///
    /// La marca es un adorno: si falla, el árbol sigue como estaba y sin
    /// error a la vista. Y la respuesta de una organización que ya no es la
    /// que se mira no se pone.
    pub async fn load_doc_marks(&self, org_id: &str) {
        let path = format!("/api/v1/docs/?orgId={org_id}");
        let Ok(marks) = self.core.get::<HashMap<String, DocMark>>(&path).await else {
            return;
        };
        if self.state().org_id.as_deref() != Some(org_id) {
            return;
        }
        self.update(|state| state.doc_marks = marks);
    }

    // ── Crear, renombrar y borrar ───────────────────────────────────────

    /// Si quien está dentro puede cambiar el árbol de la organización que
    /// se mira.
    pub fn can_edit(&self) -> bool {
        let superadmin = self.core.session().is_some_and(|session| session.superadmin);
        let orgs = self.core.orgs().state();
        can_edit_tree(orgs.current().map(|org| org.role.as_str()).unwrap_or_default(), superadmin)
    }

    /// Lo que se le pregunta a quien va a borrar ese nodo, en ese idioma.
    pub fn delete_notice(&self, kind: NodeKind, id: &str, locale: Locale) -> Option<DeleteNotice> {
        delete_notice(&self.state().spaces, kind, id, locale)
    }

    /// La organización cargada, para quien puede cambiar su árbol.
    ///
    /// Where the organizations are not loaded here (the Tauri app) the role is
    /// not known, and the server is the one to say.
    pub(crate) fn editable_org(&self) -> Result<String, TreeEditError> {
        if !self.can_edit() && !self.core.orgs().state().orgs.is_empty() {
            return Err(TreeEditError::ReadOnly);
        }
        self.state().org_id.ok_or(TreeEditError::NoOrganization)
    }

    /// El árbol otra vez, tras un cambio: lo que el servidor guardó es lo
    /// que se pinta (el orden del nodo nuevo lo pone él). La documentación
    /// abierta de un nodo que ya no está se cierra: es de algo borrado. Y
    /// la de uno que cambió de nombre se vuelve a abrir, para que su
    /// cabecera no siga diciendo el de antes.
    pub(crate) async fn reload_after_edit(&self, org_id: &str) {
        self.load(org_id).await;
        let spaces = self.state().spaces;
        let docs = self.core.docs();
        let Some(target) = docs.state().target else { return };
        match node_name(&spaces, target.kind, &target.id) {
            None => docs.close_now(),
            Some(name) if name != target.name => docs.open(&target.id).await,
            Some(_) => {}
        }
    }

    /// Crea un espacio en la organización que se mira.
    ///
    /// `POST /api/v1/task-spaces/` con `{orgId, name}`, como `createSpace`
    /// en `tasks.store.ts`.
    pub async fn create_space(&self, name: &str) -> Result<(), TreeEditError> {
        let org_id = self.editable_org()?;
        let name = clean_node_name(name)?;
        let body = serde_json::json!({ "orgId": org_id, "name": name });
        self.core.call_ok("POST", "/api/v1/task-spaces/", Some(body)).await?;
        self.reload_after_edit(&org_id).await;
        Ok(())
    }

    /// Si se ofrece abrir la sala de toda la organización: sólo a quien la
    /// administra y sólo mientras no exista. Al resto un botón que va a
    /// contestar que no; con la sala ya abierta, uno que miente sobre lo que
    /// hace (`OpenGeneral` en `ChannelsSection.tsx`).
    pub fn can_open_general_room(&self) -> bool {
        let superadmin = self.core.session().is_some_and(|session| session.superadmin);
        let orgs = self.core.orgs().state();
        let manages = orgs.current().is_some_and(|org| crate::org_admin::can_manage_org(org, superadmin));
        // El árbol esconde la sala general; quien sabe si existe es la comunicación.
        let comms = self.core.comms().state();
        manages && self.state().org_id.is_some() && comms.org_id == self.state().org_id && !comms.channels.iter().any(|channel| channel.general)
    }

    /// Abre la sala general: `POST /api/v1/task-spaces/general` con `{orgId}`
    /// (`abrirSalaGeneral` en `tasks.store.ts`).
    pub async fn open_general_room(&self) -> Result<(), TreeEditError> {
        if !self.can_open_general_room() {
            return Err(TreeEditError::ReadOnly);
        }
        self.ask_for_general_room().await
    }

    /// The same without looking at whether it is offered: for a screen that
    /// knows its channels some other way. The server says no on its own.
    pub(crate) async fn ask_for_general_room(&self) -> Result<(), TreeEditError> {
        let org_id = self.editable_org()?;
        let body = serde_json::json!({ "orgId": org_id });
        self.core.call_ok("POST", "/api/v1/task-spaces/general", Some(body)).await?;
        self.reload_after_edit(&org_id).await;
        Ok(())
    }

    /// Crea una carpeta o una lista dentro de un espacio o de una carpeta.
    ///
    /// Las dos rutas cuelgan del **espacio**, también para lo que nace en
    /// una carpeta, que va en el cuerpo: `POST /api/v1/task-spaces/{id}/
    /// folders` con `{name, parentFolderId}` y `…/lists` con `{name,
    /// folderId}`, con `null` cuando cuelga del espacio (`createFolder` y
    /// `createList` en `tasks.store.ts`). Dentro de una lista no se crea
    /// nada, y un espacio no se crea dentro de otro. Contesta su id.
    pub async fn create_in(&self, parent: NodeKind, parent_id: &str, child: NodeKind, name: &str) -> Result<String, TreeEditError> {
        let org_id = self.editable_org()?;
        let name = clean_node_name(name)?;
        let spaces = self.state().spaces;
        let space = space_of(&spaces, parent, parent_id).ok_or(TreeEditError::NodeGone)?;
        let folder_id = match parent {
            NodeKind::Space => None,
            NodeKind::Folder => Some(parent_id),
            NodeKind::List => return Err(TreeEditError::NodeGone),
        };
        let (route, body) = match child {
            NodeKind::Folder => ("folders", serde_json::json!({ "name": name, "parentFolderId": folder_id })),
            NodeKind::List => ("lists", serde_json::json!({ "name": name, "folderId": folder_id })),
            NodeKind::Space => return Err(TreeEditError::NodeGone),
        };
        #[derive(Deserialize)]
        struct Created {
            #[serde(default)]
            id: String,
        }
        // The id is a courtesy: the node exists whether or not it comes.
        let reply = self.core.request("POST", &format!("/api/v1/task-spaces/{}/{route}", space.id), Some(body.to_string()), true).await?;
        let created = match crate::session::unwrap_data::<Created>(&reply) {
            Err(error) if reply.status >= 400 => return Err(error.into()),
            created => created.ok(),
        };
        self.reload_after_edit(&org_id).await;
        Ok(created.map(|created| created.id).unwrap_or_default())
    }

    /// Le cambia el nombre a un nodo. El mismo nombre que ya tiene no se
    /// manda.
    ///
    /// `PATCH /api/v1/task-{spaces,folders,lists}/{id}` con sólo `{name}`:
    /// lo que no se manda (el color, el canal, la clave) no se toca
    /// (`RenameRequest` en `backend/internal/core/domain/task.go`).
    pub async fn rename(&self, kind: NodeKind, id: &str, name: &str) -> Result<(), TreeEditError> {
        let org_id = self.editable_org()?;
        let name = clean_node_name(name)?;
        let current = node_name(&self.state().spaces, kind, id).ok_or(TreeEditError::NodeGone)?;
        if name == current {
            return Ok(());
        }
        self.core.call_ok("PATCH", &node_path(kind, id), Some(serde_json::json!({ "name": name }))).await?;
        self.reload_after_edit(&org_id).await;
        Ok(())
    }

    /// Le cambia el color a un espacio: `PATCH /api/v1/task-spaces/{id}` con
    /// `{name, color}`, que es lo que manda la web (el servidor pide el
    /// nombre). El mismo color no se manda.
    pub async fn set_space_color(&self, id: &str, color: &str) -> Result<(), TreeEditError> {
        let org_id = self.editable_org()?;
        let space = self.state().spaces.into_iter().find(|space| space.id == id).ok_or(TreeEditError::NodeGone)?;
        if !SPACE_COLORS.iter().any(|(hex, _)| *hex == color) || space.color.eq_ignore_ascii_case(color) {
            return Ok(());
        }
        self.core.call_ok("PATCH", &node_path(NodeKind::Space, id), Some(serde_json::json!({ "name": space.name, "color": color }))).await?;
        self.reload_after_edit(&org_id).await;
        Ok(())
    }

    /// Le cambia la clave a un espacio (el prefijo de sus refs): `PATCH` con
    /// `{name, key}`. La misma clave no se manda.
    pub async fn set_space_key(&self, id: &str, key: &str) -> Result<(), TreeEditError> {
        let org_id = self.editable_org()?;
        let key = clean_space_key(key)?;
        let space = self.state().spaces.into_iter().find(|space| space.id == id).ok_or(TreeEditError::NodeGone)?;
        if space.key.as_deref() == Some(key.as_str()) {
            return Ok(());
        }
        self.core.call_ok("PATCH", &node_path(NodeKind::Space, id), Some(serde_json::json!({ "name": space.name, "key": key }))).await?;
        self.reload_after_edit(&org_id).await;
        Ok(())
    }

    /// Borra un nodo. **Quien llama ya preguntó** (`delete_notice`).
    ///
    /// `DELETE /api/v1/task-{spaces,folders,lists}/{id}`. Una carpeta con
    /// carpetas dentro no se manda: el servidor la borraría dejando a las
    /// de dentro fuera del árbol (ver `delete_notice`). Tras borrar una
    /// lista o un espacio se vuelve a pedir «Mi trabajo»: sus tareas ya no
    /// existen.
    pub async fn delete(&self, kind: NodeKind, id: &str) -> Result<(), TreeEditError> {
        let org_id = self.editable_org()?;
        let spaces = self.state().spaces;
        node_name(&spaces, kind, id).ok_or(TreeEditError::NodeGone)?;
        if kind == NodeKind::Folder && find_folder(&spaces, id).is_some_and(|folder| !folder.folders.is_empty()) {
            return Err(TreeEditError::FolderHasFolders);
        }
        self.core.call_ok("DELETE", &node_path(kind, id), None).await?;
        self.reload_after_edit(&org_id).await;
        if kind != NodeKind::Folder && self.core.my_work().state().loaded_key.is_some() {
            self.core.my_work().load(Some(org_id)).await;
        }
        Ok(())
    }

    /// Sube o baja un nodo un puesto entre sus hermanos. Espacios y carpetas
    /// lo resuelve el servidor (`?dir=`, y en el borde no hace nada); una
    /// lista dice delante o detrás de cuál va, como al soltarla en la web.
    pub async fn step(&self, kind: NodeKind, id: &str, up: bool) -> Result<(), TreeEditError> {
        let org_id = self.editable_org()?;
        let spaces = self.state().spaces;
        node_name(&spaces, kind, id).ok_or(TreeEditError::NodeGone)?;
        match kind {
            NodeKind::List => {
                let Some(body) = list_step_body(&spaces, id, up) else { return Ok(()) };
                self.core.call_ok("POST", &format!("{}/move", node_path(kind, id)), Some(body)).await?;
            }
            _ => {
                let dir = if up { "up" } else { "down" };
                self.core.call_ok("POST", &format!("{}/move?dir={dir}", node_path(kind, id)), Some(serde_json::json!({}))).await?;
            }
        }
        self.reload_after_edit(&org_id).await;
        Ok(())
    }

    /// Suelta un nodo sobre otro (antes, después o dentro) con el mismo
    /// cuerpo que la web. Un gesto que no vale (`drop_body`) no pide nada.
    pub async fn drop_node(&self, kind: NodeKind, id: &str, target_kind: NodeKind, target_id: &str, at: DropWhere) -> Result<(), TreeEditError> {
        let org_id = self.editable_org()?;
        let Some(body) = drop_body(&self.state().spaces, (kind, id), (target_kind, target_id), at) else { return Ok(()) };
        self.core.call_ok("POST", &format!("{}/move", node_path(kind, id)), Some(body)).await?;
        self.reload_after_edit(&org_id).await;
        if kind != NodeKind::Folder && self.core.my_work().state().loaded_key.is_some() {
            self.core.my_work().load(Some(org_id)).await;
        }
        Ok(())
    }

    /// Ordena A–Z lo que cuelga de un espacio o de una carpeta: una sola
    /// petición, que decide el servidor, y no un movimiento por hijo.
    pub async fn sort_children(&self, kind: NodeKind, id: &str) -> Result<(), TreeEditError> {
        let org_id = self.editable_org()?;
        node_name(&self.state().spaces, kind, id).ok_or(TreeEditError::NodeGone)?;
        if kind == NodeKind::List {
            return Err(TreeEditError::NodeGone);
        }
        self.core.call_ok("POST", &format!("{}/sort", node_path(kind, id)), Some(serde_json::json!({}))).await?;
        self.reload_after_edit(&org_id).await;
        Ok(())
    }

    /// Duplica una carpeta, con «copy» detrás del nombre como en la web.
    pub async fn duplicate_folder(&self, id: &str) -> Result<(), TreeEditError> {
        let org_id = self.editable_org()?;
        let name = node_name(&self.state().spaces, NodeKind::Folder, id).ok_or(TreeEditError::NodeGone)?;
        let body = serde_json::json!({ "name": format!("{name} copy") });
        self.core.call_ok("POST", &format!("{}/duplicate", node_path(NodeKind::Folder, id)), Some(body)).await?;
        self.reload_after_edit(&org_id).await;
        Ok(())
    }

    /// Pasa una carpeta o una lista a otro espacio. A uno que no es de los
    /// que ofrece `space_choices` no se manda.
    pub async fn move_to_space(&self, kind: NodeKind, id: &str, space_id: &str) -> Result<(), TreeEditError> {
        let org_id = self.editable_org()?;
        let spaces = self.state().spaces;
        node_name(&spaces, kind, id).ok_or(TreeEditError::NodeGone)?;
        if kind == NodeKind::Space || !space_choices(&spaces, kind, id).iter().any(|(candidate, _)| candidate == space_id) {
            return Err(TreeEditError::NodeGone);
        }
        let body = serde_json::json!({ "spaceId": space_id });
        self.core.call_ok("POST", &format!("{}/move-to-space", node_path(kind, id)), Some(body)).await?;
        self.reload_after_edit(&org_id).await;
        if self.core.my_work().state().loaded_key.is_some() {
            self.core.my_work().load(Some(org_id)).await;
        }
        Ok(())
    }
}

/// La ruta de un nodo, por su clase.
pub(crate) fn node_path(kind: NodeKind, id: &str) -> String {
    let table = match kind {
        NodeKind::Space => "task-spaces",
        NodeKind::Folder => "task-folders",
        NodeKind::List => "task-lists",
    };
    format!("/api/v1/{table}/{id}")
}

#[cfg(test)]
mod pinned_line_tests {
    use super::*;

    /// La línea fija es la de la lista y no la de otro nodo con el mismo id.
    ///
    /// Roturas que atrapa: leer la marca de una carpeta o un espacio; enseñar
    /// una línea en blanco; no recortarla.
    #[test]
    fn a_list_shows_its_own_pinned_line_and_not_a_blank_one() {
        let mark = |line: &str| DocMark { pinned_line: Some(line.into()), ..DocMark::default() };
        let marks = HashMap::from([(doc_key(NodeKind::List, "l1"), mark("  Backend antes que app ")), (doc_key(NodeKind::Folder, "l2"), mark("de carpeta")), (doc_key(NodeKind::List, "l3"), mark("  "))]);
        assert_eq!(list_pinned_line(&marks, "l1").as_deref(), Some("Backend antes que app"));
        assert_eq!(list_pinned_line(&marks, "l2"), None);
        assert_eq!(list_pinned_line(&marks, "l3"), None);
        assert_eq!(list_pinned_line(&marks, "nope"), None);
    }
}
