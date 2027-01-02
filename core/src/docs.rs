//! La documentación de un nodo, para leerla.
//!
//! Cuelga de un nodo del árbol (espacio, carpeta o lista) y tiene cuatro
//! pestañas fijas —la portada— más las páginas que cuelgan de ella (ver
//! `doc_pages`). Aquí se lee; escribirla es de `doc_edit`.
//!
//! Qué documento hay abierto es también lo que contesta «¿qué está mirando?»
//! a la regla del clic (`nav::tree_click`): con uno abierto se mira
//! documentación, y un clic en el árbol abre la de ese nodo.

use std::collections::HashMap;
use std::sync::atomic::Ordering;

use serde::{Deserialize, Serialize};

use crate::ApiError;
use crate::doc_edit::{DocEdit, DocEditWhat, DocLeave};
use crate::doc_header::DocInfo;
use crate::doc_links::{DocJump, DocLinkFailure};
use crate::doc_pages::{DocPageItem, DocPageView};
use crate::repo_docs::{RepoDoc, RepoDocsGroup};
use crate::rt::Instant;
use crate::task::DecisionRef;

use crate::mywork::day_and_month;
use crate::nav::{docs_reachable_from_scope, Looking, NodeKind, TreeClick};
use crate::texts::Locale;
use crate::tree_rows::find_node;
use crate::Core;

/// Las cuatro pestañas, en el orden en que se pintan. Ninguna se esconde por
/// estar vacía: que un proyecto no tenga runbook es un dato sobre el proyecto.
pub const DOC_TABS: [&str; 4] = ["overview", "runbook", "decisions", "links"];

/// Por dónde se empieza un documento vacío, en el orden de `TemplatePicker.tsx`.
pub const DOC_TEMPLATES: [&str; 4] = ["project", "service", "client", "integration"];

/// Una sección (un título) de una pestaña o de una página, con identidad
/// propia en el servidor: renombrarla o moverla no le cambia el id, así que
/// un enlace a ella, o una decisión que la sostiene, siguen llegando
/// (command-and-control-91). Espejo de `domain.DocSectionView`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct DocSection {
    pub id: String,
    #[serde(default)]
    pub heading: String,
    #[serde(default)]
    pub level: u8,
    /// Su puesto entre los títulos de la pestaña o la página.
    #[serde(default)]
    pub index: u32,
    /// Las decisiones vigentes que la sostienen: por qué dice lo que dice.
    #[serde(default, deserialize_with = "crate::doc_pages::or_empty", skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<DecisionRef>,
}

/// Una pestaña del documento. Espejo de `domain.DocTab`, con lo que se lee.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct DocTab {
    pub key: String,
    /// Markdown.
    #[serde(default)]
    pub body: String,
    /// De qué versión es lo que se lee: quien guarda lo devuelve
    /// (`baseHash`), y si el servidor ya tiene otra, no se pisa.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_by_name: Option<String>,
    /// Sus títulos, con el id que les da el servidor.
    #[serde(default, deserialize_with = "crate::doc_pages::or_empty", skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<DocSection>,
}

/// Una entrada del registro de decisiones. Espejo de `domain.Decision`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct DocDecision {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_name: Option<String>,
    pub decided_at: String,
    /// `task`, `message` o `doc`: de dónde salió.
    #[serde(default)]
    pub origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_task_id: Option<String>,
    /// El título de la tarea de la que salió, o el canal si fue un mensaje.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_title: Option<String>,
    /// Por dónde entró: `mcp` es un agente que la transcribió.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// La decisión que dejó a ésta sin efecto.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superseded_by_id: Option<String>,
    /// La decisión a la que ésta deja sin efecto.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supersedes_id: Option<String>,
    /// A qué se aplica; `None` es un backend que no lo manda (no se ofrece enlazar).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub links: Option<Vec<DecisionLinkRow>>,
}

/// Una tarea o sección a la que se aplica una decisión (`DecisionLink` en web).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct DecisionLinkRow {
    pub id: String,
    /// `task` o `section`.
    #[serde(default)]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    #[serde(default)]
    pub section_removed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_id: Option<String>,
    #[serde(default)]
    pub added_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
}

impl DecisionLinkRow {
    /// Cómo se lee: «ref título» una tarea; el título de la sección, y si ya no está, dicho.
    pub fn label(&self, locale: Locale) -> String {
        if self.kind == "task" {
            return [self.task_ref.as_deref(), self.task_title.as_deref()].into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
        }
        let heading = self.heading.clone().unwrap_or_default();
        if self.section_removed {
            crate::texts::text_with(locale, "work:decisions.sectionGone", &[("what", &heading)])
        } else {
            heading
        }
    }
}

/// De dónde salió una decisión, ya dicho (`Procedencia` en `DecisionList.tsx`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionOrigin {
    pub text: String,
    /// Si lleva el icono de tarea.
    pub from_task: bool,
    /// Si salió de un mensaje, que lleva el suyo (`#`).
    pub from_message: bool,
    /// A dónde lleva al pulsarlo: sólo una tarea con id se abre.
    pub link: Option<String>,
}

impl DocDecision {
    /// De dónde salió, dicho. Una tarea se pulsa; un mensaje dice su canal;
    /// y «escrita aquí» también es una procedencia: dice que no salió de
    /// ninguna discusión previa.
    pub fn origin(&self, locale: Locale) -> DecisionOrigin {
        let title = self.origin_title.as_deref().map(str::trim).filter(|title| !title.is_empty());
        let task_id = self.origin_task_id.as_deref().filter(|id| !id.is_empty());
        match (self.origin.as_str(), task_id) {
            ("task", Some(id)) => DecisionOrigin {
                text: crate::texts::text_with(locale, "work:decisions.fromTask", &[("what", title.unwrap_or(id))]),
                from_task: true,
                from_message: false,
                link: Some(format!("/tasks?task={id}")),
            },
            ("message", _) => DecisionOrigin {
                text: match title {
                    Some(place) => crate::texts::text_with(locale, "work:decisions.fromMessage", &[("where", place)]),
                    None => crate::texts::text(locale, "work:decisions.fromMessageUntitled"),
                },
                from_task: false,
                from_message: true,
                link: None,
            },
            _ => DecisionOrigin { text: crate::texts::text(locale, "work:decisions.writtenHere"), from_task: false, from_message: false, link: None },
        }
    }

