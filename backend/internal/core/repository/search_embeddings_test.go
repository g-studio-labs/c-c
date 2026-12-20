package repository

import (
	"fmt"
	"sort"
	"strings"
	"testing"

	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

func embeddingsDSN(user, password, name string) string {
	return fmt.Sprintf("host=%s port=%s user=%s password=%s dbname=%s sslmode=%s",
		GetEnv("DB_HOST", "localhost"), GetEnv("DB_PORT", "5432"), user, password, name,
		GetEnv("DB_SSLMODE", "disable"))
}

func embeddingsAdmin(t *testing.T) *gorm.DB {
	t.Helper()
	if GetEnv("DB_HOST", "") == "" {
		t.Skip("no database configured")
	}
	admin, err := gorm.Open(postgres.Open(embeddingsDSN(GetEnv("DB_USER", "postgres"), GetEnv("DB_PASSWORD", ""),
		GetEnv("DB_NAME", "cac"))), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatalf("DB_HOST is set but the database does not answer (a skipped test is not a green one): %v", err)
	}
	t.Cleanup(func() {
		if s, _ := admin.DB(); s != nil {
			s.Close()
		}
	})
	return admin
}

// embeddingsDB: a throwaway database with pgvector, the doc tables and both
// search setups, and a list «Lista» (id l) in org-1.
func embeddingsDB(t *testing.T) *gorm.DB {
	t.Helper()
	admin := embeddingsAdmin(t)
	const name = "cac_test_search_embeddings"
	admin.Exec("DROP DATABASE IF EXISTS " + name + " WITH (FORCE)")
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatalf("DB_HOST is set but a throwaway database cannot be created: %v", err)
	}
	db, err := gorm.Open(postgres.Open(embeddingsDSN(GetEnv("DB_USER", "postgres"), GetEnv("DB_PASSWORD", ""), name)),
		&gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if s, _ := db.DB(); s != nil {
			s.Close()
		}
		admin.Exec("DROP DATABASE IF EXISTS " + name + " WITH (FORCE)")
	})
	if err := db.Exec(`CREATE EXTENSION IF NOT EXISTS vector`).Error; err != nil {
		t.Fatalf("the test database needs pgvector (pgvector/pgvector image): %v", err)
	}
	if err := db.AutoMigrate(
		&domain.TaskSpace{}, &domain.TaskFolder{}, &domain.TaskList{}, &domain.User{},
		&domain.Doc{}, &domain.DocTab{}, &domain.DocVersion{}, &domain.DocAttachment{},
		&domain.DocPage{}, &domain.DocPagePoint{}, &domain.DocPointMessage{}, &domain.DocPointMessageFile{},
		&domain.DocShareResponder{}, &domain.DocPageVersion{}, &domain.Item{},
		&domain.DocSection{}, &domain.GraphLink{}, &domain.ItemComment{}, &domain.Decision{}, &domain.Incident{},
		&domain.ExternalRef{}, &domain.GitHubRepo{}, &domain.RepoDoc{},
	); err != nil {
		t.Fatal(err)
	}
	if err := EnsureSearchIndexes(db); err != nil {
		t.Fatal(err)
	}
	if err := EnsureSearchEmbeddings(db); err != nil {
		t.Fatal(err)
	}
	for _, s := range []string{
		`INSERT INTO task_spaces (id, org_id, name, rank, created_at, updated_at) VALUES ('s','org-1','Espacio',0.5,now(),now())`,
		`INSERT INTO task_lists (id, space_id, name, created_at, updated_at) VALUES ('l','s','Lista',now(),now())`,
	} {
		if err := db.Exec(s).Error; err != nil {
			t.Fatal(err)
		}
	}
	return db
}

