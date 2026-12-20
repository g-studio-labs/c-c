package service

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"reflect"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/adapters/embedder"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// --- the breaker, without a database or a wall clock ---

type countingEmbedder struct {
	mu    sync.Mutex
	fail  bool
	calls int
	// hold, when set, makes the next call announce itself on entered and wait.
	hold    chan struct{}
	entered chan struct{}
}

func (e *countingEmbedder) Embed(ctx context.Context, kind string, texts []string) (string, [][]float32, error) {
	e.mu.Lock()
	e.calls++
	fail, hold := e.fail, e.hold
	// Only one call waits: a second one meanwhile returns at once, so a
	// breaker that lets it out fails the count instead of hanging the test.
	e.hold = nil
	e.mu.Unlock()
	if hold != nil {
		e.entered <- struct{}{}
		<-hold
	}
	if fail {
		return "", nil, errors.New("down")
	}
	v := make([]float32, domain.EmbeddingDims)
	v[0] = 1
	return "m@1", [][]float32{v}, nil
}

func (e *countingEmbedder) set(fail bool) { e.mu.Lock(); e.fail = fail; e.mu.Unlock() }
func (e *countingEmbedder) n() int        { e.mu.Lock(); defer e.mu.Unlock(); return e.calls }

// Three failures in a row open the breaker: the fourth search does not reach
// the service at all. Thirty seconds later (of a fake clock) one probe goes
// out; a failed probe opens it again, an answer closes it. While a probe is
// out, no second one goes.
//
// Breakages caught: opening on the first failure; never closing after a good
// probe; letting two probes out at once.
func TestBreakerStopsCallingAfterThreeFailures(t *testing.T) {
	clock := time.Date(2026, 12, 8, 12, 0, 0, 0, time.UTC)
	emb := &countingEmbedder{fail: true}
	g := newSemanticGate(emb, time.Second, func() time.Time { return clock })
	q := 0
	ask := func() bool {
		q++
		_, _, ok := g.QueryVector(context.Background(), fmt.Sprintf("consulta %d", q))
		return ok
	}

	for i := range 3 {
		ask()
		if emb.n() != i+1 {
			t.Fatalf("failure %d did not reach the service (opened too early): %d calls", i+1, emb.n())
		}
	}
	if ask() || emb.n() != 3 {
		t.Fatalf("the 4th search reached the service with the breaker open: %d calls", emb.n())
	}
	clock = clock.Add(29 * time.Second)
	if ask() || emb.n() != 3 {
		t.Fatal("a call went out before the 30 s were up")
	}
	clock = clock.Add(time.Second)
	if ask() || emb.n() != 4 {
		t.Fatalf("after 30 s one probe goes out: %d calls", emb.n())
	}
	if ask() || emb.n() != 4 {
		t.Fatal("a failed probe must open the breaker again")
	}

	// A probe held in flight: a second search meanwhile sends nothing.
	clock = clock.Add(30 * time.Second)
	emb.set(false)
	emb.mu.Lock()
	hold := make(chan struct{})
	emb.hold, emb.entered = hold, make(chan struct{}, 1)
	emb.mu.Unlock()
	probe := make(chan bool)
	go func() {
		_, _, ok := g.QueryVector(context.Background(), "la prueba")
		probe <- ok
	}()
	<-emb.entered
	if ask() || emb.n() != 5 {
		t.Fatalf("a second probe went out while the first was in flight: %d calls", emb.n())
	}
	close(hold)
	if !<-probe {
		t.Fatal("the probe got an answer and still failed")
	}

	// Closed: every search asks again, and one failure does not reopen it.
	if !ask() || emb.n() != 6 {
		t.Fatalf("after a good probe the breaker must be closed: %d calls", emb.n())
	}
	emb.set(true)
	ask()
	emb.set(false)
	if !ask() {
		t.Fatal("one failure after closing opened the breaker")
	}
}

// --- the hybrid against a database, with a fake service ---

// vecAxis: the unit vector on axis k; two different axes have similarity 0.
func vecAxis(k int) []float32 {
	v := make([]float32, domain.EmbeddingDims)
	v[k] = 1
	return v
}

// vecMix: a unit vector with similarity `sim` to axis a.
func vecMix(a, b int, sim float32) []float32 {
	v := make([]float32, domain.EmbeddingDims)
	v[a] = sim
	v[b] = float32(sqrt(1 - float64(sim*sim)))
	return v
}

func sqrt(x float64) float64 {
	z := x
	for range 30 {
		if z == 0 {
			return 0
		}
		z -= (z*z - x) / (2 * z)
	}
	return z
}