    /// Si la transcribió un agente: el registro no se borra, y quien lo lea
    /// dentro de un año tiene que poder distinguirlo.
    pub fn via_agent(&self) -> bool {
        self.via.as_deref() == Some("mcp")
    }

    pub fn is_superseded(&self) -> bool {
        self.superseded_by_id.is_some()
    }

    /// Cuándo se decidió, dicho: «30 sept 2026». Es un instante, así que el
    /// día es el de quien lo lee.
    pub fn decided_on(&self, locale: Locale) -> String {
        let Ok(at) = chrono::DateTime::parse_from_rfc3339(&self.decided_at) else { return String::new() };
        let day = at.with_timezone(&chrono::Local).date_naive();
        format!("{} {}", day_and_month(locale, day), chrono::Datelike::year(&day))
    }
}

/// El sobre con que el servidor contesta `GET /api/v1/docs/{kind}/{id}`. Un
/// nodo sin documento contesta igual, con las listas vacías.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct DocAnswer {
    /// El documento en sí; `null` si en el nodo no hay nada escrito.
    #[serde(default)]
    doc: Option<DocInfo>,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    tabs: Vec<DocTab>,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    decisions: Vec<DocDecision>,
}

/// De qué nodo es el documento abierto.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct DocTarget {
    pub kind: NodeKind,
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct DocsState {
    /// `None` es «no se mira documentación».
    pub target: Option<DocTarget>,
    /// El documento en sí —quién responde de él, cuándo se revisó—, si ya
    /// existe (ver `doc_header`).
    pub info: Option<DocInfo>,
    /// La pestaña que se lee, por su clave (`DOC_TABS`).
    pub tab: String,
    pub loading: bool,
    pub error: Option<String>,
    pub tabs: Vec<DocTab>,
    pub decisions: Vec<DocDecision>,
    /// Las páginas del documento, en el orden del servidor (por rango).
    pub pages: Vec<DocPageItem>,
    /// Por qué no llegó el árbol de páginas, si no llegó.
    pub pages_error: Option<String>,
    /// Si la hoja «Páginas» está abierta.
    pub pages_shown: bool,
    /// La página que se lee; `None` es la portada.
    pub page_id: Option<String>,
    pub page: Option<DocPageView>,
    pub page_loading: bool,
    pub page_error: Option<String>,
    /// Las ramas del árbol de páginas plegadas o desplegadas a mano.
    pub page_folds: HashMap<String, bool>,
    /// Si quien mira puede escribir en este documento: ver `Docs::open`.
    pub can_edit: bool,
    /// Lo que se está escribiendo, si se escribe algo (ver `doc_edit`).
    pub edit: Option<DocEdit>,
    /// A qué parte de lo que se lee hay que saltar cuando esté pintado: lo
    /// pidió un enlace (ver `doc_links`).
    pub jump: Option<DocJump>,
    /// El último enlace que no se pudo abrir, hasta que se quite el aviso.
    pub link_failed: Option<DocLinkFailure>,
    /// Si se está en el módulo Documentación (su panel y su tabla), y no
    /// leyendo la documentación de un nodo desde Trabajo. Abrir o cerrar un
    /// documento no lo cambia: es de dónde se está, no de qué se lee.
    pub in_module: bool,
    /// Los nodos del árbol de Documentación plegados o desplegados a mano,
    /// por su clave (`doc_key`). Tampoco cambian al abrir otro documento,
    /// salvo su camino (`docs_panel::reveal`).
    pub node_folds: HashMap<String, bool>,
    /// Las páginas de otros documentos, pedidas al desplegar su nodo en el
    /// árbol, por la clave del nodo.
    pub peeked: HashMap<String, Vec<DocPageItem>>,
    /// Los `.md` de los repos de cada espacio, por el id del espacio,
    /// pedidos al desplegarlo (ver `repo_docs`).
    pub repo_docs: HashMap<String, Vec<RepoDocsGroup>>,
    /// Los repos y carpetas plegados o desplegados a mano.
    pub repo_folds: HashMap<String, bool>,
    /// El `.md` de repo que se lee, desde que se pide.
    pub repo_target: Option<String>,
    pub repo_open: Option<RepoDoc>,
    /// Ya no está en el repo, o se apagaron sus docs.
    pub repo_failed: bool,
    /// Lo que ya mordió en este nodo, lo abierto primero (`incidents`).
    pub incidents: Vec<crate::incidents::IncidentSummary>,
    /// Los incidentes desplegados, por id.
    pub incident_open: HashMap<String, bool>,
    /// Su cuerpo, traído al desplegarlos por primera vez.
    pub incident_details: HashMap<String, crate::incidents::IncidentDetail>,
}

impl Default for DocsState {
    fn default() -> Self {
        Self {
            target: None,
            info: None,
            tab: DOC_TABS[0].to_string(),
            loading: false,
            error: None,
            tabs: Vec::new(),
            decisions: Vec::new(),
            pages: Vec::new(),
            pages_error: None,
            pages_shown: false,
            page_id: None,
            page: None,
            page_loading: false,
            page_error: None,
            page_folds: HashMap::new(),
            can_edit: false,
            edit: None,
            jump: None,
            link_failed: None,
            in_module: false,
            node_folds: HashMap::new(),
            peeked: HashMap::new(),
            repo_docs: HashMap::new(),
            repo_folds: HashMap::new(),
            repo_target: None,
            repo_open: None,
            repo_failed: false,
            incidents: Vec::new(),
            incident_open: HashMap::new(),
            incident_details: HashMap::new(),
        }
    }
}

