package repository

import (
	"log"
	"time"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// Lo que el texto de cada cosa nombra se guarda al escribirla (ver
// GraphRepository.SyncTextLinks). Los guardados de abajo envuelven a los de
// siempre (`…Raw`) y, si salen bien, recalculan los enlaces con el **mismo**
// manejador de base: dentro de una transacción ve sus propias filas.
// Un enlace de menos no tira un guardado: SyncTextLinks nunca falla hacia fuera.

// syncText recalcula lo que nombra una cosa, leyendo su texto de la base: las
// aristas de `links` y las referencias de fuera (`external_refs`).
func syncText(db *gorm.DB, kind domain.EntityKind, id string) {
	if id == "" {
		return
	}
	text, parts, ok := textOf(db, kind, id)
	if !ok {
		return
	}
	g := NewGraphRepository(db)
	org := g.OrgOf(kind, id)
	g.SyncTextLinks(org, kind, id, text)
	SyncExternalRefs(db, org, kind, id, parts)
}

// textOf: el texto de una cosa para sus enlaces, y sus partes para las
// referencias de fuera.
func textOf(db *gorm.DB, kind domain.EntityKind, id string) (string, map[domain.ExternalRefSource]string, bool) {
	var text string
	parts := map[domain.ExternalRefSource]string{}
	switch kind {
	case domain.EntityTask:
		// La descripción y lo que dice el hilo (sin las notas de commits de
		// GitHub, que nombran la tarea a sí misma): para cac, lo que el hilo de
		// una tarea nombra lo nombra la tarea. Las referencias de fuera, por
		// separado: citar un to-do en la descripción no es lo mismo que
		// mencionarlo en el hilo, y la búsqueda las ordena así.
		var t struct{ Title, Description, Thread string }
		db.Raw(`SELECT i.title, COALESCE(i.description, '') AS description,
			COALESCE((SELECT string_agg(c.body, ' ') FROM item_comments c
			WHERE c.item_id = i.id AND c.deleted_at IS NULL AND COALESCE(c.source_key, '') = ''), '') AS thread
			FROM items i WHERE i.id = ?`, id).Scan(&t)
		text = t.Description + " " + t.Thread
		parts[domain.RefInTitle], parts[domain.RefInDescription], parts[domain.RefInComment] = t.Title, t.Description, t.Thread
	case domain.EntityPage:
		var p struct{ Title, Body string }
		db.Raw(`SELECT COALESCE(title, '') AS title, COALESCE(body, '') AS body FROM doc_pages WHERE id = ?`, id).Scan(&p)
		text = p.Body
		parts[domain.RefInBody] = p.Title + " " + p.Body
	case domain.EntityTab:
		db.Raw(`SELECT COALESCE(body, '') FROM doc_tabs WHERE id = ?`, id).Scan(&text)
		parts[domain.RefInBody] = text
	case domain.EntityDecision:
		db.Raw(`SELECT title || ' ' || COALESCE(body, '') FROM decisions WHERE id = ?`, id).Scan(&text)
		parts[domain.RefInBody] = text
	case domain.EntityIncident:
		db.Raw(`SELECT title || ' ' || COALESCE(body, '') FROM incidents WHERE id = ?`, id).Scan(&text)
		parts[domain.RefInBody] = text
	default:
		return "", nil, false
	}
	return text, parts, true
}

func syncTabText(db *gorm.DB, d *domain.Doc, key domain.DocTabKey) {
	if d == nil {
		return
	}
	var id string
	db.Raw(`SELECT id FROM doc_tabs WHERE doc_id = ? AND key = ?`, d.ID, key).Scan(&id)
	syncText(db, domain.EntityTab, id)
}

func (r *DocRepository) SaveTabRenaming(orgID string, kind domain.DocOwnerKind, ownerID string,
	key domain.DocTabKey, body, userID string, renames map[string]string) (*domain.Doc, error) {
	d, err := r.saveTabRenamingRaw(orgID, kind, ownerID, key, body, userID, renames)
	if err == nil {
		syncTabText(r.db, d, key)
	}
	return d, err
}

func (r *DocRepository) AppendTab(orgID string, kind domain.DocOwnerKind, ownerID string,
	key domain.DocTabKey, texto, userID string) (*domain.Doc, error) {
	d, err := r.appendTabRaw(orgID, kind, ownerID, key, texto, userID)
	if err == nil {
		syncTabText(r.db, d, key)
	}
	return d, err
}

func (r *DocRepository) AppendTabSection(orgID string, kind domain.DocOwnerKind, ownerID string,
	key domain.DocTabKey, section, texto, userID string) (*domain.Doc, error) {
	d, err := r.appendTabSectionRaw(orgID, kind, ownerID, key, section, texto, userID)
	if err == nil {
		syncTabText(r.db, d, key)
	}
	return d, err
}

func (r *DocRepository) AddDecision(d *domain.Decision) (*domain.Decision, error) {
	out, err := r.addDecisionRaw(d)
	if err == nil && out != nil {
		syncText(r.db, domain.EntityDecision, out.ID)
	}
	return out, err
}

func (r *DocRepository) CreatePage(orgID string, kind domain.DocOwnerKind, ownerID string,
	req domain.CreateDocPageRequest, userID string) (*domain.DocPage, error) {
	p, err := r.createPageRaw(orgID, kind, ownerID, req, userID)
	if err == nil && p != nil {
		syncText(r.db, domain.EntityPage, p.ID)
	}
	return p, err
}

func (r *DocRepository) SavePageRenaming(p *domain.DocPage, title, body *string, userID string, renames map[string]string) error {
	return r.SavePageWithTargets(p, title, body, userID, renames, nil)
}

// SavePageWithTargets: SavePageRenaming con los destinos ocultos de los puntos
// (command-and-control-577, D3), escritos en la misma transacción.
func (r *DocRepository) SavePageWithTargets(p *domain.DocPage, title, body *string, userID string, renames, targets map[string]string) error {
	err := r.savePageRenamingRaw(p, title, body, userID, renames, targets)
	if err == nil {
		syncText(r.db, domain.EntityPage, p.ID)
		// Si es el registro de reglas de un espacio, sus secciones cambiaron.
		resyncRulesOfPage(r.db, p.ID)
	}
	return err
}

func (r *DocRepository) AppendPage(pageID, texto, userID string) error {
	err := r.appendPageRaw(pageID, texto, userID)
	if err == nil {
		syncText(r.db, domain.EntityPage, pageID)
		resyncRulesOfPage(r.db, pageID)
	}
	return err
}

func (r *IncidentRepository) Create(in *domain.Incident, serverIDs, areas []string,
	commits []domain.IncidentCommit, guards []string) error {
	err := r.createRaw(in, serverIDs, areas, commits, guards)
	if err == nil {
		syncText(r.db, domain.EntityIncident, in.ID)
	}
	return err
}

func (r *TaskRepository) CreateTask(t *domain.Task, spaceID string) error {
	err := r.createTaskRaw(t, spaceID)
	if err == nil {
		syncText(r.db, domain.EntityTask, t.ID)
		syncTaskKeys(r.db, t.ID)
	}
	return err
}

func (r *TaskRepository) UpdateTask(id string, fields map[string]any) error {
	err := r.updateTaskRaw(id, fields)
	_, body := fields["description"]
	_, title := fields["title"]
	// El título también cita (una tarea que se llama como su to-do).
	if err == nil && (body || title) {
		syncText(r.db, domain.EntityTask, id)
	}
	// Las claves de fuera salen del título y de la descripción.
	if err == nil && (body || title) {
		syncTaskKeys(r.db, id)
	}
	return err
}

func (r *TaskRepository) CreateComment(c *domain.TaskComment) error {
	err := r.createCommentRaw(c)
	if err == nil {
		syncText(r.db, domain.EntityTask, c.ItemID)
	}
	return err
}

func (r *TaskRepository) UpdateComment(id, body string) error {
	err := r.updateCommentRaw(id, body)
	if err == nil {
		var item string
		r.db.Raw(`SELECT item_id FROM item_comments WHERE id = ?`, id).Scan(&item)
		syncText(r.db, domain.EntityTask, item)
	}
	return err
}

// DeleteComment: lo que el comentario citaba deja de citarlo la tarea.
func (r *TaskRepository) DeleteComment(id string) error {
	item := commentItem(r.db, id)
	err := r.deleteCommentRaw(id)
	if err == nil {
		syncText(r.db, domain.EntityTask, item)
	}
	return err
}

// Los comentarios que entran por la API de reportes (el equipo, y quien
// reporta por /ingest) van a la misma tabla que los de una tarea, así que
// cuentan igual para lo que la tarea nombra.

func (r *ReportRepository) CreateComment(c *domain.ReportComment) error {
	err := r.createCommentRaw(c)
	if err == nil {
		syncText(r.db, domain.EntityTask, c.ItemID)
	}
	return err
}

func (r *ReportRepository) ApplyCommentEdit(commentID, body string, add []domain.ReportImage, removeIDs []string) error {
	err := r.applyCommentEditRaw(commentID, body, add, removeIDs)
	if err == nil {
		syncText(r.db, domain.EntityTask, commentItem(r.db, commentID))
	}
	return err
}

func (r *ReportRepository) DeleteComment(id string) error {
	item := commentItem(r.db, id)
	err := r.deleteCommentRaw(id)
	if err == nil {
		syncText(r.db, domain.EntityTask, item)
	}
	return err
}

func commentItem(db *gorm.DB, commentID string) string {
	var item string
	db.Raw(`SELECT item_id FROM item_comments WHERE id = ?`, commentID).Scan(&item)
	return item
}

// GraphLinksVersion: bump it when what SyncTextLinks extracts changes; the
// boot backfill then rewrites the text links of everything once more.
// 2: tabs and sections as targets, and pages in the trash (command-and-control-685).
const GraphLinksVersion = 2

// GraphLinkBackfill: which extractor version already went over everything.
// Rolling back is dropping `graph_link_backfills`; `graph_links` keeps its shape.
type GraphLinkBackfill struct {
	Version int       `gorm:"primaryKey;autoIncrement:false"`
	DoneAt  time.Time `gorm:"not null"`
}

func (GraphLinkBackfill) TableName() string { return "graph_link_backfills" }

const graphLinkBatch = 500

// syncGraphLinksOnly: syncText without touching `external_refs`.
func syncGraphLinksOnly(db *gorm.DB, kind domain.EntityKind, id string) {
	text, _, ok := textOf(db, kind, id)
	if !ok {
		return
	}
	g := NewGraphRepository(db)
	g.SyncTextLinks(g.OrgOf(kind, id), kind, id, text)
}

// BackfillGraphLinks rewrites the text links of everything already written,
// once per GraphLinksVersion, in batches by id. Each source is rewritten whole
// and the version mark goes last, so a run cut halfway starts over at the next
// boot and running it twice changes nothing.
func BackfillGraphLinks(db *gorm.DB) {
	if err := db.AutoMigrate(&GraphLinkBackfill{}); err != nil {
		log.Printf("graph: no backfill table: %v", err)
		return
	}
	var done int64
	if db.Model(&GraphLinkBackfill{}).Where("version = ?", GraphLinksVersion).Count(&done); done > 0 {
		return
	}
	for _, x := range []struct {
		kind  domain.EntityKind
		table string
		where string
	}{
		{domain.EntityTask, "items", "deleted_at IS NULL"},
		{domain.EntityPage, "doc_pages", "deleted_at IS NULL"},
		{domain.EntityTab, "doc_tabs", "TRUE"},
		{domain.EntityDecision, "decisions", "TRUE"},
		{domain.EntityIncident, "incidents", "TRUE"},
	} {
		after := ""
		for {
			var ids []string
			if err := db.Raw(`SELECT id FROM `+x.table+` WHERE `+x.where+` AND id > ? ORDER BY id LIMIT ?`,
				after, graphLinkBatch).Scan(&ids).Error; err != nil {
				log.Printf("graph: backfill of %s cut: %v", x.table, err)
				return
			}
			for _, id := range ids {
				syncGraphLinksOnly(db, x.kind, id)
			}
			if len(ids) < graphLinkBatch {
				break
			}
			after = ids[len(ids)-1]
		}
	}
	db.Clauses(clause.OnConflict{DoNothing: true}).Create(&GraphLinkBackfill{Version: GraphLinksVersion, DoneAt: time.Now()})
}
