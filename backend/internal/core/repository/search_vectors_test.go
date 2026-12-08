package repository

import (
	"fmt"
	"math"
	"math/rand"
	"strings"
	"testing"

	"github.com/google/uuid"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

const vecModel = "fake-e5@000000000692"

// angleVec: a unit vector at `deg` degrees from the query axis, so its cosine
// similarity to queryVec() is cos(deg).
func angleVec(deg float64) []float32 {
	v := make([]float32, domain.EmbeddingDims)
	r := deg * math.Pi / 180
	v[0], v[1] = float32(math.Cos(r)), float32(math.Sin(r))
	return v
}

func queryVec() []float32 { return angleVec(0) }

// noisy spreads v over every dimension a little, as real embeddings are:
// thousands of near-identical vectors in two dimensions make the HNSW graph
// fall apart and the test would measure that instead.
func noisy(rnd *rand.Rand, v []float32) []float32 {
	out := make([]float32, len(v))
	for i := range v {
		out[i] = v[i] + float32(rnd.Float64()*0.006-0.003)
	}
	return out
}

// vectorsDB: embeddingsDB plus org-2 with its own list «Otra» (id l2).
func vectorsDB(t *testing.T) *gorm.DB {
	t.Helper()
	db := embeddingsDB(t)
	for _, s := range []string{
		`INSERT INTO task_spaces (id, org_id, name, rank, created_at, updated_at) VALUES ('s2','org-2','Espacio 2',0.5,now(),now())`,
		`INSERT INTO task_lists (id, space_id, name, created_at, updated_at) VALUES ('l2','s2','Otra',now(),now())`,
	} {
		if err := db.Exec(s).Error; err != nil {
			t.Fatal(err)
		}
	}
	return db
}

// putVector writes a row the way the filler would, with any org_id.
func putVector(t *testing.T, db *gorm.DB, orgID, docID, tab string, pageID, sectionID *string, unit string, vec []float32) {
	t.Helper()
	if err := db.Exec(`INSERT INTO search_embeddings
		(id, org_id, doc_id, tab, page_id, section_id, unit, chunk, model, source_hash, embedding)
		VALUES (?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?::halfvec)`,
		uuid.NewString(), orgID, docID, tab, pageID, sectionID, unit, vecModel, strings.Repeat("0", 32),
		vectorLiteral(vec)).Error; err != nil {
		t.Fatal(err)
	}
}

func newPage(t *testing.T, db *gorm.DB, orgID, listID, title, body string) *domain.DocPage {
	t.Helper()
	p, err := NewDocRepository(db).CreatePage(orgID, domain.DocOwnerList, listID,
		domain.CreateDocPageRequest{Title: title, Body: body}, "u-1")
	if err != nil {
		t.Fatal(err)
	}
	return p
}

func hitPages(hits []domain.SearchHit) []string {
	out := make([]string, len(hits))
	for i, h := range hits {
		out[i] = h.PageID
	}
	return out
}

// A big org's vectors nearer to the query than anything of a small org do
// not leave the small one empty-handed, and never come back as its hits.
//
// Breakage caught: dropping the org on the vector row (`e.org_id = ?`). The
// joined doc still keeps the other org out, but the 60 nearest rows are all
// of the big org and the small org gets nothing.
func TestVectorsNeverCrossOrganizations(t *testing.T) {
	db := vectorsDB(t)
	s := NewSearchRepository(db)

	a := newPage(t, db, "org-1", "l", "Nómina de A", "Cómo se paga la nómina en A.")
	for i := range 80 {
		sec := fmt.Sprintf("fake-%02d", i)
		putVector(t, db, "org-1", a.DocID, "", &a.ID, &sec, domain.EmbeddingUnitSection, angleVec(1+float64(i)*0.1))
	}
	putVector(t, db, "org-1", a.DocID, "", &a.ID, nil, domain.EmbeddingUnitLead, angleVec(0.5))
	b := newPage(t, db, "org-2", "l2", "Nómina de B", "Cómo se paga la nómina en B.")
	putVector(t, db, "org-2", b.DocID, "", &b.ID, nil, domain.EmbeddingUnitLead, angleVec(25))

	got, err := s.DocsVector("org-2", vecModel, queryVec(), 0, 10)
	if err != nil {
		t.Fatal(err)
	}
	if len(got) != 1 || got[0].PageID != b.ID {
		t.Fatalf("org-2 must find its own page and nothing else, got %v", hitPages(got))
	}
	gotA, _ := s.DocsVector("org-1", vecModel, queryVec(), 0, 10)
	for _, h := range gotA {
		if h.PageID == b.ID {
			t.Fatal("org-1 found org-2's page")
		}
	}
}

// A vector row that claims org-2 but points at org-1's doc and page must not
// bring that page into org-2's results: the joined doc decides.
//
// Breakage caught: dropping the org on the joined doc (`d.org_id = ?`); the
// row's own org_id then lets the page through.
func TestATamperedVectorRowDoesNotLeak(t *testing.T) {
	db := vectorsDB(t)
	s := NewSearchRepository(db)
	a := newPage(t, db, "org-1", "l", "Secreto de A", "Lo que sólo ve A.")
	putVector(t, db, "org-2", a.DocID, "", &a.ID, nil, domain.EmbeddingUnitLead, angleVec(1))
	b := newPage(t, db, "org-2", "l2", "Página de B", "Lo de B.")
	putVector(t, db, "org-2", b.DocID, "", &b.ID, nil, domain.EmbeddingUnitLead, angleVec(30))

	got, err := s.DocsVector("org-2", vecModel, queryVec(), 0, 10)
	if err != nil {
		t.Fatal(err)
	}
	for _, h := range got {
		if h.PageID == a.ID || h.OwnerID == "l" {
			t.Fatalf("a row with a wrong org_id leaked org-1's page into org-2: %+v", h)
		}
	}
	if len(got) != 1 || got[0].PageID != b.ID {
		t.Fatalf("org-2's own page: %v", hitPages(got))
	}
}

// The HNSW index filters after it searches: with 2 000 vectors of org-1 all
// nearer than org-2's 20, a plain index scan hands over its ef_search nearest
// and org-2 keeps none. iterative_scan keeps walking until the limit is met.
// The planner is denied every other path so the HNSW index is what answers.
//
// Breakage caught: dropping `SET LOCAL hnsw.iterative_scan` (org-2 gets
// fewer than 10, measured 0).
func TestIterativeScanKeepsSmallOrgsWhole(t *testing.T) {
	db := vectorsDB(t)
	if err := db.Exec(`INSERT INTO search_embeddings
		(id, org_id, doc_id, tab, page_id, section_id, unit, chunk, model, source_hash, embedding)
		SELECT gen_random_uuid()::text, 'org-1', 'doc-a', '', NULL, 'sec-' || i, 'section', 0, ?, repeat('0', 32),
		       (SELECT ('[1,' || string_agg((random() * 0.06 - 0.03)::text, ',') || ']')::halfvec
		        FROM generate_series(2, ?) WHERE i > 0)
		FROM generate_series(1, 2000) AS i`, vecModel, domain.EmbeddingDims).Error; err != nil {
		t.Fatal(err)
	}
	rnd := rand.New(rand.NewSource(692))
	var want []string
	for i := range 20 {
		p := newPage(t, db, "org-2", "l2", fmt.Sprintf("Página %02d", i), "Texto de la página.")
		putVector(t, db, "org-2", p.DocID, "", &p.ID, nil, domain.EmbeddingUnitLead, noisy(rnd, angleVec(50+float64(i))))
		want = append(want, p.ID)
	}
	// Knowing org-2 has 20 rows, the planner prefers the unique btree (model
	// is in it) and an exact sort, which proves nothing about the HNSW. The
	// btree only serves the filler's upsert, which this test does not use.
	if err := db.Exec(`DROP INDEX ux_search_embeddings_unit`).Error; err != nil {
		t.Fatal(err)
	}
	db.Exec(`ANALYZE search_embeddings`)

	var name string
	db.Raw(`SELECT current_database()`).Scan(&name)
	noSeq, err := gorm.Open(postgres.Open(embeddingsDSN(GetEnv("DB_USER", "postgres"), GetEnv("DB_PASSWORD", ""), name)+
		" options='-c enable_seqscan=off -c enable_bitmapscan=off'"), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if s, _ := noSeq.DB(); s != nil {
			s.Close()
		}
	})
	var plan []string
	if err := noSeq.Raw(`EXPLAIN SELECT id FROM search_embeddings WHERE org_id = 'org-2' AND model = ?
		ORDER BY embedding <=> ?::halfvec LIMIT 60`, vecModel, vectorLiteral(queryVec())).Scan(&plan).Error; err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(strings.Join(plan, "\n"), "idx_search_embeddings_hnsw") {
		t.Fatalf("the test must make the HNSW index answer, plan:\n%s", strings.Join(plan, "\n"))
	}

	got, err := NewSearchRepository(noSeq).DocsVector("org-2", vecModel, queryVec(), 0, 10)
	if err != nil {
		t.Fatal(err)
	}
	if len(got) != 10 {
		t.Fatalf("org-2 got %d of 10 hits through the index", len(got))
	}
	for i, h := range got {
		if h.PageID != want[i] {
			t.Fatalf("hit %d is %s, want the %d-th nearest %s", i, h.PageID, i, want[i])
		}
	}
}

