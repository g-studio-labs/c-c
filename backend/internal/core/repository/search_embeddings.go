package repository

import (
	"strconv"
	"strings"
	"sync"

	"github.com/google/uuid"
	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
)

// Semantic search vectors, one row per live doc section plus one "lead" per
// page or tab (command-and-control-690, decision 819a4eed). The table is
// derived: dropping it loses nothing, the filler writes it again.

// Both replicas boot at once; the DDL runs under this lock. Any constant
// works as long as every pod uses the same one.
const searchEmbeddingsDDLLock = 0x5E_A2C4_0690

// One filler round at a time across replicas.
const searchEmbeddingsFillLock = 0x5E_A2C4_0691

// SemanticSearchOff: SEARCH_SEMANTIC=off keeps the table from being created
// and the filler from running. restore.sql of infra/db/pgvector-20261208 asks
// for it before dropping the extension.
func SemanticSearchOff() bool {
	return strings.EqualFold(strings.TrimSpace(GetEnv("SEARCH_SEMANTIC", "")), "off")
}

// EnsureSearchEmbeddings creates search_embeddings when the `vector`
// extension exists. Without it, it warns and returns nil: search stays
// lexical, degraded and never broken. Idempotent.
//
// No btree index on org_id on purpose: the planner would pick it for a small
// org and skip the HNSW, and the iterative_scan test of 692 could no longer
// tell anything.
func EnsureSearchEmbeddings(db *gorm.DB) error {
	// Outside the transaction: as a non-superuser this fails (vector is not
	// trusted), and a failed statement would abort the DDL below.
	_ = db.Exec(`CREATE EXTENSION IF NOT EXISTS vector`).Error
	var n int64
	if err := db.Raw(`SELECT count(*) FROM pg_extension WHERE extname = 'vector'`).Scan(&n).Error; err != nil {
		return err
	}
	if n == 0 {
		lg.Warn("search: no vector extension — semantic search off, lexical only " +
			"(run CREATE EXTENSION vector as a superuser, see infra/db/pgvector-20261208)")
		return nil
	}
	return db.Transaction(func(tx *gorm.DB) error {
		if err := tx.Exec(`SELECT pg_advisory_xact_lock(?)`, searchEmbeddingsDDLLock).Error; err != nil {
			return err
		}
		wantType := "halfvec(" + strconv.Itoa(domain.EmbeddingDims) + ")"
		for _, s := range []string{
			`CREATE TABLE IF NOT EXISTS search_embeddings (
				id          varchar(36) PRIMARY KEY,
				org_id      varchar(36) NOT NULL,
				doc_id      varchar(36) NOT NULL,
				tab         varchar(20) NOT NULL DEFAULT '',
				page_id     varchar(36),
				section_id  varchar(36),
				unit        varchar(16) NOT NULL,
				chunk       smallint    NOT NULL DEFAULT 0,
				model       varchar(80) NOT NULL,
				source_hash char(32)    NOT NULL,
				embedding   ` + wantType + ` NOT NULL,
				created_at  timestamptz NOT NULL DEFAULT now()
			)`,
			`CREATE UNIQUE INDEX IF NOT EXISTS ux_search_embeddings_unit ON search_embeddings
				(doc_id, tab, coalesce(page_id, ''), coalesce(section_id, ''), unit, chunk, model)`,
		} {
			if err := tx.Exec(s).Error; err != nil {
				return err
			}
		}
		// Upgrade stale vector widths (e.g. halfvec(384) from e5-small) so
		// fresh and unmigrated databases never mix dimensions. Incompatible
		// rows are cleared and the filler repopulates them for the active model.
		var colType string
		if err := tx.Raw(`SELECT format_type(a.atttypid, a.atttypmod)
			FROM pg_attribute a
			WHERE a.attrelid = 'search_embeddings'::regclass AND a.attname = 'embedding' AND NOT a.attisdropped`).
			Scan(&colType).Error; err != nil {
			return err
		}
		if colType != "" && colType != wantType {
			lg.Warn("search: migrating search_embeddings.embedding from " + colType + " to " + wantType + " (clearing stale vectors)")
			for _, s := range []string{
				`DROP INDEX IF EXISTS idx_search_embeddings_hnsw`,
				`DELETE FROM search_embeddings`,
				`ALTER TABLE search_embeddings ALTER COLUMN embedding TYPE ` + wantType,
			} {
				if err := tx.Exec(s).Error; err != nil {
					return err
				}
			}
		}
		return tx.Exec(`CREATE INDEX IF NOT EXISTS idx_search_embeddings_hnsw ON search_embeddings
			USING hnsw (embedding halfvec_cosine_ops) WITH (m = 16, ef_construction = 64)`).Error
	})
}