// The vector tests fail instead of skipping when the test database lacks
// pgvector: a plain postgres image would otherwise skip the whole branch and
// leave a green that ran nothing.
func TestNoTestDatabaseWithoutVector(t *testing.T) {
	admin := embeddingsAdmin(t)
	var n int64
	if err := admin.Raw(`SELECT count(*) FROM pg_available_extensions WHERE name = 'vector'`).Scan(&n).Error; err != nil {
		t.Fatal(err)
	}
	if n == 0 {
		t.Fatal("DB_HOST is set but its Postgres has no pgvector; use the pgvector/pgvector image (as backend.yml does)")
	}
}

// Production's app user is not a superuser and vector is not trusted, so it
// cannot create the extension: Ensure must say so and leave search lexical,
// not fail the boot nor create a table it cannot type. Once a superuser
// installs it, Ensure creates the table, twice without error.
//
// Breakages caught: creating the table without checking the extension (the
// DDL fails and Ensure returns it); returning the CREATE EXTENSION error; not
// creating the table or its HNSW index once the extension exists; a second
// Ensure that is not idempotent.
func TestSearchEmbeddingsTableNeedsTheExtension(t *testing.T) {
	admin := embeddingsAdmin(t)
	const role, pw, name = "cac_test_novector", "novector-pw", "cac_test_embeddings_nosuper"
	admin.Exec("DROP DATABASE IF EXISTS " + name + " WITH (FORCE)")
	admin.Exec("DROP ROLE IF EXISTS " + role)
	if err := admin.Exec("CREATE ROLE " + role + " LOGIN NOSUPERUSER PASSWORD '" + pw + "'").Error; err != nil {
		t.Fatal(err)
	}
	if err := admin.Exec("CREATE DATABASE " + name + " OWNER " + role).Error; err != nil {
		t.Fatal(err)
	}
	app, err := gorm.Open(postgres.Open(embeddingsDSN(role, pw, name)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	super, err := gorm.Open(postgres.Open(embeddingsDSN(GetEnv("DB_USER", "postgres"), GetEnv("DB_PASSWORD", ""), name)),
		&gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		for _, d := range []*gorm.DB{app, super} {
			if s, _ := d.DB(); s != nil {
				s.Close()
			}
		}
		admin.Exec("DROP DATABASE IF EXISTS " + name + " WITH (FORCE)")
		admin.Exec("DROP ROLE IF EXISTS " + role)
	})
	exists := func() bool {
		var ok bool
		if err := super.Raw(`SELECT to_regclass('search_embeddings') IS NOT NULL`).Scan(&ok).Error; err != nil {
			t.Fatal(err)
		}
		return ok
	}

	if err := EnsureSearchEmbeddings(app); err != nil {
		t.Fatalf("without the extension Ensure must not fail the boot: %v", err)
	}
	if exists() {
		t.Fatal("search_embeddings was created without the vector extension")
	}
	if NewEmbeddingRepository(app).Ready() {
		t.Fatal("Ready without a table")
	}

	if err := super.Exec(`CREATE EXTENSION vector`).Error; err != nil {
		t.Fatal(err)
	}
	for i := range 2 {
		if err := EnsureSearchEmbeddings(app); err != nil {
			t.Fatalf("Ensure #%d with the extension: %v", i+1, err)
		}
	}
	if !exists() {
		t.Fatal("with the extension installed, Ensure did not create search_embeddings")
	}
	var idx int64
	super.Raw(`SELECT count(*) FROM pg_indexes WHERE tablename = 'search_embeddings'
		AND indexname = 'idx_search_embeddings_hnsw' AND indexdef ILIKE '%hnsw%halfvec_cosine_ops%'`).Scan(&idx)
	if idx != 1 {
		t.Fatal("no HNSW cosine index on search_embeddings")
	}
	if !NewEmbeddingRepository(app).Ready() {
		t.Fatal("not Ready with the table in place")
	}
}

func fakeVec(seed float32) []float32 {
	v := make([]float32, domain.EmbeddingDims)
	v[0], v[1] = 1, seed
	return v
}

type unitKey struct{ unit, page, section, tab string }

func embeddingKeyOf(u domain.EmbeddingUnit) unitKey {
	k := unitKey{unit: u.Unit, tab: u.Tab}
	if u.PageID != nil {
		k.page = *u.PageID
	}
	if u.SectionID != nil {
		k.section = *u.SectionID
	}
	return k
}

func pendingKeys(t *testing.T, r *EmbeddingRepository, model string) map[unitKey]domain.EmbeddingUnit {
	t.Helper()
	units, err := r.PendingUnits(model, 100)
	if err != nil {
		t.Fatal(err)
	}
	out := map[unitKey]domain.EmbeddingUnit{}
	for _, u := range units {
		out[embeddingKeyOf(u)] = u
	}
	return out
}

// fillAll writes a vector for every pending unit, as the filler would.
func fillAll(t *testing.T, r *EmbeddingRepository, model string) int {
	t.Helper()
	units, err := r.PendingUnits(model, 100)
	if err != nil {
		t.Fatal(err)
	}
	for i, u := range units {
		if err := r.UpsertEmbedding(model, u, fakeVec(float32(i))); err != nil {
			t.Fatal(err)
		}
	}
	return len(units)
}

func embeddingRows(t *testing.T, db *gorm.DB) map[unitKey]string {
	t.Helper()
	var rows []struct{ Unit, Tab, PageID, SectionID, Model string }
	if err := db.Raw(`SELECT unit, tab, coalesce(page_id,'') AS page_id, coalesce(section_id,'') AS section_id, model
		FROM search_embeddings`).Scan(&rows).Error; err != nil {
		t.Fatal(err)
	}
	out := map[unitKey]string{}
	for _, x := range rows {
		out[unitKey{x.Unit, x.PageID, x.SectionID, x.Tab}] = x.Model
	}
	return out
}

func sectionID(t *testing.T, db *gorm.DB, pageID, heading string) string {
	t.Helper()
	var id string
	db.Raw(`SELECT id FROM doc_sections WHERE page_id = ? AND heading = ? AND removed_at IS NULL`, pageID, heading).Scan(&id)
	if id == "" {
		t.Fatalf("no live section %q on %s", heading, pageID)
	}
	return id
}

// What is pending follows what is live: an edit makes a section pending
// again, a removed section or a trashed page stop being pending and the sweep
// deletes their rows, and a page that copies a bound repo .md never shows up.
//
// Breakages caught: a hash without own_text (the edit is not pending); no
// removed_at filter (the removed section is pending again); no deleted_at
// filter (the trashed page's units are pending, their rows survive the
// sweep); no mirrors (the copy gets vectors); a sweep that does not delete.
func TestPendingUnitsFollowEditsAndDeletions(t *testing.T) {
	db := embeddingsDB(t)
	docs := NewDocRepository(db)
	r := NewEmbeddingRepository(db)
	const model = "fake-e5@000000000001"

	page, err := docs.CreatePage("org-1", domain.DocOwnerList, "l", domain.CreateDocPageRequest{Title: "Cobranza",
		Body: "Cómo cobramos.\n\n## Facturas\n\nSe emiten el día 1.\n\n## Recordatorios\n\nA los 15 días se avisa."}, "u-1")
	if err != nil {
		t.Fatal(err)
	}
	facturas, recordatorios := sectionID(t, db, page.ID, "Facturas"), sectionID(t, db, page.ID, "Recordatorios")

	// A bound repo .md and the page that copies it.
	repoBody := "# Nómina\n\nLa nómina sale del banco."
	gr := &domain.GitHubRepo{RepoID: 1, FullName: "acme/handover", OrgID: "org-1", SpaceID: "s", ShowDocs: true}
	gr.ID = "gh-1"
	if err := db.Create(gr).Error; err != nil {
		t.Fatal(err)
	}
	rd := &domain.RepoDoc{OrgID: "org-1", RepoID: 1, Path: "docs/nomina.md", Title: "Nómina", BlobSha: "x", Body: repoBody}
	rd.ID = "rd-1"
	if err := db.Create(rd).Error; err != nil {
		t.Fatal(err)
	}
	mirror, err := docs.CreatePage("org-1", domain.DocOwnerList, "l", domain.CreateDocPageRequest{Title: "Nómina", Body: repoBody}, "u-1")
	if err != nil {
		t.Fatal(err)
	}

	pending := pendingKeys(t, r, model)
	want := []unitKey{
		{unit: "lead", page: page.ID},
		{unit: "section", page: page.ID, section: facturas},
		{unit: "section", page: page.ID, section: recordatorios},
	}
	for _, k := range want {
		u, ok := pending[k]
		if !ok {
			t.Fatalf("%v is not pending: %v", k, pending)
		}
		if u.Hash != domain.SourceHash(u.Parts()...) {
			t.Fatalf("%v: the SQL hash %s is not SourceHash of the parts the text is built from", k, u.Hash)
		}
		if u.OrgID != "org-1" {
			t.Fatalf("%v: org %q", k, u.OrgID)
		}
	}
	for k := range pending {
		if k.page == mirror.ID {
			t.Fatalf("a page that copies a bound .md got a unit: %v", k)
		}
	}
	if len(pending) != len(want) {
		t.Fatalf("pending %d units, want %d: %v", len(pending), len(want), pending)
	}
	if got := pending[unitKey{unit: "section", page: page.ID, section: facturas}].Text(); got != "Cobranza › Facturas\n\nSe emiten el día 1." {
		t.Fatalf("section text: %q", got)
	}
	if got := pending[unitKey{unit: "lead", page: page.ID}].Text(); got != "Cobranza\n\nCómo cobramos." {
		t.Fatalf("lead text: %q", got)
	}

	fillAll(t, r, model)
	if p := pendingKeys(t, r, model); len(p) != 0 {
		t.Fatalf("still pending after filling: %v", p)
	}
	if p := pendingKeys(t, r, "other-model@1"); len(p) != len(want) {
		t.Fatalf("another model must see every unit pending, saw %d", len(p))
	}

	// Editing one section's text makes it (and the lead, whose body changed)
	// pending again, and only them.
	body := "Cómo cobramos.\n\n## Facturas\n\nSe emiten el día 5.\n\n## Recordatorios\n\nA los 15 días se avisa."
	if err := docs.SavePage(page, nil, &body, "u-1"); err != nil {
		t.Fatal(err)
	}
	p := pendingKeys(t, r, model)
	if _, ok := p[unitKey{unit: "section", page: page.ID, section: facturas}]; !ok {
		t.Fatalf("an edited section is not pending: %v", p)
	}
	if _, ok := p[unitKey{unit: "section", page: page.ID, section: recordatorios}]; ok {
		t.Fatal("an untouched section went pending")
	}
	fillAll(t, r, model)
	if n := len(embeddingRows(t, db)); n != 3 {
		t.Fatalf("re-embedding an edit must overwrite, not add: %d rows", n)
	}

	// Removing a section: not pending, and the sweep deletes its row.
	page, _ = docs.FindPage(page.DocID, page.ID)
	body = "Cómo cobramos.\n\n## Facturas\n\nSe emiten el día 5."
	if err := docs.SavePage(page, nil, &body, "u-1"); err != nil {
		t.Fatal(err)
	}
	fillAll(t, r, model)
	if _, ok := pendingKeys(t, r, model)[unitKey{unit: "section", page: page.ID, section: recordatorios}]; ok {
		t.Fatal("a removed section is pending")
	}
	if n, err := r.SweepDead(); err != nil || n != 1 {
		t.Fatalf("sweeping a removed section: %d rows, %v", n, err)
	}
	if _, ok := embeddingRows(t, db)[unitKey{unit: "section", page: page.ID, section: recordatorios}]; ok {
		t.Fatal("the removed section kept its vector")
	}

	// Trashing the page: nothing of it is pending and the sweep takes the rest.
	if _, err := docs.TrashPage(page.DocID, page.ID); err != nil {
		t.Fatal(err)
	}
	if p := pendingKeys(t, r, "other-model@1"); len(p) != 0 {
		t.Fatalf("a trashed page has pending units: %v", p)
	}
	if n, err := r.SweepDead(); err != nil || n != 2 {
		t.Fatalf("sweeping a trashed page: %d rows, %v", n, err)
	}
	if rows := embeddingRows(t, db); len(rows) != 0 {
		t.Fatalf("rows left after trashing the page: %v", rows)
	}
}

// A page with no headings has no doc_sections row, so without a lead it would
// have no vector at all (28 such pages in production on 08-12). A tab gets a
// lead too, named by its node.
//
// Breakages caught: no leads for pages, or for tabs; a lead that takes the
// whole body when the page has headings.
func TestLeadsCoverPagesWithoutHeadings(t *testing.T) {
	db := embeddingsDB(t)
	docs := NewDocRepository(db)
	r := NewEmbeddingRepository(db)

	flat, err := docs.CreatePage("org-1", domain.DocOwnerList, "l", domain.CreateDocPageRequest{Title: "Proveedores",
		Body: "Los proveedores se pagan los viernes.\nCon transferencia."}, "u-1")
	if err != nil {
		t.Fatal(err)
	}
	if _, err := docs.SaveTab("org-1", domain.DocOwnerList, "l", domain.DocOverview,
		"Resumen de la lista.\n\n## Detalle\n\nMás cosas.", "u-1"); err != nil {
		t.Fatal(err)
	}

	p := pendingKeys(t, r, "m@1")
	lead, ok := p[unitKey{unit: "lead", page: flat.ID}]
	if !ok {
		t.Fatalf("a page without headings has no lead: %v", p)
	}
	if got := lead.Text(); got != "Proveedores\n\nLos proveedores se pagan los viernes. Con transferencia." {
		t.Fatalf("lead text: %q", got)
	}
	var flatUnits int
	for k := range p {
		if k.page == flat.ID {
			flatUnits++
		}
	}
	if flatUnits != 1 {
		t.Fatalf("a page without headings must be exactly one unit, got %d", flatUnits)
	}
	tab, ok := p[unitKey{unit: "lead", tab: string(domain.DocOverview)}]
	if !ok {
		t.Fatalf("a tab has no lead: %v", p)
	}
	if got := tab.Text(); got != "Lista\n\nResumen de la lista." {
		t.Fatalf("tab lead text: %q", got)
	}
	var keys []string
	for k := range p {
		keys = append(keys, k.unit+":"+k.tab+":"+k.section)
	}
	sort.Strings(keys)
	if !strings.Contains(strings.Join(keys, " "), "section:"+string(domain.DocOverview)+":") {
		t.Fatalf("the tab's section is not pending: %v", keys)
	}
}

// Once the new model covers every live unit, the old model's rows go; before
// that they stay, or search would lose them meanwhile.
//
// Breakage caught: DropOtherModels deleting the model it keeps.
func TestOtherModelsAreDroppedKeepingTheCurrentOne(t *testing.T) {
	db := embeddingsDB(t)
	docs := NewDocRepository(db)
	r := NewEmbeddingRepository(db)
	if _, err := docs.CreatePage("org-1", domain.DocOwnerList, "l", domain.CreateDocPageRequest{Title: "Uno", Body: "Texto."}, "u-1"); err != nil {
		t.Fatal(err)
	}
	fillAll(t, r, "old@1")
	fillAll(t, r, "new@2")
	if n, err := r.DropOtherModels("new@2"); err != nil || n != 1 {
		t.Fatalf("dropping the old model: %d, %v", n, err)
	}
	for _, m := range embeddingRows(t, db) {
		if m != "new@2" {
			t.Fatalf("a row of %s survived", m)
		}
	}
	if len(embeddingRows(t, db)) != 1 {
		t.Fatal("the current model's row was dropped")
	}
}

// Upgrading from e5-small (halfvec(384)) to bge-m3 (halfvec(1024)) clears the
// incompatible 384-dim rows, alters the column to halfvec(1024), and rebuilds
// the HNSW index idempotently.
//
// Breakage caught: skipping the width check in EnsureSearchEmbeddings (the
// column stays halfvec(384) and inserting 1024-dim vectors fails).
func TestEnsureSearchEmbeddingsUpgradesStaleVectorWidth(t *testing.T) {
	admin := embeddingsAdmin(t)
	const name = "cac_test_upgrade_embeddings"
	admin.Exec("DROP DATABASE IF EXISTS " + name + " WITH (FORCE)")
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatal(err)
	}
	db, err := gorm.Open(postgres.Open(embeddingsDSN(GetEnv("DB_USER", "postgres"), GetEnv("DB_PASSWORD", ""), name)),
		&gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if s, _ := db.DB(); s != nil {
			s.Close()
		}
		admin.Exec("DROP DATABASE IF EXISTS " + name + " WITH (FORCE)")
	})
	if err := db.Exec(`CREATE EXTENSION IF NOT EXISTS vector`).Error; err != nil {
		t.Fatal(err)
	}
	for _, s := range []string{
		`CREATE TABLE search_embeddings (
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
			embedding   halfvec(384) NOT NULL,
			created_at  timestamptz NOT NULL DEFAULT now()
		)`,
		`CREATE UNIQUE INDEX ux_search_embeddings_unit ON search_embeddings
			(doc_id, tab, coalesce(page_id, ''), coalesce(section_id, ''), unit, chunk, model)`,
		`CREATE INDEX idx_search_embeddings_hnsw ON search_embeddings
			USING hnsw (embedding halfvec_cosine_ops) WITH (m = 16, ef_construction = 64)`,
		`INSERT INTO search_embeddings (id, org_id, doc_id, unit, model, source_hash, embedding)
			VALUES ('stale-1', 'org-1', 'doc-1', 'lead', 'multilingual-e5-small-int8@old', repeat('0', 32),
			        ('[' || repeat('1,', 383) || '1]')::halfvec(384))`,
	} {
		if err := db.Exec(s).Error; err != nil {
			t.Fatal(err)
		}
	}

	for i := range 2 {
		if err := EnsureSearchEmbeddings(db); err != nil {
			t.Fatalf("EnsureSearchEmbeddings #%d: %v", i+1, err)
		}
	}
	var colType string
	if err := db.Raw(`SELECT format_type(a.atttypid, a.atttypmod) FROM pg_attribute a
		WHERE a.attrelid = 'search_embeddings'::regclass AND a.attname = 'embedding' AND NOT a.attisdropped`).Scan(&colType).Error; err != nil {
		t.Fatal(err)
	}
	if colType != "halfvec(1024)" {
		t.Fatalf("embedding column type = %q, want halfvec(1024)", colType)
	}
	var staleCount int64
	db.Raw(`SELECT count(*) FROM search_embeddings`).Scan(&staleCount)
	if staleCount != 0 {
		t.Fatalf("stale 384-dim rows survived migration: %d", staleCount)
	}
	var idx int64
	db.Raw(`SELECT count(*) FROM pg_indexes WHERE tablename = 'search_embeddings'
		AND indexname = 'idx_search_embeddings_hnsw' AND indexdef ILIKE '%hnsw%halfvec_cosine_ops%'`).Scan(&idx)
	if idx != 1 {
		t.Fatal("HNSW index missing after migration")
	}
	r := NewEmbeddingRepository(db)
	if err := r.UpsertEmbedding("bge-m3-int8@test", domain.EmbeddingUnit{
		Unit: domain.EmbeddingUnitLead, OrgID: "org-1", DocID: "doc-1", Hash: strings.Repeat("a", 32),
	}, fakeVec(0.5)); err != nil {
		t.Fatalf("inserting 1024-dim vector after upgrade: %v", err)
	}
}

