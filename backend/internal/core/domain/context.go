package domain

import (
	"regexp"
	"time"
)

// ─── El mapa de contexto de un espacio, para un agente ───────────────────────
//
// Lo que el equipo sabe de un proyecto, en una sola respuesta y **sin
// cuerpos**: el árbol de carpetas y listas, de cada nodo los títulos de su
// documentación y de sus decisiones, los `.md` de los repos atados y lo que
// está en curso. Con eso, un agente sabe qué sección leer antes de leer nada.
//
// Antes eran cinco o seis llamadas (el navegador, el índice de cada doc, sus
// páginas, los docs del repo, el tablero de cada lista) y la primera pregunta
// era «¿en qué lista va este repo?». El repo se resuelve aquí desde su nombre
// en GitHub (`GitHubRepo.SpaceID`), que es lo que sabe un agente: el remote de
// la carpeta donde trabaja.

// ContextOptions: cómo recortar el mapa. Todo opcional; sin nada, el mapa
// entero. Están para que un agente pida lo que le falta y no todo otra vez:
// un espacio grande son ~16 KB (Proteus, 22-oct-2026), y lo que se recortó
// por tamaño no tenía forma de pedirse.
type ContextOptions struct {
	// Since: sólo lo que cambió desde entonces, en `Changes`. Es lo que la
	// segunda sesión de una feature quiere saber.
	Since *time.Time
	// Only: qué partes devolver (ver ContextSections). Vacío = todas. El árbol
	// va siempre: es lo que da sentido a los ids.
	Only []string
	// Node: sólo el documento de ese nodo (espacio, carpeta o lista).
	Node string
}

// ContextSections: lo que `Only` puede nombrar.
var ContextSections = []string{"tree", "docs", "repoDocs", "inProgress", "changes", "ready", "orgSkills"}

// Wants dice si una parte va en la respuesta.
func (o ContextOptions) Wants(section string) bool {
	if len(o.Only) == 0 {
		return true
	}
	for _, s := range o.Only {
		if s == section {
			return true
		}
	}
	return false
}

// ValidContextSection: si `Only` puede nombrarla.
func ValidContextSection(s string) bool {
	for _, x := range ContextSections {
		if x == s {
			return true
		}
	}
	return false
}

// ContextChanges: lo que cambió en el espacio desde `Since`. Todo sin cuerpos,
// como el resto del mapa: dice qué mirar, no qué dice.
type ContextChanges struct {
	Since time.Time `json:"since"`
	// Tasks: las tareas tocadas (estado, texto, handoff…), lo más reciente
	// primero, con su estado.
	Tasks     []ContextTask            `json:"tasks"`
	Decisions []ContextChangedDecision `json:"decisions"`
	Docs      []ContextChangedDoc      `json:"docs"`
	RepoDocs  []ContextRepoDoc         `json:"repoDocs"`
	// Incidents: los apuntados o tocados (estado, un commit nuevo) desde `Since`.
	Incidents []ContextIncident `json:"incidents"`
}

// ContextChangedDecision: una decisión apuntada desde `Since`, con el nodo.
type ContextChangedDecision struct {
	ID        string       `json:"id"`
	Title     string       `json:"title"`
	Tag       string       `json:"tag,omitempty"`
	DecidedAt time.Time    `json:"decidedAt"`
	OwnerKind DocOwnerKind `json:"ownerKind"`
	OwnerID   string       `json:"ownerId"`
	Path      string       `json:"path"`
}

// ContextChangedDoc: una pestaña o una página editada desde `Since`.
type ContextChangedDoc struct {
	OwnerKind DocOwnerKind `json:"ownerKind"`
	OwnerID   string       `json:"ownerId"`
	Path      string       `json:"path"`
	Tab       DocTabKey    `json:"tab,omitempty"`
	PageID    string       `json:"pageId,omitempty"`
	PageTitle string       `json:"pageTitle,omitempty"`
	UpdatedAt time.Time    `json:"updatedAt"`
}