// fakeSemantic serves /healthz and /embed. Passages get the vector of the
// first rule whose text they contain; queries the one mapped to them; the
// rest a vector of their own axis, unrelated to everything.
type fakeSemantic struct {
	mu       sync.Mutex
	passages []struct {
		contains string
		vec      []float32
	}
	queries map[string][]float32
	mode    string // "", "500" or "hang"
	release chan struct{}
	qcalls  atomic.Int32
}

func (f *fakeSemantic) passage(contains string, vec []float32) {
	f.passages = append(f.passages, struct {
		contains string
		vec      []float32
	}{contains, vec})
}

func (f *fakeSemantic) serve(t *testing.T) *embedder.Client {
	t.Helper()
	f.release = make(chan struct{})
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		f.mu.Lock()
		mode := f.mode
		f.mu.Unlock()
		switch r.URL.Path {
		case "/healthz":
			json.NewEncoder(w).Encode(map[string]any{"ok": true, "model": "fake@1", "dims": domain.EmbeddingDims})
		case "/embed":
			var req struct {
				Kind  string
				Texts []string
			}
			json.NewDecoder(r.Body).Decode(&req)
			if req.Kind == domain.EmbedKindQuery {
				f.qcalls.Add(1)
				switch mode {
				case "500":
					http.Error(w, "boom", http.StatusInternalServerError)
					return
				case "hang":
					<-f.release
					return
				}
			}
			vecs := make([][]float32, len(req.Texts))
			for i, text := range req.Texts {
				vecs[i] = vecAxis(domain.EmbeddingDims - 1)
				if req.Kind == domain.EmbedKindQuery {
					if v, ok := f.queries[text]; ok {
						vecs[i] = v
					} else {
						vecs[i] = vecAxis(300)
					}
					continue
				}
				for _, p := range f.passages {
					if strings.Contains(text, p.contains) {
						vecs[i] = p.vec
						break
					}
				}
			}
			json.NewEncoder(w).Encode(map[string]any{"model": "fake@1", "dims": domain.EmbeddingDims, "embeddings": vecs})
		}
	}))
	t.Cleanup(srv.Close)
	t.Cleanup(func() { close(f.release) })
	return embedder.New(srv.URL)
}

func (f *fakeSemantic) setMode(m string) { f.mu.Lock(); f.mode = m; f.mu.Unlock() }

// hybridDB: every table an agent's search reads, both search setups, three
// orgs with a list each (l, l2, l3) and a corpus in org-1:
//   - «Cobranza», section «Facturas» (axis 1) and «Recordatorios»;
//   - «Proveedores», no headings (axis 2);
//   - «Tipo de cambio» names d-039 in its title, «Notas» only in its body.
func hybridDB(t *testing.T) *gorm.DB {
	t.Helper()
	db := vectorSearchDB(t, "cac_test_search_hybrid")
	docs := repository.NewDocRepository(db)
	for _, p := range []domain.CreateDocPageRequest{
		{Title: "Cobranza", Body: "## Facturas\n\nLas facturas se emiten el día primero.\n\n## Recordatorios\n\nA los quince días se avisa."},
		{Title: "Proveedores", Body: "Los proveedores se pagan los viernes."},
		{Title: "Tipo de cambio d-039", Body: "La regla d-039 fija el tipo de cambio del mes."},
		{Title: "Notas", Body: "Apuntes sueltos; ver d-039 más adelante."},
		{Title: "Cierre", Body: "El cierre contable del mes."},
	} {
		if _, err := docs.CreatePage("org-1", domain.DocOwnerList, "l1", p, "u-1"); err != nil {
			t.Fatal(err)
		}
	}
	return db
}