impl DocsState {
    /// This same state to go on writing later, if there is anything the server
    /// does not have. A read on its way stays behind; a save does not: its
    /// answer still comes to this draft (`Core::settle_docs`).
    pub(crate) fn unsaved(&self) -> Option<DocsState> {
        let mut edit = self.edit.clone().filter(DocEdit::is_dirty)?;
        edit.asking = None;
        Some(DocsState { edit: Some(edit), loading: false, page_loading: false, ..self.clone() })
    }

    /// Un estado sin documento que conserva lo que es del módulo y no de lo
    /// que se lee: dónde se está y cómo va el árbol.
    fn emptied(&mut self) -> DocsState {
        DocsState {
            in_module: self.in_module,
            node_folds: std::mem::take(&mut self.node_folds),
            peeked: std::mem::take(&mut self.peeked),
            repo_docs: std::mem::take(&mut self.repo_docs),
            repo_folds: std::mem::take(&mut self.repo_folds),
            ..DocsState::default()
        }
    }
}

/// Un trozo del texto de un documento, para pintarlo con su ancho.
///
/// La medida de lectura (68 letras) es para **la prosa**: puesta al cuerpo
/// entero, una tabla ancha «cabe» partiendo las palabras a mitad y su propio
/// deslizamiento no se activa nunca (ver `.prose-doc` en `app/src/index.css`).
/// Lo ancho —tablas, bloques de código, una imagen sola— usa el ancho del panel.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct DocBlock {
    pub wide: bool,
    /// Markdown.
    pub text: String,
}

/// Parte un markdown en prosa y en lo ancho, en su orden.
///
/// Un bloque de código es lo que hay entre sus vallas (` ``` ` o `~~~`); una
/// tabla, las líneas seguidas que empiezan por `|`. Lo que va sangrado dentro
/// de una lista se queda con su lista: sacarlo de ella la rompería. Y lo que
/// hay dentro de una valla es código, empiece por lo que empiece.
pub fn doc_blocks(markdown: &str) -> Vec<DocBlock> {
    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        Prose,
        Table,
        Code,
        Image,
    }
    let mut blocks: Vec<DocBlock> = Vec::new();
    let mut flush = |kind: Kind, lines: &mut Vec<&str>| {
        let text = lines.join("\n");
        lines.clear();
        if !text.trim().is_empty() {
            blocks.push(DocBlock { wide: kind != Kind::Prose, text: text.trim_matches('\n').to_string() });
        }
    };
    let (mut kind, mut lines) = (Kind::Prose, Vec::new());
    // La valla abierta: con qué letra y cuántas; se cierra con las mismas o más.
    let mut fence: Option<(char, usize)> = None;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        if let Some((mark, length)) = fence {
            lines.push(line);
            let closing = trimmed.chars().take_while(|c| *c == mark).count();
            if closing >= length && trimmed[closing..].trim().is_empty() {
                fence = None;
                flush(Kind::Code, &mut lines);
                kind = Kind::Prose;
            }
            continue;
        }
        let opening = ['`', '~'].into_iter().find(|mark| trimmed.starts_with(&mark.to_string().repeat(3)));
        let next = match opening {
            Some(_) if indent < 2 => Kind::Code,
            _ if indent < 2 && trimmed.starts_with('|') => Kind::Table,
            _ if indent < 2 && trimmed.starts_with("![") && trimmed.trim_end().ends_with(')') => Kind::Image,
            _ => Kind::Prose,
        };
        // Una tabla o un párrafo siguen mientras sigan sus líneas. Un bloque
        // de código ya va solo: al cerrarse su valla se suelta.
        if next != kind {
            flush(kind, &mut lines);
            kind = next;
        }
        lines.push(line);
        if let (Kind::Code, Some(mark)) = (next, opening) {
            fence = Some((mark, trimmed.chars().take_while(|c| *c == mark).count()));
        }
    }
    flush(kind, &mut lines);
    blocks
}

impl DocsState {
    /// Si esa pestaña no tiene nada: sale apagada, para saber dónde hay algo
    /// escrito sin abrirlas una a una. La de decisiones no se mide por su
    /// texto —no tiene—, sino por si hay entradas.
    pub fn tab_is_empty(&self, key: &str) -> bool {
        if key == "decisions" {
            self.decisions.is_empty()
        } else {
            self.tabs.iter().find(|tab| tab.key == key).is_none_or(|tab| tab.body.trim().is_empty())
        }
    }

    /// El texto de lo que se lee: el de la página abierta o, en la portada,
    /// el de su pestaña. Vacío si no tiene nada escrito, o si todavía no
    /// ha llegado.
    pub fn body(&self) -> &str {
        if self.on_page() {
            return self.page.as_ref().map(|view| view.page.body.trim()).unwrap_or("");
        }
        self.tabs.iter().find(|tab| tab.key == self.tab).map(|tab| tab.body.trim()).unwrap_or("")
    }

    /// Todas las decisiones, y sólo en su pestaña: una que otra dejó sin
    /// efecto no se borra, queda tachada y dice cuál la sustituyó.
    pub fn shown_decisions(&self) -> Vec<DocDecision> {
        // El registro es de la portada: una página no lo repite.
        if self.on_page() || self.tab != "decisions" {
            return Vec::new();
        }
        self.decisions.clone()
    }