// ContextMap es la respuesta entera.
type ContextMap struct {
	Space ContextSpace `json:"space"`
	// Repo: el repo por el que se resolvió el espacio, si se pidió así.
	Repo *ContextRepo `json:"repo,omitempty"`
	// Nodes: el espacio, sus carpetas y sus listas, en el orden del navegador.
	Nodes []ContextNode `json:"nodes"`
	// RepoDocs: los markdown de los repos atados al espacio, sólo ruta y título.
	RepoDocs []ContextRepoDoc `json:"repoDocs"`
	// InProgress: lo que está en la columna «en curso» de cualquier lista del
	// espacio, lo más reciente primero. Para no duplicar una tarea que ya existe.
	InProgress []ContextTask `json:"inProgress"`
	// Changes: sólo con `since`. Lo que cambió desde entonces.
	Changes *ContextChanges `json:"changes,omitempty"`
	// Ready: sólo si `only` lo nombra. Lo abierto que no espera a ninguna
	// tarea abierta: por dónde se puede empezar.
	Ready []ContextTask `json:"ready,omitempty"`
	// Truncated dice qué se recortó por tamaño, para no confundirlo con «no hay».
	// Lo recortado se pide con `only` y `node`.
	Truncated []string `json:"truncated,omitempty"`
	// MyRequests: los pedidos abiertos a quien pregunta, en todas sus
	// organizaciones, para que la sesión que arranca diga «tienes N».
	MyRequests *MyOpenRequests `json:"myRequests,omitempty"`
	// Brief: las cuentas del brief de la mañana de hoy de quien pregunta, si
	// lo hay y no lo ha visto (command-and-control-601). Sólo con inProgress.
	Brief *BriefSummary `json:"brief,omitempty"`
	// OrgSkills lists active organization skills so MCP can detect missing or outdated local copies.
	OrgSkills []ContextOrgSkill `json:"orgSkills,omitempty"`
}

// ContextOrgSkill summarizes an active organization skill for sync checks in get_context.
type ContextOrgSkill struct {
	Slug           string `json:"slug"`
	Name           string `json:"name,omitempty"`
	Version        int    `json:"version"`
	RenderedSHA256 string `json:"renderedSha256"`
	SpaceID        string `json:"spaceId,omitempty"`
}

type ContextSpace struct {
	ID   string `json:"id"`
	Name string `json:"name"`
	// Key: cómo se nombran sus tareas en un commit o una rama: `<key>-<número>`.
	Key     string `json:"key,omitempty"`
	OrgID   string `json:"orgId"`
	OrgName string `json:"orgName,omitempty"`
}

type ContextRepo struct {
	FullName string `json:"fullName"`
}

// ContextNode: un espacio, una carpeta o una lista. `Path` es su ruta desde el
// espacio («Clientes › Acme»). `ProjectID`, en una lista, dice que es de un
// cliente: lo que se cree ahí lo ve él.
type ContextNode struct {
	Kind      DocOwnerKind `json:"kind"`
	ID        string       `json:"id"`
	Name      string       `json:"name"`
	Path      string       `json:"path"`
	ProjectID string       `json:"projectId,omitempty"`
	OpenCount int          `json:"openCount,omitempty"`
	Doc       *ContextDoc  `json:"doc,omitempty"`
}