// Vectors the filler has not swept yet must not resurrect what is gone: a
// removed section, a trashed page, a page that copies a bound .md. A live
// semantic hit comes hydrated: title, where, section and a snippet without
// marks.
//
// Breakages caught: dropping `s.removed_at IS NULL`, `p.deleted_at IS NULL`
// or the mirrors condition (each brings its unit back); a hit without its
// section or with highlight marks.
func TestDeadSectionsDoNotComeBackThroughVectors(t *testing.T) {
	db := vectorsDB(t)
	docs := NewDocRepository(db)
	s := NewSearchRepository(db)

	page := newPage(t, db, "org-1", "l", "Cobranza",
		"Cómo cobramos.\n\n## Facturas\n\nSe emiten **el día 1** de cada mes.\n\n## Recordatorios\n\nA los 15 días se avisa.")
	facturas, recordatorios := sectionID(t, db, page.ID, "Facturas"), sectionID(t, db, page.ID, "Recordatorios")
	putVector(t, db, "org-1", page.DocID, "", &page.ID, &facturas, domain.EmbeddingUnitSection, angleVec(10))
	putVector(t, db, "org-1", page.DocID, "", &page.ID, &recordatorios, domain.EmbeddingUnitSection, angleVec(1))

	trashed := newPage(t, db, "org-1", "l", "Papelera", "Una página que se tira.")
	putVector(t, db, "org-1", trashed.DocID, "", &trashed.ID, nil, domain.EmbeddingUnitLead, angleVec(2))

	repoBody := "La nómina sale del banco."
	gr := &domain.GitHubRepo{RepoID: 1, FullName: "acme/handover", OrgID: "org-1", SpaceID: "s", ShowDocs: true}
	gr.ID = "gh-1"
	rd := &domain.RepoDoc{OrgID: "org-1", RepoID: 1, Path: "docs/nomina.md", Title: "Nómina", BlobSha: "x", Body: repoBody}
	rd.ID = "rd-1"
	for _, m := range []any{gr, rd} {
		if err := db.Create(m).Error; err != nil {
			t.Fatal(err)
		}
	}
	mirror := newPage(t, db, "org-1", "l", "Nómina", repoBody)
	putVector(t, db, "org-1", mirror.DocID, "", &mirror.ID, nil, domain.EmbeddingUnitLead, angleVec(3))

	body := "Cómo cobramos.\n\n## Facturas\n\nSe emiten **el día 1** de cada mes."
	if err := docs.SavePage(page, nil, &body, "u-1"); err != nil {
		t.Fatal(err)
	}
	if _, err := docs.TrashPage(trashed.DocID, trashed.ID); err != nil {
		t.Fatal(err)
	}

	got, err := s.DocsVector("org-1", vecModel, queryVec(), 0, 10)
	if err != nil {
		t.Fatal(err)
	}
	if len(got) != 1 {
		t.Fatalf("only Facturas is alive, got %d hits: %+v", len(got), got)
	}
	h := got[0]
	if h.PageID != page.ID || h.SectionID != facturas || h.Section != "Facturas" || h.Title != "Cobranza" ||
		h.Where != "Lista" || h.Match != domain.BranchSemantic || h.Kind != domain.SearchDoc ||
		h.Link != "/tasks?doc=list:l&page="+page.ID {
		t.Fatalf("hydration: %+v", h)
	}
	if h.Snippet != "Facturas: Se emiten el día 1 de cada mes." {
		t.Fatalf("snippet %q", h.Snippet)
	}
}