    /// «Ya no vale: la sustituye X» o «Sustituye a X», con el título de la
    /// otra y no con su id. La que ya cayó sólo dice quién la sustituyó.
    pub fn decision_note(&self, decision: &DocDecision, locale: Locale) -> Option<String> {
        let titled = |id: &str| self.decisions.iter().find(|other| other.id == id).map(|other| other.title.clone()).unwrap_or_else(|| id.to_string());
        if let Some(id) = &decision.superseded_by_id {
            return Some(crate::texts::text_with(locale, "work:decisions.supersededBy", &[("what", &titled(id))]));
        }
        decision.supersedes_id.as_ref().map(|id| crate::texts::text_with(locale, "work:decisions.supersedes", &[("what", &titled(id))]))
    }

    /// Si no hay nada escrito en ninguna de las pestañas: es cuando se
    /// ofrecen las plantillas de documento.
    pub fn nothing_written(&self) -> bool {
        !self.loading && self.error.is_none() && !self.on_page() && self.target.is_some() && self.tabs.iter().all(|tab| tab.body.trim().is_empty())
    }

    /// Por qué no hay nada que leer, como clave del catálogo; `None` si lo
    /// hay. No es lo mismo «no ha llegado», «se rompió» y «no hay nada
    /// escrito», y una página en blanco no distingue ninguna.
    pub fn empty_reason(&self) -> Option<&'static str> {
        if self.on_page() {
            // Una página tiene sus propios motivos: no se pudo abrir, no ha
            // llegado, o está en blanco.
            return if self.page_error.is_some() {
                Some("work:docs.errPage")
            } else if self.page.is_none() {
                Some("work:tree.loading")
            } else if self.body().is_empty() {
                Some("work:docs.emptyPage")
            } else {
                None
            };
        }
        if self.loading && self.tabs.is_empty() {
            Some("work:tree.loading")
        } else if self.error.is_some() {
            Some("common:last.requestsFailing")
        } else if self.body().is_empty() && self.shown_decisions().is_empty() {
            Some(if self.tab == "decisions" { "work:decisions.empty" } else { "work:docs.emptyTab" })
        } else {
            None
        }
    }
}

pub(crate) fn kind_segment(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Space => "space",
        NodeKind::Folder => "folder",
        NodeKind::List => "list",
    }
}

/// La documentación de este core.
pub struct Docs {
    pub(crate) core: Core,
}

impl Core {
    pub fn docs(&self) -> Docs {
        Docs { core: self.seated() }
    }

    /// Qué se está mirando: documentación si hay un documento abierto.
    pub fn looking(&self) -> Looking {
        if self.docs().state().target.is_some() {
            Looking::Docs
        } else {
            Looking::Tasks
        }
    }

    /// Un clic en un nodo del árbol, entero: aplica la regla de `tree_click`
    /// con lo que se está mirando y, si toca, abre la documentación.
    pub async fn click_node(&self, id: &str) -> Option<TreeClick> {
        let click = self.tree().click(id, self.looking())?;
        // Acotar es pedir tareas: «Por atender» deja de estar delante.
        if matches!(click, TreeClick::ScopeTasks { .. }) {
            self.requests().leave();
            self.overview().leave();
            self.notes().leave();
            if self.my_work().has_loaded_or_loading() {
                let org_id = self.orgs().state().current_org_id.or_else(|| self.tree().state().org_id);
                self.my_work().ensure_loaded(org_id).await;
            }
        }
        if click == TreeClick::OpenDocs {
            self.docs().open(id).await;
        }
        Some(click)
    }

    /// El botón de documentación de «Mi trabajo»: abre la del nodo al que
    /// está acotado, sea lista, carpeta o espacio (command-and-control-372). Sin acotar
    /// no hay nodo del que colgar, y no hace nada.
    pub async fn open_scope_docs(&self) {
        let Some(scope) = self.my_work().state().scope else { return };
        if docs_reachable_from_scope(Some(scope.kind)) {
            self.docs().open(&scope.id).await;
        }
    }

    /// De la documentación a las tareas **del mismo nodo**: cambiar de vista
    /// no cambia de qué nodo se habla. También desde la de una carpeta, que
    /// desde el 17-nov-2026 acota como las demás (command-and-control-382):
    /// antes se volvía a lo que hubiera puesto, fuera de quien fuera.
    ///
    /// Con texto sin guardar no se va: se pregunta (`doc_edit`).
    pub fn back_to_tasks(&self) {
        let Some(target) = self.docs().state().target else { return };
        if self.docs().held_back(DocLeave::Tasks { layout: None }) {
            return;
        }
        self.docs().close_now();
        self.docs().leave_module();
        self.tree().click(&target.id, Looking::Tasks);
    }

    /// «Mi trabajo» entero: sin ámbito y sin documento abierto.
    pub fn show_all_work(&self) {
        if self.docs().held_back(DocLeave::AllWork) {
            return;
        }
        self.docs().close_now();
        self.docs().leave_module();
        self.requests().leave();
        self.overview().leave();
        self.notes().leave();
        self.my_work().set_scope(None);
    }
}

impl Docs {
    /// Sube un fichero (imagen o PDF) a un documento y devuelve cómo queda
    /// citado. Una página compartida sólo enseña los adjuntos que alguna
    /// página del árbol cita, así que subirlo no basta: hay que pegar la
    /// referencia en el cuerpo.
    pub async fn upload_attachment(&self, doc_id: &str, file_name: &str, bytes: Vec<u8>) -> Result<DocAttachment, ApiError> {
        crate::task::attachment_fits(bytes.len() as u64)?;
        let (content_type, body) = crate::task::multipart(file_name, &bytes);
        self.core.upload(&doc_attachment_path(doc_id), &content_type, body).await
    }
}

/// Ruta de subida de adjuntos de un documento.
pub(crate) fn doc_attachment_path(doc_id: &str) -> String {
    format!("/api/v1/docs/{doc_id}/attachments")
}

/// Un adjunto de un documento. Espejo de `domain.DocAttachment`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocAttachment {
    pub id: String,
    /// Relativa al servidor (`/api/v1/docs/<doc>/attachments/<id>/raw`): es la que se cita.
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub file_name: String,
    #[serde(default)]
    pub content_type: String,
    #[serde(default)]
    pub bytes: u64,
}