// ContextDoc: el índice del documento de un nodo. Sin cuerpos: para leer, el
// agente pide la sección con `get_doc(tab, section)`.
type ContextDoc struct {
	Maintainer string     `json:"maintainer,omitempty"`
	ReviewedAt *time.Time `json:"reviewedAt,omitempty"`
	Stale      bool       `json:"stale,omitempty"`
	// ChangesRequested: lo que una persona pidió corregir y sigue sin
	// volver a revisión. Es lo primero que tiene que leer un agente que va a
	// tocar este documento (command-and-control-616).
	ChangesRequested *DocChangesRequested `json:"changesRequested,omitempty"`
	Tabs             []ContextTab         `json:"tabs"`
	Pages            []ContextPage        `json:"pages,omitempty"`
	Decisions        []ContextDecision    `json:"decisions,omitempty"`
	// Incidents: lo que mordió aquí y sigue abierto. Sin cuerpo: se lee con
	// `get_incident`. Los arreglados no se listan, se cuentan en
	// FixedIncidents: el agente los encuentra con `list_incidents` por
	// servidor o área, que es cuando sirven (command-and-control-347).
	Incidents      []ContextIncident `json:"incidents,omitempty"`
	FixedIncidents int               `json:"fixedIncidents,omitempty"`
}

// ContextIncident: un incidente en el mapa, con lo justo para decidir si se
// lee. Hasta el 11-nov-2026 iba el IncidentSummary entero —org, uuid de cada
// servidor, guardianes, la URL de la release— y los de un nodo, arreglados
// incluidos, eran la mitad del mapa de Command and control (~25 KB).
type ContextIncident struct {
	ID      string         `json:"id"`
	Title   string         `json:"title"`
	Status  IncidentStatus `json:"status"`
	Servers []string       `json:"servers,omitempty"`
	Areas   []string       `json:"areas,omitempty"`
	// ShippedIn: la release en la que salieron todos sus commits. En uno
	// abierto, «el arreglo ya está publicado: díselo a quien lo marca».
	ShippedIn string `json:"shippedIn,omitempty"`
}

// ContextIncidentOf: el incidente del mapa, de su resumen.
func ContextIncidentOf(s IncidentSummary) ContextIncident {
	out := ContextIncident{ID: s.ID, Title: s.Title, Status: s.Status, Areas: s.Areas}
	for _, sv := range s.Servers {
		out.Servers = append(out.Servers, sv.Name)
	}
	if len(out.Areas) == 0 {
		out.Areas = nil
	}
	if s.Shipped != nil {
		out.ShippedIn = s.Shipped.Tag
	}
	return out
}

// ContextTab: una pestaña con contenido, su tamaño y sus títulos (hasta el
// nivel 3). Las pestañas vacías no salen.
type ContextTab struct {
	Key      DocTabKey         `json:"key"`
	Chars    int               `json:"chars"`
	Headings []MarkdownHeading `json:"headings"`
}

type ContextPage struct {
	ID       string  `json:"id"`
	Title    string  `json:"title"`
	ParentID *string `json:"parentId,omitempty"`
	// MirrorOf: la página es una copia de ese `.md` del repo (mismo texto).
	// Manda el repo (decidido con jose el 22-oct-2026): se lee el `.md`, y la
	// búsqueda no la enseña, para no devolver cada cosa dos veces.
	MirrorOf string `json:"mirrorOf,omitempty"`
}

// ContextDecision: una decisión **vigente**. Las sustituidas (ver
// `Decision.SupersedesID`) no salen: el mapa dice lo que vale hoy; el registro
// entero, con su historia, se lee con el documento.
type ContextDecision struct {
	ID        string    `json:"id"`
	Title     string    `json:"title"`
	Tag       string    `json:"tag,omitempty"`
	DecidedAt time.Time `json:"decidedAt"`
}

type ContextRepoDoc struct {
	ID    string `json:"id"`
	Repo  string `json:"repo"`
	Path  string `json:"path"`
	Title string `json:"title"`
	// Chars: el tamaño, como lo tienen las pestañas, para saber si leerlo
	// entero o por sección.
	Chars     int        `json:"chars,omitempty"`
	UpdatedAt *time.Time `json:"updatedAt,omitempty"`
}

// ContextRequirements: the requirements a deliverable links, and how many
// changed since they were read.
type ContextRequirements struct {
	Linked  int `json:"linked"`
	Changed int `json:"changed,omitempty"`
}

