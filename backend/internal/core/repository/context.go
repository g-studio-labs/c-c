package repository

import (
	"sort"
	"time"

	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// ContextRepository: las consultas del mapa de contexto (domain.ContextMap).
// Una por cada cosa que se junta, nunca una por nodo: un espacio con treinta
// listas serían treinta idas a la base por pestaña.
type ContextRepository struct{ db *gorm.DB }

func NewContextRepository(db *gorm.DB) *ContextRepository { return &ContextRepository{db: db} }

// ContextDocRow: un documento de un nodo, con lo que hace falta para buscar
// sus pestañas, páginas y decisiones.
type ContextDocRow struct {
	ID        string
	OwnerKind domain.DocOwnerKind
	OwnerID   string
}

func (r *ContextRepository) Docs(orgID string, ownerIDs []string) ([]ContextDocRow, error) {
	var rows []ContextDocRow
	if len(ownerIDs) == 0 {
		return rows, nil
	}
	err := r.db.Table("docs").Select("id, owner_kind, owner_id").
		Where("org_id = ? AND owner_id IN ?", orgID, ownerIDs).Scan(&rows).Error
	return rows, err
}

// ContextTabRow: el cuerpo de una pestaña. Se lee entero aquí, en el servidor,
// para sacar sus títulos: lo que viaja al agente son los títulos.
type ContextTabRow struct {
	DocID string
	Key   domain.DocTabKey
	Body  string
}

func (r *ContextRepository) Tabs(docIDs []string) ([]ContextTabRow, error) {
	var rows []ContextTabRow
	if len(docIDs) == 0 {
		return rows, nil
	}
	err := r.db.Table("doc_tabs").Select("doc_id, key, body").
		Where("doc_id IN ? AND body <> ''", docIDs).Scan(&rows).Error
	return rows, err
}

type ContextPageRow struct {
	DocID    string
	ID       string
	Title    string
	ParentID *string
	MirrorOf string
}

// Pages: las páginas fuera de la papelera, en el orden del árbol, y de cada
// una si es copia de un `.md` atado al espacio (mismo texto): manda el repo.
func (r *ContextRepository) Pages(docIDs []string, orgID, spaceID string) ([]ContextPageRow, error) {
	var rows []ContextPageRow
	if len(docIDs) == 0 {
		return rows, nil
	}
	err := r.db.Table("doc_pages p").
		Select(`p.doc_id, p.id, p.title, p.parent_id,
			COALESCE((SELECT rd.id FROM repo_docs rd JOIN git_hub_repos gr ON gr.repo_id = rd.repo_id AND gr.org_id = rd.org_id
			          WHERE rd.org_id = ? AND gr.space_id = ? AND gr.show_docs AND rd.body <> '' AND md5(rd.body) = md5(p.body)
			          LIMIT 1), '') AS mirror_of`, orgID, spaceID).
		Where("p.doc_id IN ? AND p.deleted_at IS NULL", docIDs).
		Order("p.rank ASC, p.created_at ASC").Scan(&rows).Error
	return rows, err
}

type ContextDecisionRow struct {
	DocID     string
	ID        string
	Title     string
	Tag       string
	DecidedAt time.Time
}

// Decisions: las vigentes, las más recientes primero; el servicio se queda con
// las primeras de cada documento. Una sustituida (`supersedes_id` de otra
// apunta a ella) no sale: el mapa dice lo que vale hoy.
func (r *ContextRepository) Decisions(docIDs []string) ([]ContextDecisionRow, error) {
	var rows []ContextDecisionRow
	if len(docIDs) == 0 {
		return rows, nil
	}
	err := r.db.Table("decisions d").Select("d.doc_id, d.id, d.title, d.tag, d.decided_at").
		Where("d.doc_id IN ? AND NOT EXISTS (SELECT 1 FROM decisions n WHERE n.supersedes_id = d.id)", docIDs).
		Order("d.decided_at DESC").Scan(&rows).Error
	return rows, err
}

// RepoDocs: los markdown de los repos atados al espacio que los enseñan, como
// los lista `RepoDocsForSpace`. Uno más del límite, para saber si se recortó.
func (r *ContextRepository) RepoDocs(orgID, spaceID string, limit int) ([]domain.ContextRepoDoc, error) {
	var rows []domain.ContextRepoDoc
	err := r.repoDocs(orgID, spaceID).Order("gr.full_name, rd.path").Limit(limit + 1).Scan(&rows).Error
	return rows, err
}

func (r *ContextRepository) repoDocs(orgID, spaceID string) *gorm.DB {
	return r.db.Table("repo_docs rd").
		Select("rd.id, gr.full_name AS repo, rd.path, rd.title, length(rd.body) AS chars, rd.updated_at").
		Joins("JOIN git_hub_repos gr ON gr.repo_id = rd.repo_id AND gr.org_id = rd.org_id").
		Where("rd.org_id = ? AND gr.space_id = ? AND gr.show_docs", orgID, spaceID)
}

// ChangedRepoDocs: los .md del espacio que cambiaron desde `since`.
func (r *ContextRepository) ChangedRepoDocs(orgID, spaceID string, since time.Time) ([]domain.ContextRepoDoc, error) {
	rows := []domain.ContextRepoDoc{}
	err := r.repoDocs(orgID, spaceID).Where("rd.updated_at > ?", since).Order("rd.updated_at DESC").Scan(&rows).Error
	return rows, err
}

// InProgress: las tareas en «en curso» de cualquier lista del espacio, sin
// subtareas ni archivadas, lo más reciente primero. Uno más del límite.
func (r *ContextRepository) InProgress(spaceID string, limit int) ([]domain.ContextTask, error) {
	return r.tasks(r.db.Where("space_id = ? AND status = ?", spaceID, domain.ReportInProgress).Limit(limit+1), false, true)
}

// ChangedTasks: las tareas del espacio tocadas desde `since` (estado, texto,
// handoff…), con su estado, lo más reciente primero.
func (r *ContextRepository) ChangedTasks(spaceID string, since time.Time, limit int) ([]domain.ContextTask, error) {
	return r.tasks(r.db.Where("space_id = ? AND updated_at > ?", spaceID, since).Limit(limit+1), true, false)
}

// tasks: lo que InProgress y ChangedTasks tienen en común: sin subtareas ni
// archivadas, lo más reciente primero. Una fila propia: GORM no sabe leer en
// un struct con un `[]string` (los responsables), que se rellenan después.
func (r *ContextRepository) tasks(q *gorm.DB, withStatus, withKeys bool) ([]domain.ContextTask, error) {
	type row struct {
		ID, Title, ListID, ProjectID, Handoff, HandoffByID, Status, Description                string
		HandoffVia, HandoffAgentName, HandoffAgentRole, HandoffAgentModel, HandoffAgentSession string
		Seq                                                                                    int
		UpdatedAt                                                                              time.Time
		HandoffAt                                                                              *time.Time
	}
	var rows []row
	err := q.Table("items").
		Select("id, seq, title, list_id, project_id, status, updated_at, handoff, handoff_at, handoff_by_id, description, " +
			"COALESCE(handoff_via, '') AS handoff_via, COALESCE(handoff_agent_name, '') AS handoff_agent_name, COALESCE(handoff_agent_role, '') AS handoff_agent_role, " +
			"COALESCE(handoff_agent_model, '') AS handoff_agent_model, COALESCE(handoff_agent_session, '') AS handoff_agent_session").
		Where("parent_id IS NULL AND archived_at IS NULL AND deleted_at IS NULL").
		Order("updated_at DESC").Scan(&rows).Error
	out := make([]domain.ContextTask, len(rows))
	for i, x := range rows {
		out[i] = domain.ContextTask{
			ID: x.ID, Seq: x.Seq, Title: x.Title, ListID: x.ListID, ProjectID: x.ProjectID, UpdatedAt: x.UpdatedAt,
			Handoff: x.Handoff, HandoffAt: x.HandoffAt, HandoffByID: x.HandoffByID, HandoffVia: x.HandoffVia,
			HandoffStamp: domain.AgentStamp{Name: x.HandoffAgentName, Role: x.HandoffAgentRole, Model: x.HandoffAgentModel, Session: x.HandoffAgentSession},
		}
		if withStatus {
			out[i].Status = x.Status
		}
		if withKeys {
			out[i].Keys = domain.ExternalKeys(x.Title, x.Description)
		}
	}
	return out, err
}

// ChangedDecisions: las apuntadas desde `since`, también las que sustituyen
// a otra: apuntar una es un cambio.
func (r *ContextRepository) ChangedDecisions(docIDs []string, since time.Time) ([]ContextDecisionRow, error) {
	rows := []ContextDecisionRow{}
	if len(docIDs) == 0 {
		return rows, nil
	}
	err := r.db.Table("decisions d").Select("d.doc_id, d.id, d.title, d.tag, d.decided_at").
		Where("d.doc_id IN ? AND d.decided_at > ?", docIDs, since).
		Order("d.decided_at DESC").Scan(&rows).Error
	return rows, err
}

// ContextChangedDocRow: una pestaña (Key) o una página (PageID) editada.
type ContextChangedDocRow struct {
	DocID     string
	Key       domain.DocTabKey
	PageID    string
	PageTitle string
	UpdatedAt time.Time
}

// ChangedDocs: pestañas con texto y páginas vivas editadas desde `since`.
func (r *ContextRepository) ChangedDocs(docIDs []string, since time.Time) ([]ContextChangedDocRow, error) {
	rows := []ContextChangedDocRow{}
	if len(docIDs) == 0 {
		return rows, nil
	}
	var tabs []ContextChangedDocRow
	if err := r.db.Table("doc_tabs").Select("doc_id, key, updated_at").
		Where("doc_id IN ? AND body <> '' AND updated_at > ?", docIDs, since).Scan(&tabs).Error; err != nil {
		return rows, err
	}
	var pages []ContextChangedDocRow
	if err := r.db.Table("doc_pages").Select("doc_id, id AS page_id, title AS page_title, updated_at").
		Where("doc_id IN ? AND deleted_at IS NULL AND updated_at > ?", docIDs, since).Scan(&pages).Error; err != nil {
		return rows, err
	}
	rows = append(rows, tabs...)
	rows = append(rows, pages...)
	sort.SliceStable(rows, func(i, j int) bool { return rows[i].UpdatedAt.After(rows[j].UpdatedAt) })
	return rows, nil
}

// OpenBlockersOf: de cada tarea, las tareas **abiertas** de las que depende.
func (r *ContextRepository) OpenBlockersOf(itemIDs []string) (map[string][]BlockerRow, error) {
	out := map[string][]BlockerRow{}
	if len(itemIDs) == 0 {
		return out, nil
	}
	type row struct {
		BlockerRow
		ItemID string
	}
	var rows []row
	err := r.db.Table("item_blocks b").
		Select("b.item_id, i.id, i.title, i.space_id, i.project_id, i.seq, i.status").
		Joins("JOIN items i ON i.id = b.blocked_by_id AND i.deleted_at IS NULL").
		Where("b.item_id IN ? AND i.status IN ?", itemIDs, []domain.ReportStatus{domain.ReportPending, domain.ReportInProgress}).
		Scan(&rows).Error
	for _, x := range rows {
		out[x.ItemID] = append(out[x.ItemID], x.BlockerRow)
	}
	return out, err
}

// Ready: lo abierto («pendiente») del espacio que no espera a ninguna tarea
// abierta: por dónde se puede empezar. Lo más reciente primero. Uno más del
// límite.
func (r *ContextRepository) Ready(spaceID string, limit int) ([]domain.ContextTask, error) {
	return r.tasks(r.db.Where("space_id = ? AND status = ?", spaceID, domain.ReportPending).
		Where(`NOT EXISTS (SELECT 1 FROM item_blocks b JOIN items x ON x.id = b.blocked_by_id
			WHERE b.item_id = items.id AND x.deleted_at IS NULL AND x.status IN ('pending', 'in_progress'))`).
		Limit(limit+1), true, false)
}

// AssigneesOf: los usuarios (por `username`, que es como se nombran en el MCP)
// responsables de cada tarea, en una consulta para todas.
func (r *ContextRepository) AssigneesOf(itemIDs []string) (map[string][]string, error) {
	out := map[string][]string{}
	if len(itemIDs) == 0 {
		return out, nil
	}
	type row struct{ ItemID, Username string }
	var rows []row
	err := r.db.Table("item_assignees a").Select("a.item_id, u.username").
		Joins("JOIN users u ON u.id = a.user_id").
		Where("a.item_id IN ?", itemIDs).Order("a.primary DESC, u.username").Scan(&rows).Error
	for _, x := range rows {
		out[x.ItemID] = append(out[x.ItemID], x.Username)
	}
	return out, err
}

// DisplayName: cómo se llama una persona (por `nombreVisible`); vacío si no
// existe.
func (r *ContextRepository) DisplayName(userID string) string {
	var name string
	r.db.Table("users").Select(nombreVisible).Where("id = ?", userID).Scan(&name)
	return name
}

// OrgName: el nombre de la organización, para que el agente sepa dónde está.
func (r *ContextRepository) OrgName(orgID string) string {
	var name string
	r.db.Table("organizations").Select("name").Where("id = ?", orgID).Scan(&name)
	return name
}

// ContextSection: una sección viva de una pestaña, para el mapa.
type ContextSection struct {
	ID, Heading string
	Decisions   []string
}

// TabSections: las secciones vivas de las pestañas de unos documentos, por
// "docID|pestaña" y su puesto, con sus decisiones vigentes.
func (r *ContextRepository) TabSections(docIDs []string) (map[string]map[int]ContextSection, error) {
	out := map[string]map[int]ContextSection{}
	if len(docIDs) == 0 {
		return out, nil
	}
	var rows []domain.DocSection
	if err := r.db.Where("doc_id IN ? AND page_id IS NULL AND removed_at IS NULL", docIDs).
		Find(&rows).Error; err != nil {
		return nil, err
	}
	ids := make([]string, len(rows))
	for i, s := range rows {
		ids[i] = s.ID
	}
	decisions, err := NewDocRepository(r.db).SectionDecisions(ids)
	if err != nil {
		return nil, err
	}
	for _, s := range rows {
		k := s.DocID + "|" + string(s.Tab)
		if out[k] == nil {
			out[k] = map[int]ContextSection{}
		}
		c := ContextSection{ID: s.ID, Heading: s.Heading}
		for _, d := range decisions[s.ID] {
			c.Decisions = append(c.Decisions, d.ID)
		}
		out[k][s.Ordinal] = c
	}
	return out, nil
}