// vectorSearchDB: an empty throwaway database with every table a search reads, the
// search indexes and the embeddings table, and three orgs with a list each.
func vectorSearchDB(t *testing.T, name string) *gorm.DB {
	t.Helper()
	if repository.GetEnv("DB_HOST", "") == "" {
		t.Skip("no database configured")
	}
	dsn := func(name string) string {
		return fmt.Sprintf("host=%s port=%s user=%s password=%s dbname=%s sslmode=%s",
			repository.GetEnv("DB_HOST", "localhost"), repository.GetEnv("DB_PORT", "5432"),
			repository.GetEnv("DB_USER", "postgres"), repository.GetEnv("DB_PASSWORD", ""),
			name, repository.GetEnv("DB_SSLMODE", "disable"))
	}
	admin, err := gorm.Open(postgres.Open(dsn(repository.GetEnv("DB_NAME", "cac"))), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatalf("DB_HOST is set but the database does not answer (a skipped test is not a green one): %v", err)
	}
	admin.Exec("DROP DATABASE IF EXISTS " + name + " WITH (FORCE)")
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatalf("DB_HOST is set but a throwaway database cannot be created: %v", err)
	}
	db, err := gorm.Open(postgres.Open(dsn(name)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if s, _ := db.DB(); s != nil {
			s.Close()
		}
		admin.Exec("DROP DATABASE IF EXISTS " + name + " WITH (FORCE)")
		if s, _ := admin.DB(); s != nil {
			s.Close()
		}
	})
	if err := db.Exec(`CREATE EXTENSION IF NOT EXISTS vector`).Error; err != nil {
		t.Fatalf("the test database needs pgvector (pgvector/pgvector image): %v", err)
	}
	if err := db.AutoMigrate(
		&domain.Organization{}, &domain.TaskSpace{}, &domain.TaskFolder{}, &domain.TaskList{}, &domain.User{},
		&domain.Doc{}, &domain.DocTab{}, &domain.DocVersion{}, &domain.DocAttachment{},
		&domain.DocPage{}, &domain.DocPagePoint{}, &domain.DocPointMessage{}, &domain.DocPointMessageFile{},
		&domain.DocShareResponder{}, &domain.DocPageVersion{}, &domain.Item{}, &domain.Note{},
		&domain.DocSection{}, &domain.GraphLink{}, &domain.ItemComment{}, &domain.Decision{}, &domain.Incident{},
		&domain.ExternalRef{}, &domain.GitHubRepo{}, &domain.RepoDoc{}, &domain.SearchMiss{},
	); err != nil {
		t.Fatal(err)
	}
	if err := repository.EnsureSearchIndexes(db); err != nil {
		t.Fatal(err)
	}
	if err := repository.EnsureSearchEmbeddings(db); err != nil {
		t.Fatal(err)
	}
	for _, o := range []string{"1", "2", "3"} {
		for _, s := range []string{
			`INSERT INTO task_spaces (id, org_id, name, rank, created_at, updated_at) VALUES ('s` + o + `','org-` + o + `','Espacio',0.5,now(),now())`,
			`INSERT INTO task_lists (id, space_id, name, created_at, updated_at) VALUES ('l` + o + `','s` + o + `','Lista',now(),now())`,
		} {
			if err := db.Exec(s).Error; err != nil {
				t.Fatal(err)
			}
		}
	}
	return db
}

// fill gives every unit its vector through the real filler.
func fill(t *testing.T, db *gorm.DB, client *embedder.Client) {
	t.Helper()
	f := NewEmbeddingFiller(repository.NewEmbeddingRepository(db), client)
	for range 10 {
		r, err := f.Round(context.Background())
		if err != nil {
			t.Fatal(err)
		}
		if r.Embedded == 0 {
			return
		}
	}
	t.Fatal("the filler never ran out of work")
}

func newHybridFake() *fakeSemantic {
	f := &fakeSemantic{queries: map[string][]float32{
		"when are invoices sent": vecAxis(1),
		"d-039":                  vecAxis(5),
		"facturas":               vecAxis(1),
	}}
	f.passage("Cobranza › Facturas", vecAxis(1))
	f.passage("Proveedores", vecAxis(2))
	f.passage("Cierre", vecAxis(5))
	f.passage("Notas", vecMix(5, 6, 0.95))
	return f
}

func pageTitles(hits []domain.SearchHit) []string {
	out := make([]string, len(hits))
	for i, h := range hits {
		out[i] = h.Title + "/" + string(h.Match)
	}
	return out
}