type ContextTask struct {
	ID  string `json:"id"`
	Seq int    `json:"seq"`
	// Ref: cómo se nombra en un commit (`proteus-12`, o el folio de un cliente).
	Ref       string `json:"ref,omitempty"`
	Title     string `json:"title"`
	ListID    string `json:"listId"`
	ProjectID string `json:"-"`
	// Status: sólo en `Changes` (en `InProgress` va implícito).
	Status string `json:"status,omitempty"`
	// BlockedBy: las referencias de las tareas **abiertas** de las que depende.
	BlockedBy []string  `json:"blockedBy,omitempty"`
	Assignees []string  `json:"assignees,omitempty"`
	UpdatedAt time.Time `json:"updatedAt"`
	// Handoff: el «dónde quedó» de la tarea (Item.Handoff), con quién lo
	// escribió y cuándo. Con esto, al poner el tablero al día no hace falta
	// abrir cada tarea: hasta el 22-oct-2026 eran cuatro `get_task` de varios
	// miles de caracteres para encontrar una línea.
	Handoff     string     `json:"handoff,omitempty"`
	HandoffAt   *time.Time `json:"handoffAt,omitempty"`
	HandoffByID string     `json:"-"`
	HandoffBy   string     `json:"handoffBy,omitempty"`
	// HandoffAgent: ver TaskDetail.HandoffAgent.
	HandoffAgent *AgentSignature `json:"handoffAgent,omitempty"`
	HandoffVia   string          `json:"-"`
	HandoffStamp AgentStamp      `json:"-"`
	// Requirements: only on tasks in progress; `linked: 0` is a deliverable
	// with no requirement.
	Requirements *ContextRequirements `json:"requirements,omitempty"`
	// Shipped: todos sus commits enlazados ya salieron en una release (ver
	// Release). Es la tarea que la sesión cierra al poner el tablero al día;
	// cac no la mueve (command-and-control-295).
	Shipped *ReleaseRef `json:"shipped,omitempty"`
	// Keys: las claves de fuera que la tarea nombra en su título o su
	// descripción (`PROTEUS-224` de Jira, en la línea **Referencias**). Con
	// ellas el hook `cac-prompt` trae su «dónde quedó» cuando el prompt nombra
	// el ticket y no la tarea (command-and-control-319). Sólo en `InProgress`.
	Keys []string `json:"keys,omitempty"`
	// OpenRequests: sus pedidos abiertos a una persona (domain/request.go).
	OpenRequests *TaskOpenRequests `json:"openRequests,omitempty"`
}

// externalKey: una clave de tracker en mayúsculas, `PROTEUS-224`. Una ref de
// cac (`proteus-12`) va en minúsculas y no casa: son números distintos.
var externalKey = regexp.MustCompile(`\b[A-Z][A-Z0-9]{1,15}-[0-9]{1,7}\b`)

// MaxExternalKeys: una descripción que pega un informe entero no infla el mapa.
const MaxExternalKeys = 10

// ExternalKeys: las claves de fuera de un texto, sin repetir y en orden.
func ExternalKeys(texts ...string) []string {
	var out []string
	seen := map[string]bool{}
	for _, t := range texts {
		for _, k := range externalKey.FindAllString(t, -1) {
			if !seen[k] {
				seen[k] = true
				out = append(out, k)
				if len(out) == MaxExternalKeys {
					return out
				}
			}
		}
	}
	return out
}

// Límites del mapa: lo que pasa de aquí se recorta y se dice en `Truncated`.
// Un mapa que no cabe en el contexto de un agente es el problema que resuelve.
const (
	ContextMaxHeadingLevel = 3
	ContextMaxPagesPerDoc  = 40
	ContextMaxDecisions    = 15
	ContextMaxIncidents    = 15
	ContextMaxRepoDocs     = 80
	ContextMaxInProgress   = 30
)