impl Docs {
    pub fn state(&self) -> DocsState {
        self.core.own().docs.lock().expect("docs lock").clone()
    }

    pub(crate) fn update(&self, change: impl FnOnce(&mut DocsState)) {
        let state = {
            let mut state = self.core.own().docs.lock().expect("docs lock");
            change(&mut state);
            state.clone()
        };
        self.core.tell(|to| to.docs_changed(state));
        self.core.drafts_changed();
    }

    /// Abre la documentación de un nodo y la trae, con su árbol de páginas.
    /// Un id que no está en el árbol no abre nada.
    ///
    /// Otro nodo empieza en su portada: la página que se leía es del
    /// documento que se deja. El mismo nodo otra vez se queda donde estaba
    /// —la página abierta, las ramas plegadas, lo que se esté escribiendo— y
    /// sólo se pone al día.
    ///
    /// Con texto sin guardar no se cambia de nodo: se pregunta (`doc_edit`).
    pub async fn open(&self, id: &str) {
        self.open_at(id, None, None).await;
    }

    /// Lo mismo, llegando ya a esa pestaña o a esa página: es a donde lleva
    /// un enlace (`doc_links`). Así no se enseña «Resumen» un instante antes
    /// de lo que se pidió.
    pub(crate) async fn open_at(&self, id: &str, tab: Option<&str>, page: Option<&str>) {
        let Some((kind, name)) = find_node(&self.core.tree().state().spaces, id) else { return };
        let other_node = self.state().target.as_ref().map(|target| target.id.as_str()) != Some(id);
        if other_node && self.held_back(DocLeave::Node { id: id.to_string() }) {
            return;
        }
        let target = DocTarget { kind, id: id.to_string(), name };
        // Plataforma se pinta por delante de la documentación: un documento
        // abierto desde la campana estando en ella no se veía.
        self.core.platform().leave();
        self.core.requests().leave();
        self.core.overview().leave();
        self.core.notes().leave();
        // Quién puede escribir aquí: quien puede cambiar el árbol de la
        // organización que se mira (`can_edit_tree`). Un `viewer` lee.
        let can_edit = self.core.tree().can_edit();
        let spaces = self.core.tree().state().spaces;
        self.update(|state| {
            // El documento de otro nodo no se enseña mientras llega éste:
            // se leería bajo un nombre que no es el suyo.
            if state.target.as_ref() != Some(&target) {
                // El mismo nodo con otro nombre (se renombró) no se lleva
                // lo que se estaba escribiendo en él. De otro nodo no queda
                // nada que llevarse: lo de arriba ya preguntó.
                let edit = state.edit.take();
                // El aviso de un enlace que no se abrió no es del documento.
                let link_failed = state.link_failed.take();
                crate::docs_panel::reveal(state, &spaces, target.kind, &target.id);
                *state = DocsState { target: Some(target.clone()), edit, link_failed, ..state.emptied() };
            }
            if let Some(tab) = tab.filter(|tab| DOC_TABS.contains(tab)) {
                state.tab = tab.to_string();
            }
            if let Some(page) = page {
                // La de antes no se enseña mientras llega ésta.
                if state.page_id.as_deref() != Some(page) {
                    state.page = None;
                }
                state.page_id = Some(page.to_string());
                state.page_loading = true;
                state.page_error = None;
            }
            state.can_edit = can_edit;
            state.loading = true;
            state.error = None;
        });
        let path = format!("/api/v1/docs/{}/{id}", kind_segment(kind));
        let saves = self.core.own().doc_saves.load(Ordering::SeqCst);
        let answer = self.core.get::<DocAnswer>(&path).await;
        // Si mientras tanto se abrió otro, o se cerró, esta respuesta ya no
        // es de lo que se mira.
        if self.state().target.as_ref().map(|target| target.id.as_str()) != Some(id) {
            return;
        }
        match answer {
            Ok(answer) => self.install(answer, saves),
            Err(error) => self.update(|state| {
                state.error = Some(error.to_string());
                state.loading = false;
            }),
        }
        self.reload_pages().await;
        // La página que se leía, al día también; si ya no está en el árbol,
        // lo de arriba ya volvió a la portada.
        if let Some(page_id) = self.state().page_id {
            if self.state().target.as_ref().map(|target| target.id.as_str()) == Some(id) {
                self.load_page(&page_id).await;
            }
        }
        self.load_incidents().await;
        self.peek_path(kind, id).await;
    }

    /// Pone en el estado un documento que acaba de llegar.
    ///
    /// **Lo que se está escribiendo no se toca.** Si la pestaña que se
    /// escribe ya no es la que se leyó, se dice con el aviso de choque
    /// (`DocEdit::changed_underneath`) y el texto se queda donde estaba.
    ///
    /// `saves` es cuántos guardados iban cuando se pidió: si desde entonces
    /// salió otro, esta lectura trae lo de antes de él y no se pone.
    fn install(&self, answer: DocAnswer, saves: u64) {
        if self.core.own().doc_saves.load(Ordering::SeqCst) != saves {
            self.update(|state| state.loading = false);
            return;
        }
        *self.core.own().doc_read_at.lock().expect("doc read lock") = Some(Instant::now());
        self.update(|state| {
            if let Some(edit) = &mut state.edit {
                if let DocEditWhat::Tab { key } = &edit.what {
                    let theirs = answer.tabs.iter().find(|tab| &tab.key == key).cloned().unwrap_or_default();
                    edit.changed_underneath(&theirs.body, theirs.body_hash, theirs.updated_by_name);
                }
            }
            state.info = answer.doc;
            state.tabs = answer.tabs;
            state.decisions = answer.decisions;
            state.loading = false;
            state.error = None;
        });
    }