// Under the floor there is no hit: the nearest neighbours always return
// something, and junk must still find nothing.
//
// Breakage caught: ignoring minSim.
func TestVectorsBelowTheFloorAreNoHit(t *testing.T) {
	db := vectorsDB(t)
	s := NewSearchRepository(db)
	p := newPage(t, db, "org-1", "l", "Lejos", "Nada que ver.")
	putVector(t, db, "org-1", p.DocID, "", &p.ID, nil, domain.EmbeddingUnitLead, angleVec(60))
	if got, _ := s.DocsVector("org-1", vecModel, queryVec(), 0.8, 10); len(got) != 0 {
		t.Fatalf("a hit at cos 0.5 passed a 0.8 floor: %v", hitPages(got))
	}
	got, _ := s.DocsVector("org-1", vecModel, queryVec(), 0.4, 10)
	if len(got) != 1 {
		t.Fatalf("a hit at cos 0.5 missed a 0.4 floor: %v", hitPages(got))
	}
	// The similarity is the cosine, not the distance (at 60° both are 0.5);
	// halfvec rounds within a hair.
	near := newPage(t, db, "org-1", "l", "Cerca", "Casi lo mismo.")
	putVector(t, db, "org-1", near.DocID, "", &near.ID, nil, domain.EmbeddingUnitLead, angleVec(20))
	got, _ = s.DocsVector("org-1", vecModel, queryVec(), 0.9, 10)
	if len(got) != 1 || got[0].PageID != near.ID {
		t.Fatalf("a 0.9 floor should leave only the page at 20°: %v", hitPages(got))
	}
	if sim := got[0].Similarity; sim < 0.93 || sim > 0.95 {
		t.Fatalf("a hit at cos 0.94 says similarity %v", sim)
	}
}