// DropSearchEmbeddings undoes EnsureSearchEmbeddings. The extension stays.
func DropSearchEmbeddings(db *gorm.DB) error {
	return db.Exec(`DROP TABLE IF EXISTS search_embeddings`).Error
}

type EmbeddingRepository struct {
	db    *gorm.DB
	ready *sync.Map
}

func NewEmbeddingRepository(db *gorm.DB) *EmbeddingRepository {
	return &EmbeddingRepository{db: db, ready: &sync.Map{}}
}

// Ready: search_embeddings exists. Without it nobody asks the vector branch.
func (r *EmbeddingRepository) Ready() bool {
	if v, ok := r.ready.Load("search_embeddings"); ok {
		return v.(bool)
	}
	var ok bool
	if err := r.db.Raw(`SELECT to_regclass('search_embeddings') IS NOT NULL`).Scan(&ok).Error; err != nil {
		return false
	}
	r.ready.Store("search_embeddings", ok)
	return ok
}

// WithFillLock runs fn in a transaction holding the fill lock, and reports
// false without running it when another replica holds it. The lock goes with
// the transaction, so it is released on the same connection that took it.
func (r *EmbeddingRepository) WithFillLock(fn func(tx *EmbeddingRepository) error) (bool, error) {
	got := false
	err := r.db.Transaction(func(tx *gorm.DB) error {
		if err := tx.Raw(`SELECT pg_try_advisory_xact_lock(?)`, searchEmbeddingsFillLock).Scan(&got).Error; err != nil {
			return err
		}
		if !got {
			return nil
		}
		return fn(&EmbeddingRepository{db: tx, ready: r.ready})
	})
	return got, err
}