    /// Vuelve a pedir el documento abierto **sin** vaciarlo ni moverse de
    /// donde se lee: su texto, su cabecera, su árbol de páginas y la página
    /// abierta. Es lo que lo mantiene al día cuando lo cambia otro —una
    /// persona, o un agente por MCP—.
    ///
    /// Un fallo deja lo que había: sigue siendo lo último que se supo. Y lo
    /// que se está escribiendo no se toca nunca (ver `install`).
    ///
    /// El servidor no avisa de que un documento cambió (no hay evento para
    /// ello, 18-nov-2026), así que esto se llama al recuperar el stream y
    /// al volver a la ventana (`came_back`).
    pub async fn refresh(&self) {
        let Some(target) = self.state().target else { return };
        let path = format!("/api/v1/docs/{}/{}", kind_segment(target.kind), target.id);
        let saves = self.core.own().doc_saves.load(Ordering::SeqCst);
        let Ok(answer) = self.core.get::<DocAnswer>(&path).await else { return };
        if self.state().target.as_ref().map(|now| now.id.as_str()) != Some(target.id.as_str()) {
            return;
        }
        self.install(answer, saves);
        self.reload_pages().await;
        if let Some(page_id) = self.state().page_id {
            if self.state().target.as_ref().map(|now| now.id.as_str()) == Some(target.id.as_str()) {
                self.load_page(&page_id).await;
            }
        }
        self.load_incidents().await;
    }

    /// Un borrador que volvió del disco llega sin su documento: se trae, o la
    /// pantalla enseñaría un editor sobre nada.
    pub(crate) async fn load_restored(&self) {
        let state = self.state();
        let Some(target) = state.target.filter(|_| state.edit.is_some() && state.tabs.is_empty() && state.info.is_none() && !state.loading) else { return };
        self.open_at(&target.id, None, None).await;
    }

    /// Se volvió a la ventana: el documento abierto se pone al día, salvo
    /// que se acabe de leer (`Config::doc_fresh_for`). Mientras se estaba en
    /// otra ventana pudo cambiarlo cualquiera, y nadie lo avisa.
    pub async fn came_back(&self) {
        let read_at = *self.core.own().doc_read_at.lock().expect("doc read lock");
        if read_at.is_some_and(|at| at.elapsed() < self.core.inner.config.doc_fresh_for) {
            return;
        }
        self.refresh().await;
    }

    /// Cierra la documentación. Con texto sin guardar, pregunta antes.
    pub fn close(&self) {
        if !self.held_back(DocLeave::Close) {
            self.close_now();
        }
    }

    /// La cierra sin preguntar: para cuando ya se preguntó, o cuando el
    /// nodo del que era ya no existe.
    pub(crate) fn close_now(&self) {
        let state = self.state();
        if state.target.is_some() || state.repo_target.is_some() {
            self.update(|state| *state = state.emptied());
        }
    }

