package repository

import (
	"log"
	"slices"
	"strconv"
	"strings"
	"time"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// refSources: en qué orden se guardan las partes de una cosa. La primera que
// cita una clave no tapa a las demás: la misma URL en la descripción y en el
// hilo son dos filas, y la búsqueda se queda con la mejor.
var refSources = []domain.ExternalRefSource{domain.RefInTitle, domain.RefInDescription, domain.RefInComment, domain.RefInBody}

// SyncExternalRefs deja en `external_refs` lo que cada parte del texto de una
// cosa cita de fuera (domain.ExtractExternalRefs) y quita lo que ya no cita.
// Sin org (la cosa ya no existe o se borró), sólo quita. Como SyncTextLinks,
// nunca falla hacia fuera: una ref de menos no puede tirar un guardado.
func SyncExternalRefs(db *gorm.DB, orgID string, kind domain.EntityKind, id string, parts map[domain.ExternalRefSource]string) {
	if id == "" {
		return
	}
	var rows []domain.ExternalRef
	if orgID != "" {
		for _, src := range refSources {
			for _, r := range domain.ExtractExternalRefs(parts[src]) {
				if !r.Fits() {
					continue
				}
				r.FromKind, r.FromID, r.Source, r.OrgID, r.Version = kind, id, src, orgID, domain.ExternalRefsVersion
				rows = append(rows, r)
			}
		}
	}
	err := db.Transaction(func(tx *gorm.DB) error {
		if err := tx.Where("from_kind = ? AND from_id = ?", kind, id).Delete(&domain.ExternalRef{}).Error; err != nil {
			return err
		}
		if len(rows) == 0 {
			return nil
		}
		// Dos arranques rellenando a la vez escriben las mismas filas.
		return tx.Clauses(clause.OnConflict{DoNothing: true}).Create(&rows).Error
	})
	if err != nil {
		log.Printf("external refs: no se pudieron guardar las de %s %s: %v", kind, id, err)
	}
}

// syncExternalRefsOnly: syncText sin tocar `links`, para el relleno.
func syncExternalRefsOnly(db *gorm.DB, kind domain.EntityKind, id string) {
	_, parts, ok := textOf(db, kind, id)
	if !ok {
		return
	}
	SyncExternalRefs(db, NewGraphRepository(db).OrgOf(kind, id), kind, id, parts)
}

// ExternalRefBackfill: qué versión del extractor ya pasó por todo lo
// guardado. Una fila por versión; sin la de ExternalRefsVersion, el arranque
// rellena.
type ExternalRefBackfill struct {
	Version int       `gorm:"primaryKey;autoIncrement:false"`
	DoneAt  time.Time `gorm:"not null"`
}

func (ExternalRefBackfill) TableName() string { return "external_ref_backfills" }

// externalRefBatch: cuántas cosas se leen por vuelta del relleno.
const externalRefBatch = 500

// BackfillExternalRefs rellena `external_refs` con lo que ya estaba escrito
// cuando nació, o cuando cambió el extractor (ExternalRefsVersion). En
// segundo plano y por lotes, de id en id para no leer la tabla entera de una
// vez. Correrlo dos veces no cambia nada: cada cosa se reescribe entera, y la
// marca de la versión se pone al final, así que uno cortado a medias vuelve a
// empezar en el siguiente arranque.
func BackfillExternalRefs(db *gorm.DB) {
	if err := db.AutoMigrate(&ExternalRefBackfill{}); err != nil {
		log.Printf("external refs: sin tabla de relleno: %v", err)
		return
	}
	var done int64
	if db.Model(&ExternalRefBackfill{}).Where("version = ?", domain.ExternalRefsVersion).Count(&done); done > 0 {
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
				after, externalRefBatch).Scan(&ids).Error; err != nil {
				log.Printf("external refs: relleno de %s cortado: %v", x.table, err)
				return
			}
			for _, id := range ids {
				syncExternalRefsOnly(db, x.kind, id)
			}
			if len(ids) < externalRefBatch {
				break
			}
			after = ids[len(ids)-1]
		}
	}
	db.Clauses(clause.OnConflict{DoNothing: true}).Create(&ExternalRefBackfill{Version: domain.ExternalRefsVersion, DoneAt: time.Now()})
}