// With the service hung (held until the test ends, past a 20 ms timeout),
// answering 500, or not configured at all, every search answers exactly what
// the lexical search answers, field by field, `match` empty included, and
// never an error. The second pass with any word still runs.
//
// Breakage caught: a gate that hands out a vector it did not get (the
// semantic branch then runs empty and tags every hit `lexical`).
func TestEmbedderDownAnswersLexicalOnly(t *testing.T) {
	db := hybridDB(t)
	fake := newHybridFake()
	client := fake.serve(t)
	fill(t, db, client)
	repo := repository.NewSearchRepository(db)
	lexical := NewSearchService(repo)

	if NewSemanticSearch(nil, 0, DefaultSemanticMinSim, nil) != nil {
		t.Fatal("no embedder must mean no semantic branch")
	}
	for _, mode := range []string{"hang", "500"} {
		fake.setMode(mode)
		hybrid := NewSearchService(repo).WithSemantic(NewSemanticSearch(client, 20*time.Millisecond, DefaultSemanticMinSim, nil))
		for _, q := range []string{"facturas", "facturas viernes", "when are invoices sent"} {
			want, err := lexical.SearchWith(q, "org-1", "u-1", 8, domain.SearchForAgent())
			if err != nil {
				t.Fatal(err)
			}
			got, err := hybrid.SearchWith(q, "org-1", "u-1", 8, domain.SearchForAgent())
			if err != nil {
				t.Fatalf("%s, %q: %v", mode, q, err)
			}
			if !reflect.DeepEqual(got, want) {
				t.Fatalf("%s, %q:\n got %+v\nwant %+v", mode, q, got, want)
			}
			wantOrgs, _ := lexical.SearchOrgsWith(q, []string{"org-1", "org-2"}, "u-1", 8, domain.SearchForAgent())
			gotOrgs, err := hybrid.SearchOrgsWith(q, []string{"org-1", "org-2"}, "u-1", 8, domain.SearchForAgent())
			if err != nil || !reflect.DeepEqual(gotOrgs, wantOrgs) {
				t.Fatalf("%s, %q across orgs: %v\n got %+v\nwant %+v", mode, q, err, gotOrgs, wantOrgs)
			}
		}
	}
	if r, _ := lexical.SearchWith("facturas viernes", "org-1", "u-1", 8, domain.SearchForAgent()); !r.Partial || len(r.Docs) == 0 {
		t.Fatalf("the premise does not hold: «facturas viernes» must go to the second pass: %+v", r)
	}
}

// One search across three orgs asks for the query's vector once, also while
// the service fails, and the same query again not at all.
//
// Breakages caught: asking inside the per-org search (three calls, and three
// failures that open the breaker in one search); no cache.
func TestQueryIsEmbeddedOncePerSearch(t *testing.T) {
	db := hybridDB(t)
	fake := newHybridFake()
	client := fake.serve(t)
	fill(t, db, client)
	svc := NewSearchService(repository.NewSearchRepository(db)).
		WithSemantic(NewSemanticSearch(client, time.Second, DefaultSemanticMinSim, nil))

	res, err := svc.SearchOrgsWith("facturas", []string{"org-1", "org-2", "org-3"}, "u-1", 8, domain.SearchForAgent())
	if err != nil {
		t.Fatal(err)
	}
	if n := fake.qcalls.Load(); n != 1 {
		t.Fatalf("%d query embeddings for one search across three orgs", n)
	}
	if len(res.Docs) == 0 || res.Docs[0].Match != domain.BranchBoth {
		t.Fatalf("«facturas» is found by both branches: %v", pageTitles(res.Docs))
	}
	svc.SearchOrgsWith("facturas", []string{"org-1", "org-2", "org-3"}, "u-1", 8, domain.SearchForAgent())
	if n := fake.qcalls.Load(); n != 1 {
		t.Fatalf("a repeated query was embedded again: %d calls", n)
	}

	// Failing answers are not cached: one search must still make one call,
	// or a single search across three orgs would open the breaker by itself.
	fake.setMode("500")
	failing := NewSearchService(repository.NewSearchRepository(db)).
		WithSemantic(NewSemanticSearch(client, time.Second, DefaultSemanticMinSim, nil))
	failing.SearchOrgsWith("cobranza", []string{"org-1", "org-2", "org-3"}, "u-1", 8, domain.SearchForAgent())
	if n := fake.qcalls.Load(); n != 2 {
		t.Fatalf("a search across three orgs against a failing service made %d calls", n-1)
	}
}

// Through the service: a code query keeps its exact lexical hit first. With
// plain RRF «Notas» (second in both branches) would beat «Tipo de cambio
// d-039» (first in the lexical one only).
//
// Breakage caught: dropping LooksLikeCode from the service.
func TestCodesStayFirstThroughTheService(t *testing.T) {
	db := hybridDB(t)
	fake := newHybridFake()
	client := fake.serve(t)
	fill(t, db, client)
	repo := repository.NewSearchRepository(db)

	lex, _ := NewSearchService(repo).SearchWith("d-039", "org-1", "u-1", 8, domain.SearchForAgent())
	if len(lex.Docs) != 2 || lex.Docs[0].Title != "Tipo de cambio d-039" || lex.Docs[1].Title != "Notas" {
		t.Fatalf("the premise does not hold, lexical: %v", pageTitles(lex.Docs))
	}
	svc := NewSearchService(repo).WithSemantic(NewSemanticSearch(client, time.Second, DefaultSemanticMinSim, nil))
	res, err := svc.SearchWith("d-039", "org-1", "u-1", 8, domain.SearchForAgent())
	if err != nil {
		t.Fatal(err)
	}
	want := []string{"Tipo de cambio d-039/lexical", "Notas/both", "Cierre/semantic"}
	if fmt.Sprint(pageTitles(res.Docs)) != fmt.Sprint(want) {
		t.Fatalf("got %v, want %v", pageTitles(res.Docs), want)
	}
}