// liveUnitsSQL is every unit that should have a vector: live sections of
// pages that are not deleted nor a copy of a bound repo .md (the `mirrors` of
// DocsTS), plus a lead per such page and per tab with a body. `hash` is
// domain.SourceHash of the same parts the filler builds the text from.
func (r *EmbeddingRepository) liveUnitsSQL() string {
	mirrors := `SELECT NULL::varchar AS org_id, NULL::text AS h WHERE false`
	if r.tableExists("repo_docs") && r.tableExists("git_hub_repos") {
		mirrors = `SELECT DISTINCT rd.org_id, md5(rd.body) AS h FROM repo_docs rd
			JOIN git_hub_repos gr ON gr.repo_id = rd.repo_id AND gr.org_id = rd.org_id
			WHERE gr.show_docs AND gr.space_id <> '' AND rd.body <> ''`
	}
	node := `COALESCE(sp.name, f.name, l.name, '')`
	nodeJoins := `LEFT JOIN task_spaces sp ON d.owner_kind = 'space' AND sp.id = d.owner_id
		LEFT JOIN task_folders f ON d.owner_kind = 'folder' AND f.id = d.owner_id
		LEFT JOIN task_lists l ON d.owner_kind = 'list' AND l.id = d.owner_id`
	return `mirrors AS (` + mirrors + `),
	live_pages AS (
		SELECT p.id, p.doc_id, p.title, p.body, p.updated_at FROM doc_pages p
		WHERE p.deleted_at IS NULL
		  AND NOT EXISTS (SELECT 1 FROM mirrors m WHERE m.org_id = p.org_id AND m.h = md5(p.body))
	),
	live AS (
		SELECT 'section'::text AS unit, d.org_id, s.doc_id, s.tab, s.page_id, s.id AS section_id,
		       CASE WHEN s.page_id IS NULL THEN ` + node + ` ELSE p.title END AS "where",
		       s.heading, coalesce(s.own_text, '') AS own_text, ''::text AS body, s.updated_at
		FROM doc_sections s JOIN docs d ON d.id = s.doc_id
		LEFT JOIN live_pages p ON p.id = s.page_id
		` + nodeJoins + `
		WHERE s.removed_at IS NULL
		  AND (s.page_id IS NULL OR p.id IS NOT NULL)
		  AND (s.heading <> '' OR coalesce(s.own_text, '') <> '')
		UNION ALL
		SELECT 'lead', d.org_id, p.doc_id, '', p.id, NULL, p.title, '', '', p.body, p.updated_at
		FROM live_pages p JOIN docs d ON d.id = p.doc_id
		WHERE btrim(coalesce(p.body, '')) <> ''
		UNION ALL
		SELECT 'lead', d.org_id, t.doc_id, t.key, NULL, NULL, ` + node + `, '', '', t.body, t.updated_at
		FROM doc_tabs t JOIN docs d ON d.id = t.doc_id
		` + nodeJoins + `
		WHERE btrim(coalesce(t.body, '')) <> ''
	),
	units AS (
		SELECT u.*, CASE WHEN u.unit = 'section'
		         THEN md5(u.heading || chr(31) || u.own_text || chr(31) || u."where")
		         ELSE md5(u."where" || chr(31) || u.body) END AS hash
		FROM live u
	)`
}

func (r *EmbeddingRepository) tableExists(name string) bool {
	if v, ok := r.ready.Load("table:" + name); ok {
		return v.(bool)
	}
	var ok bool
	if err := r.db.Raw(`SELECT to_regclass(?) IS NOT NULL`, name).Scan(&ok).Error; err != nil {
		return false
	}
	r.ready.Store("table:"+name, ok)
	return ok
}

const sameUnit = `e.doc_id = u.doc_id AND e.tab = u.tab
	AND coalesce(e.page_id, '') = coalesce(u.page_id, '')
	AND coalesce(e.section_id, '') = coalesce(u.section_id, '')
	AND e.unit = u.unit AND e.chunk = 0`

// PendingUnits: up to n live units without a vector of `model` for their
// current text, newest first.
func (r *EmbeddingRepository) PendingUnits(model string, n int) ([]domain.EmbeddingUnit, error) {
	var out []domain.EmbeddingUnit
	err := r.db.Raw(`WITH `+r.liveUnitsSQL()+`
		SELECT u.unit, u.org_id, u.doc_id, u.tab, u.page_id, u.section_id, u."where", u.heading,
		       u.own_text, u.body, u.hash
		FROM units u
		WHERE NOT EXISTS (SELECT 1 FROM search_embeddings e WHERE `+sameUnit+`
		                  AND e.model = ? AND e.source_hash = u.hash)
		ORDER BY u.updated_at DESC, u.doc_id, u.page_id, u.section_id
		LIMIT ?`, model, n).Scan(&out).Error
	return out, err
}