// RefHits: lo que cita esas referencias en la org, tareas y documentación
// aparte, como el resto de la búsqueda.
//
// Las tareas van así: primero la que **es** ese to-do de Basecamp
// (`basecamp_links`), luego las que lo citan en el título, en la descripción
// y en el hilo. `MatchedIn` dice dónde, y nunca hay fragmento: el de un
// comentario es justo lo que no sale de su hilo, y el de la descripción ya lo
// pone la búsqueda de texto si también la encuentra.
func (r *SearchRepository) RefHits(refs []domain.RefQuery, orgID string, limit int) (tasks, docs []domain.SearchHit) {
	tasks, docs = []domain.SearchHit{}, []domain.SearchHit{}
	if orgID == "" || len(refs) == 0 {
		return
	}
	cond, args, keys, ext := refConds(refs)
	args = append([]any{orgID}, args...)
	type row struct {
		FromKind domain.EntityKind
		FromID   string
		Source   domain.ExternalRefSource
	}
	var rows []row
	if cond != "" {
		if err := r.db.Raw(`SELECT from_kind, from_id, source FROM external_refs WHERE org_id = ? AND (`+
			cond+`)`, args...).Scan(&rows).Error; err != nil {
			return
		}
	}

	// La mejor parte de cada cosa.
	best := map[domain.EntityRef]domain.ExternalRefSource{}
	for _, x := range rows {
		k := domain.EntityRef{Kind: x.FromKind, ID: x.FromID}
		if cur, ok := best[k]; !ok || domain.RefSourceRank[x.Source] < domain.RefSourceRank[cur] {
			best[k] = x.Source
		}
	}

	// La tarea que es ese to-do: por su enlace, aunque su texto no lo cite.
	linked := map[string]bool{}
	for _, id := range linkedTasks(r.db, []string{orgID}, keys, ext) {
		linked[id] = true
	}

	var taskIDs []string
	for k := range best {
		if k.Kind == domain.EntityTask {
			taskIDs = append(taskIDs, k.ID)
		}
	}
	for id := range linked {
		if _, ok := best[domain.EntityRef{Kind: domain.EntityTask, ID: id}]; !ok {
			taskIDs = append(taskIDs, id)
		}
	}
	if len(taskIDs) > 0 {
		type trow struct {
			ID, Title, ListName string
			UpdatedAt           time.Time
		}
		var trows []trow
		r.db.Raw(`SELECT t.id, t.title, l.name AS list_name, t.updated_at FROM items t JOIN task_lists l ON l.id = t.list_id
			WHERE t.id IN ? AND t.org_id = ? AND t.deleted_at IS NULL AND t.archived_at IS NULL`, taskIDs, orgID).Scan(&trows)
		rank := func(id string) int {
			if linked[id] {
				return -1
			}
			return domain.RefSourceRank[best[domain.EntityRef{Kind: domain.EntityTask, ID: id}]]
		}
		slices.SortStableFunc(trows, func(a, b trow) int {
			if ra, rb := rank(a.ID), rank(b.ID); ra != rb {
				return ra - rb
			}
			return b.UpdatedAt.Compare(a.UpdatedAt)
		})
		for _, x := range trows {
			in := domain.MatchedLinked
			if src, ok := best[domain.EntityRef{Kind: domain.EntityTask, ID: x.ID}]; ok {
				in = domain.MatchedIn(src)
			}
			tasks = append(tasks, domain.SearchHit{Kind: domain.SearchTask, ID: x.ID, Title: x.Title, Where: x.ListName,
				Link: "/tasks?task=" + x.ID, MatchedIn: in})
			if len(tasks) == limit {
				break
			}
		}
		tasks = r.withParents(tasks)
	}

	for k := range best {
		var hit *domain.SearchHit
		switch k.Kind {
		case domain.EntityTab:
			hit = r.tabHit(k.ID, orgID)
		case domain.EntityPage, domain.EntityDecision, domain.EntityIncident:
			if _, _, d := r.ByID(k.ID, orgID, ""); len(d) > 0 {
				hit = &d[0]
			}
		}
		if hit != nil {
			hit.MatchedIn = domain.MatchedDoc
			docs = append(docs, *hit)
		}
	}
	slices.SortStableFunc(docs, func(a, b domain.SearchHit) int { return strings.Compare(a.Title+a.ID, b.Title+b.ID) })
	if len(docs) > limit {
		docs = docs[:limit]
	}
	return
}