// A question in English over Spanish text: no word matches, the semantic
// branch finds the section, and the search is recorded as a `semantic`
// miss. Junk finds nothing above the floor and is recorded as `none`.
//
// Breakages caught: no floor (junk gets the nearest neighbours); recording a
// semantic-only answer as anything else.
func TestSemanticOnlyIsRecordedAsSuch(t *testing.T) {
	db := hybridDB(t)
	fake := newHybridFake()
	client := fake.serve(t)
	fill(t, db, client)
	svc := NewSearchService(repository.NewSearchRepository(db)).
		WithSemantic(NewSemanticSearch(client, time.Second, DefaultSemanticMinSim, nil))

	res, err := svc.SearchWith("when are invoices sent", "org-1", "u-1", 8, domain.SearchForAgent())
	if err != nil {
		t.Fatal(err)
	}
	if len(res.Docs) != 1 || res.Docs[0].Section != "Facturas" || res.Docs[0].Match != domain.BranchSemantic || res.Partial {
		t.Fatalf("the English question: %+v", res.Docs)
	}
	junk, err := svc.SearchWith("pokemon cards price", "org-1", "u-1", 8, domain.SearchForAgent())
	if err != nil {
		t.Fatal(err)
	}
	if !junk.NothingForAnAgent() {
		t.Fatalf("junk found %v", pageTitles(junk.Docs))
	}
	for _, x := range []struct {
		q string
		r domain.SearchResults
	}{{"when are invoices sent", res}, {"pokemon cards price", junk}} {
		if err := svc.RecordMiss("u-1", "org-1", x.q, x.r.MissKind()); err != nil {
			t.Fatal(err)
		}
	}
	var rows []struct{ Query, Kind string }
	db.Raw(`SELECT query, kind FROM search_misses ORDER BY query`).Scan(&rows)
	if fmt.Sprint(rows) != "[{pokemon cards price none} {when are invoices sent semantic}]" {
		t.Fatalf("recorded: %v", rows)
	}
}

// The second round («any of the words») is decided on the lexical branch
// alone. «invoices proveedores»: no page has both words, the semantic
// branch finds Cobranza › Facturas by meaning, and the second round still
// runs and finds Proveedores, which goes first. In one org and across orgs.
//
// Breakage caught: deciding the second round on NothingForAnAgent (the
// semantic neighbour skips it: only Cobranza, not partial), which lost 20
// right answers in the production exam of 08-12.
func TestASemanticHitDoesNotSkipTheSecondRound(t *testing.T) {
	db := hybridDB(t)
	fake := newHybridFake()
	fake.queries["invoices proveedores"] = vecAxis(1)
	fake.queries["invoices tostadora"] = vecAxis(1)
	client := fake.serve(t)
	fill(t, db, client)
	svc := NewSearchService(repository.NewSearchRepository(db)).
		WithSemantic(NewSemanticSearch(client, time.Second, DefaultSemanticMinSim, nil))

	want := "[Proveedores/lexical Cobranza/semantic]"
	one, err := svc.SearchWith("invoices proveedores", "org-1", "u-1", 8, domain.SearchForAgent())
	if err != nil {
		t.Fatal(err)
	}
	if got := fmt.Sprint(pageTitles(one.Docs)); got != want || !one.Partial {
		t.Fatalf("one org: %s partial=%v, want %s partial", got, one.Partial, want)
	}
	orgs, err := svc.SearchOrgsWith("invoices proveedores", []string{"org-1", "org-2"}, "u-1", 8, domain.SearchForAgent())
	if err != nil {
		t.Fatal(err)
	}
	if got := fmt.Sprint(pageTitles(orgs.Docs)); got != want || !orgs.Partial {
		t.Fatalf("across orgs: %s partial=%v, want %s partial", got, orgs.Partial, want)
	}
	// A second round that finds nothing leaves the semantic hits as they were.
	alone, err := svc.SearchOrgsWith("invoices tostadora", []string{"org-1", "org-2"}, "u-1", 8, domain.SearchForAgent())
	if err != nil {
		t.Fatal(err)
	}
	if got := fmt.Sprint(pageTitles(alone.Docs)); got != "[Cobranza/semantic]" || alone.Partial {
		t.Fatalf("an empty second round: %s partial=%v", got, alone.Partial)
	}
}