    /// Cambia de pestaña. Una clave que no es de las cuatro no hace nada, y
    /// la que ya se lee tampoco. Con texto sin guardar, pregunta antes.
    pub fn show_tab(&self, key: &str) {
        if !DOC_TABS.contains(&key) || self.state().tab == key {
            return;
        }
        if self.held_back(DocLeave::Tab { key: key.to_string() }) {
            return;
        }
        self.update(|state| {
            state.tab = key.to_string();
            // A donde se iba a saltar era de la otra pestaña.
            state.jump = None;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Una decisión de un mensaje sin título de canal no deja un «#» solo.
    ///
    /// Roturas que atrapa: volver a rellenar el hueco con una cadena vacía.
    #[test]
    fn a_message_decision_without_a_title_has_no_dangling_hash() {
        let decision = DocDecision { origin: "message".into(), ..Default::default() };
        assert!(!decision.origin(Locale::Es).text.contains('#'));
        let titled = DocDecision { origin_title: Some("Producto".into()), ..decision };
        assert!(titled.origin(Locale::Es).text.ends_with("#Producto"));
    }

    /// Los adjuntos de un documento se suben a su ruta, no a la de una tarea
    /// ni a la de una nota, y lo que contesta el servidor se lee tal cual.
    ///
    /// Roturas que atrapa: subir a otra ruta (una imagen que «sube» y no
    /// aparece); perder la dirección con la que queda citada.
    #[test]
    fn a_doc_attachment_goes_to_its_documents_route() {
        assert_eq!(doc_attachment_path("d1"), "/api/v1/docs/d1/attachments");
        let reply = r#"{"id":"a1","url":"/api/v1/docs/d1/attachments/a1/raw","fileName":"hoy.png","contentType":"image/png","bytes":2048}"#;
        let att: DocAttachment = serde_json::from_str(reply).unwrap();
        assert_eq!(att.url, "/api/v1/docs/d1/attachments/a1/raw");
        assert_eq!((att.file_name.as_str(), att.content_type.as_str(), att.bytes), ("hoy.png", "image/png", 2048));
    }

    /// Mientras llega no se dice «vacío», y al recargar lo que ya se leía no
    /// se cambia por un «cargando».
    ///
    /// Roturas que atrapa: «todavía no hay nada aquí» durante la carga de un
    /// documento que sí tiene; un parpadeo a «cargando» en cada recarga.
    #[test]
    fn loading_is_said_only_while_there_is_nothing_to_read() {
        let arriving = DocsState { loading: true, ..DocsState::default() };
        assert_eq!(arriving.empty_reason(), Some("work:tree.loading"));

        let reloading = DocsState {
            loading: true,
            tabs: vec![DocTab { key: "overview".into(), body: "qué es".into(), ..DocTab::default() }],
            ..DocsState::default()
        };
        assert_eq!(reloading.empty_reason(), None);
    }

    /// Rotura que atrapa: enseñar el instante crudo, o una fecha sin año en
    /// un registro que se lee años después.
    #[test]
    fn a_decision_says_the_day_it_was_made() {
        // A mediodía de Greenwich es el mismo día en casi cualquier zona.
        let decision = DocDecision { decided_at: "2026-09-30T12:00:00Z".into(), ..DocDecision::default() };
        assert_eq!(decision.decided_on(Locale::Es), "30 sept 2026");
        assert_eq!(decision.decided_on(Locale::En), "Sep 30 2026");
        assert_eq!(DocDecision { decided_at: "ayer".into(), ..DocDecision::default() }.decided_on(Locale::Es), "");
    }

    fn shape(markdown: &str) -> Vec<(bool, String)> {
        doc_blocks(markdown).into_iter().map(|block| (block.wide, block.text)).collect()
    }

    /// La prosa y lo ancho salen separados y en su orden, cada tabla y cada
    /// bloque de código enteros.
    ///
    /// Roturas que atrapa: una tabla dentro de la medida de lectura (se
    /// estruja y parte las palabras); un párrafo a todo el ancho del panel;
    /// un bloque de código partido en dos; perder o desordenar texto.
    #[test]
    fn prose_and_what_is_wide_come_apart_in_order() {
        let text = "# Título\n\nUn párrafo.\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\nOtro párrafo.\n\n```sh\ncargo test\n\n# no es un título\n```\nY el final.";
        assert_eq!(
            shape(text),
            [
                (false, "# Título\n\nUn párrafo.".to_string()),
                (true, "| a | b |\n| - | - |\n| 1 | 2 |".to_string()),
                (false, "Otro párrafo.".to_string()),
                (true, "```sh\ncargo test\n\n# no es un título\n```".to_string()),
                (false, "Y el final.".to_string()),
            ]
        );
        assert_eq!(shape(""), []);
        assert_eq!(shape("\n  \n"), []);
    }

    /// Lo que hay dentro de una valla es código, empiece por lo que empiece,
    /// y la valla la cierra otra igual o más larga, no una más corta ni de
    /// otra letra.
    ///
    /// Roturas que atrapa: una línea con `|` dentro de un bloque de código
    /// tomada por una tabla (parte el bloque en tres); cerrar un bloque de
    /// cuatro comillas con tres, o uno de `~~~` con comillas.
    #[test]
    fn what_is_inside_a_fence_is_code() {
        let piped = "```\n| no | tabla |\n```";
        assert_eq!(shape(piped), [(true, piped.to_string())]);

        let nested = "````md\n```\ndentro\n```\n````\nfuera";
        assert_eq!(shape(nested), [(true, "````md\n```\ndentro\n```\n````".to_string()), (false, "fuera".to_string())]);

        let tildes = "~~~\n```\n~~~\nfuera";
        assert_eq!(shape(tildes), [(true, "~~~\n```\n~~~".to_string()), (false, "fuera".to_string())]);

        // Una valla sin cerrar se lleva lo que queda, como en markdown.
        assert_eq!(shape("antes\n```\ncódigo"), [(false, "antes".to_string()), (true, "```\ncódigo".to_string())]);
    }

    /// Dos bloques de código seguidos son dos; una imagen sola en su línea
    /// usa el ancho del panel; y lo sangrado dentro de una lista se queda
    /// con su lista.
    ///
    /// Roturas que atrapa: fundir dos bloques en uno (el segundo se pinta
    /// como texto del primero); sacar de su lista el código de un paso, que
    /// la corta en dos listas que vuelven a numerar desde uno.
    #[test]
    fn each_wide_thing_stands_alone_and_a_list_keeps_what_is_its_own() {
        let two = "```\na\n```\n```\nb\n```";
        assert_eq!(shape(two), [(true, "```\na\n```".to_string()), (true, "```\nb\n```".to_string())]);

        let picture = "Mira:\n![captura](https://example.com/a.png)\nY sigue.";
        assert_eq!(
            shape(picture),
            [(false, "Mira:".to_string()), (true, "![captura](https://example.com/a.png)".to_string()), (false, "Y sigue.".to_string())]
        );

        let list = "1. Paso uno:\n   ```sh\n   make\n   ```\n2. Paso dos\n   | a | b |";
        assert_eq!(shape(list), [(false, list.to_string())]);
    }

    /// Una pestaña sin nada escrito sale apagada; la de decisiones se mide
    /// por sus entradas, no por su texto.
    ///
    /// Roturas que atrapa: todas las pestañas iguales, haya o no algo; la
    /// de decisiones siempre apagada aunque el registro esté lleno.
    #[test]
    fn a_tab_with_nothing_written_is_empty() {
        let docs = DocsState {
            tabs: vec![
                DocTab { key: "overview".into(), body: "qué es".into(), ..DocTab::default() },
                DocTab { key: "runbook".into(), body: "  \n".into(), ..DocTab::default() },
            ],
            decisions: vec![DocDecision::default()],
            ..DocsState::default()
        };
        assert!(!docs.tab_is_empty("overview"));
        assert!(docs.tab_is_empty("runbook"));
        assert!(docs.tab_is_empty("links"), "una pestaña que el documento no trae no está escrita");
        assert!(!docs.tab_is_empty("decisions"));
        assert!(DocsState::default().tab_is_empty("decisions"));
    }

    /// Una decisión dice de dónde salió: una tarea se abre, un mensaje dice su
    /// canal y lo demás es «escrita aquí».
    ///
    /// Roturas que atrapa: una decisión de un mensaje que sale como «De la
    /// tarea <canal>»; una tarea sin enlace de vuelta; «De » sin nombre.
    #[test]
    fn a_decision_says_where_it_came_from() {
        let task = DocDecision { origin: "task".into(), origin_task_id: Some("t9".into()), origin_title: Some("Subir el backend".into()), ..DocDecision::default() };
        let from = task.origin(Locale::Es);
        assert_eq!((from.from_task, from.text.as_str(), from.link.as_deref()), (true, "De Subir el backend", Some("/tasks?task=t9")));
        let untitled = DocDecision { origin: "task".into(), origin_task_id: Some("t9".into()), ..DocDecision::default() };
        assert_eq!(untitled.origin(Locale::Es).text, "De t9", "sin título se dice el id, no «De »");

        let message = DocDecision { origin: "message".into(), origin_title: Some("general".into()), ..DocDecision::default() };
        let from = message.origin(Locale::Es);
        assert_eq!((from.from_message, from.from_task, from.text.as_str(), from.link), (true, false, "De un mensaje en #general", None));

        for here in [DocDecision::default(), DocDecision { origin: "doc".into(), origin_title: Some("x".into()), ..DocDecision::default() }, DocDecision { origin: "task".into(), ..DocDecision::default() }] {
            let from = here.origin(Locale::Es);
            assert_eq!((from.from_task, from.text.as_str(), from.link), (false, "Escrita aquí", None));
        }
    }

    /// El registro enseña todas las decisiones, también las que otra dejó sin
    /// efecto, y dice con el título cuál sustituye a cuál.
    ///
    /// Roturas que atrapa: esconder la sustituida (se pierde por qué cambió);
    /// la nota con el id en vez del título; decirle «sustituye a» a la que ya cayó.
    #[test]
    fn a_link_reads_as_its_task_or_its_section_and_says_when_the_section_is_gone() {
        let task = DecisionLinkRow { id: "l".into(), kind: "task".into(), task_ref: Some("proteus-1".into()), task_title: Some("Subir".into()), ..DecisionLinkRow::default() };
        assert_eq!(task.label(Locale::Es), "proteus-1 Subir");
        let section = DecisionLinkRow { id: "l".into(), kind: "section".into(), heading: Some("Desplegar".into()), ..DecisionLinkRow::default() };
        assert_eq!(section.label(Locale::Es), "Desplegar");
        assert_eq!(DecisionLinkRow { section_removed: true, ..section }.label(Locale::Es), "Desplegar (ya no está en el documento)");
        let absent: DocDecision = serde_json::from_value(serde_json::json!({ "id": "d", "title": "x", "decidedAt": "" })).unwrap();
        assert!(absent.links.is_none(), "un backend que no manda links no ofrece enlazar");
    }

    #[test]
    fn the_record_keeps_the_superseded_and_names_the_other_by_title() {
        let old = DocDecision { id: "a".into(), title: "Usar REST".into(), superseded_by_id: Some("b".into()), ..DocDecision::default() };
        let new = DocDecision { id: "b".into(), title: "Usar gRPC".into(), supersedes_id: Some("a".into()), ..DocDecision::default() };
        let docs = DocsState { tab: "decisions".into(), decisions: vec![new.clone(), old.clone()], ..DocsState::default() };
        assert_eq!(docs.shown_decisions().len(), 2);
        assert_eq!(docs.decision_note(&old, Locale::Es).as_deref(), Some("Ya no vale: la sustituye «Usar gRPC»"));
        assert_eq!(docs.decision_note(&new, Locale::Es).as_deref(), Some("Sustituye a «Usar REST»"));
        let both = DocDecision { supersedes_id: Some("x".into()), ..old.clone() };
        assert_eq!(docs.decision_note(&both, Locale::En).as_deref(), Some("No longer applies: superseded by “Usar gRPC”"));
        assert_eq!(docs.decision_note(&DocDecision::default(), Locale::Es), None);
        assert!(DocsState { tab: "overview".into(), decisions: vec![old], ..DocsState::default() }.shown_decisions().is_empty());
    }

    /// Sólo `mcp` es un agente.
    #[test]
    fn only_the_mcp_is_an_agent() {
        assert!(DocDecision { via: Some("mcp".into()), ..DocDecision::default() }.via_agent());
        assert!(!DocDecision { via: Some("app".into()), ..DocDecision::default() }.via_agent());
        assert!(!DocDecision::default().via_agent());
    }

    /// Las plantillas se ofrecen sólo cuando el documento entero está vacío.
    ///
    /// Roturas que atrapa: ofrecerlas en una pestaña suelta de un documento
    /// que ya existe; ofrecerlas mientras el documento llega.
    #[test]
    fn templates_are_offered_only_when_every_tab_is_empty() {
        let target = Some(DocTarget { kind: NodeKind::List, id: "l1".into(), name: "L".into() });
        let tab = |key: &str, body: &str| DocTab { key: key.into(), body: body.into(), ..DocTab::default() };
        let empty = DocsState { target: target.clone(), tabs: vec![tab("overview", " "), tab("runbook", "")], ..DocsState::default() };
        assert!(empty.nothing_written());
        assert!(!DocsState { loading: true, ..empty.clone() }.nothing_written());
        assert!(!DocsState { tabs: vec![tab("overview", ""), tab("runbook", "pasos")], ..empty.clone() }.nothing_written());
        assert!(!DocsState { target: None, ..empty }.nothing_written());
    }

    /// Cada plantilla de documento tiene su nombre, su pista y su texto en
    /// los dos idiomas, y sólo hay las cuatro de la app de siempre.
    ///
    /// Roturas que atrapa: una plantilla en la lista sin texto en el
    /// catálogo (la caja se llenaría con su clave); un idioma sin ella.
    #[test]
    fn every_doc_template_has_its_words_in_both_languages() {
        assert_eq!(DOC_TEMPLATES, ["project", "service", "client", "integration"]);
        for locale in [Locale::Es, Locale::En] {
            for template in DOC_TEMPLATES {
                for part in ["name", "hint", "body"] {
                    let key = format!("work:docTemplates.{template}.{part}");
                    let said = crate::texts::text(locale, &key);
                    assert!(said != key && !said.trim().is_empty(), "{key} sin texto en {locale:?}");
                }
            }
        }
    }
}