// refConds: la condición sobre `external_refs` que casa con alguna de las
// referencias, sus argumentos, y las claves y los ids sueltos que lleva.
func refConds(refs []domain.RefQuery) (cond string, args []any, keys, ext []string) {
	var conds []string
	for _, q := range refs {
		if q.Key != "" {
			keys = append(keys, q.Key)
		}
		if q.ExtID == "" {
			continue
		}
		if q.Prefix {
			// Un sha corto y el largo son el mismo commit, en los dos sentidos.
			conds = append(conds, `(provider = 'github' AND length(ext_id) >= 7 AND (ext_id LIKE ? OR ? LIKE ext_id || '%'))`)
			args = append(args, q.ExtID+"%", q.ExtID)
		} else {
			ext = append(ext, q.ExtID)
		}
	}
	if len(keys) > 0 {
		conds = append(conds, "key IN ?")
		args = append(args, keys)
	}
	if len(ext) > 0 {
		conds = append(conds, "ext_id IN ?")
		args = append(args, ext)
	}
	return strings.Join(conds, " OR "), args, keys, ext
}

// linkedTasks: las tareas enlazadas a esos to-dos de Basecamp
// (`basecamp_links`), por las claves `basecamp:<id>` o los ids sueltos.
func linkedTasks(db *gorm.DB, orgIDs, keys, ext []string) []string {
	var recordings []int64
	for _, id := range append(slices.Clone(ext), basecampIDs(keys)...) {
		if n, err := strconv.ParseInt(id, 10, 64); err == nil {
			recordings = append(recordings, n)
		}
	}
	var ids []string
	if len(recordings) > 0 {
		db.Raw(`SELECT item_id FROM basecamp_links WHERE org_id IN ? AND recording_id IN ?`, orgIDs, recordings).Scan(&ids)
	}
	return ids
}

// FindByCitedRef: las tareas vivas de esas organizaciones que **son** lo que
// nombran esas referencias o lo citan. Como FindByExternalKey, el primer
// grupo que no esté vacío: la enlazada a ese to-do; si no hay, las que lo
// citan en el título; luego en la descripción; luego en el hilo.
func (r *TaskRepository) FindByCitedRef(orgIDs []string, refs []domain.RefQuery) ([]domain.Task, error) {
	out := []domain.Task{}
	cond, args, keys, ext := refConds(refs)
	if len(orgIDs) == 0 || cond == "" {
		return out, nil
	}
	alive := "items.org_id IN ? AND items.deleted_at IS NULL AND items.archived_at IS NULL"
	order := "CASE WHEN items.status IN ('resolved', 'closed') THEN 1 ELSE 0 END, items.updated_at DESC"
	if ids := linkedTasks(r.db, orgIDs, keys, ext); len(ids) > 0 {
		if err := r.db.Where("items.id IN ? AND "+alive, ids, orgIDs).Order(order).Find(&out).Error; err != nil || len(out) > 0 {
			return out, err
		}
	}
	for _, src := range []domain.ExternalRefSource{domain.RefInTitle, domain.RefInDescription, domain.RefInComment} {
		q := append([]any{orgIDs, src}, args...)
		err := r.db.Where(`items.id IN (SELECT from_id FROM external_refs WHERE from_kind = 'task' AND org_id IN ? AND source = ? AND (`+
			cond+`))`, q...).Where(alive, orgIDs).Order(order).Find(&out).Error
		if err != nil || len(out) > 0 {
			return out, err
		}
	}
	return out, nil
}

// basecampIDs: el id de las claves `basecamp:<id>`.
func basecampIDs(keys []string) []string {
	var out []string
	for _, k := range keys {
		if id, ok := strings.CutPrefix(k, "basecamp:"); ok {
			out = append(out, id)
		}
	}
	return out
}

// tabHit: el acierto de una pestaña de la portada de un nodo, en su org.
func (r *SearchRepository) tabHit(id, orgID string) *domain.SearchHit {
	var rows []struct{ OwnerKind, OwnerID, Key, Name string }
	r.db.Raw(`SELECT d.owner_kind, d.owner_id, t.key, COALESCE(sp.name, f.name, l.name, '') AS name
		FROM doc_tabs t JOIN docs d ON d.id = t.doc_id
		LEFT JOIN task_spaces sp ON d.owner_kind = 'space' AND sp.id = d.owner_id
		LEFT JOIN task_folders f ON d.owner_kind = 'folder' AND f.id = d.owner_id
		LEFT JOIN task_lists l ON d.owner_kind = 'list' AND l.id = d.owner_id
		WHERE t.id = ? AND d.org_id = ?`, id, orgID).Scan(&rows)
	if len(rows) == 0 {
		return nil
	}
	x := rows[0]
	return &domain.SearchHit{Kind: domain.SearchDoc, ID: x.OwnerID, Title: x.Name, Where: x.Key, Tab: x.Key,
		OwnerKind: x.OwnerKind, OwnerID: x.OwnerID, Link: "/tasks?doc=" + x.OwnerKind + ":" + x.OwnerID + "&tab=" + x.Key}
}