// SourceStamp is a cheap fingerprint of everything liveUnitsSQL reads, plus
// the vector rows themselves. Equal stamps mean the units are the same, so a
// round that found nothing pending need not run that query again (it hashes
// every section and body: 100-200 ms with ~4 000 units). It only reads ids,
// timestamps and short columns, never a body. Every write path stamps
// updated_at; soft deletes and restores move deleted_at/removed_at, which go
// in too.
func (r *EmbeddingRepository) SourceStamp() (string, error) {
	parts := []string{
		`(SELECT count(*) || ':' || coalesce(sum(hashtext(id || updated_at::text || coalesce(removed_at::text, ''))), 0) FROM doc_sections)`,
		`(SELECT count(*) || ':' || coalesce(sum(hashtext(id || updated_at::text || coalesce(deleted_at::text, ''))), 0) FROM doc_pages)`,
		`(SELECT count(*) || ':' || coalesce(sum(hashtext(id || updated_at::text)), 0) FROM doc_tabs)`,
		`(SELECT count(*) || ':' || coalesce(sum(hashtext(id || org_id || owner_kind || owner_id)), 0) FROM docs)`,
		`(SELECT count(*) || ':' || coalesce(sum(hashtext(id || name)), 0) FROM task_spaces)`,
		`(SELECT count(*) || ':' || coalesce(sum(hashtext(id || name)), 0) FROM task_folders)`,
		`(SELECT count(*) || ':' || coalesce(sum(hashtext(id || name)), 0) FROM task_lists)`,
		`(SELECT count(*) || ':' || coalesce(sum(hashtext(id || model || source_hash)), 0) FROM search_embeddings)`,
	}
	if r.tableExists("repo_docs") && r.tableExists("git_hub_repos") {
		parts = append(parts,
			`(SELECT count(*) || ':' || coalesce(sum(hashtext(id || updated_at::text)), 0) FROM repo_docs)`,
			`(SELECT count(*) || ':' || coalesce(sum(hashtext(id || org_id || show_docs::text || space_id)), 0) FROM git_hub_repos)`)
	}
	var stamp string
	err := r.db.Raw(`SELECT concat_ws('|', ` + strings.Join(parts, ", ") + `)`).Scan(&stamp).Error
	return stamp, err
}

// UpsertEmbedding writes the vector of a unit for a model. Idempotent: the
// same unit and model overwrite their row.
func (r *EmbeddingRepository) UpsertEmbedding(model string, u domain.EmbeddingUnit, vec []float32) error {
	return r.db.Exec(`INSERT INTO search_embeddings
		(id, org_id, doc_id, tab, page_id, section_id, unit, chunk, model, source_hash, embedding, created_at)
		VALUES (?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?::halfvec, now())
		ON CONFLICT (doc_id, tab, coalesce(page_id, ''), coalesce(section_id, ''), unit, chunk, model)
		DO UPDATE SET embedding = EXCLUDED.embedding, source_hash = EXCLUDED.source_hash,
		              org_id = EXCLUDED.org_id, created_at = EXCLUDED.created_at`,
		uuid.NewString(), u.OrgID, u.DocID, u.Tab, u.PageID, u.SectionID, u.Unit, model, u.Hash,
		vectorLiteral(vec)).Error
}

// SweepDead deletes the rows whose unit is no longer live: a removed section,
// a deleted page, a page that became a mirror, an emptied tab.
func (r *EmbeddingRepository) SweepDead() (int64, error) {
	res := r.db.Exec(`WITH ` + r.liveUnitsSQL() + `
		DELETE FROM search_embeddings e
		WHERE NOT EXISTS (SELECT 1 FROM units u WHERE ` + sameUnit + `)`)
	return res.RowsAffected, res.Error
}

// DropOtherModels deletes the vectors of every model but this one. Only once
// this one covers every live unit, or search would lose them meanwhile.
func (r *EmbeddingRepository) DropOtherModels(model string) (int64, error) {
	res := r.db.Exec(`DELETE FROM search_embeddings WHERE model <> ?`, model)
	return res.RowsAffected, res.Error
}

func vectorLiteral(v []float32) string {
	var b strings.Builder
	b.Grow(len(v) * 10)
	b.WriteByte('[')
	for i, f := range v {
		if i > 0 {
			b.WriteByte(',')
		}
		b.WriteString(strconv.FormatFloat(float64(f), 'g', -1, 32))
	}
	b.WriteByte(']')
	return b.String()
}
