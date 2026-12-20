package service

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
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

// fillerDB: a throwaway database with pgvector, the doc tables, the search
// setups, a list «Lista» (id l) in org-1 and one page with two sections.
// Three units: the page's lead and its two sections.
func fillerDB(t *testing.T) *gorm.DB {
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
	const name = "cac_test_embedding_filler"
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
		&domain.TaskSpace{}, &domain.TaskFolder{}, &domain.TaskList{}, &domain.User{},
		&domain.Doc{}, &domain.DocTab{}, &domain.DocVersion{}, &domain.DocAttachment{},
		&domain.DocPage{}, &domain.DocPagePoint{}, &domain.DocPointMessage{}, &domain.DocPointMessageFile{},
		&domain.DocShareResponder{}, &domain.DocPageVersion{}, &domain.Item{},
		&domain.DocSection{}, &domain.GraphLink{}, &domain.ItemComment{}, &domain.Decision{}, &domain.Incident{},
		&domain.ExternalRef{}, &domain.GitHubRepo{}, &domain.RepoDoc{},
	); err != nil {
		t.Fatal(err)
	}
	if err := repository.EnsureSearchIndexes(db); err != nil {
		t.Fatal(err)
	}
	if err := repository.EnsureSearchEmbeddings(db); err != nil {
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
	if _, err := repository.NewDocRepository(db).CreatePage("org-1", domain.DocOwnerList, "l",
		domain.CreateDocPageRequest{Title: "Cobranza", Body: "Cómo cobramos.\n\n## Facturas\n\nEl día 1.\n\n## Recordatorios\n\nA los 15 días."}, "u-1"); err != nil {
		t.Fatal(err)
	}
	return db
}

// fakeEmbedder serves the /embed contract of 687. `hold`, when set, makes the
// first /embed wait until it is closed, after saying so on `entered`.
type fakeEmbedder struct {
	mu        sync.Mutex
	model     string
	embedDims int
	calls     atomic.Int32
	hold      chan struct{}
	entered   chan struct{}
}

func (f *fakeEmbedder) serve(t *testing.T) *embedder.Client {
	t.Helper()
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		f.mu.Lock()
		model, dims := f.model, f.embedDims
		f.mu.Unlock()
		switch r.URL.Path {
		case "/healthz":
			json.NewEncoder(w).Encode(map[string]any{"ok": true, "model": model, "dims": domain.EmbeddingDims})
		case "/embed":
			n := f.calls.Add(1)
			if n == 1 && f.hold != nil {
				f.entered <- struct{}{}
				<-f.hold
			}
			var req struct{ Texts []string }
			json.NewDecoder(r.Body).Decode(&req)
			vecs := make([][]float32, len(req.Texts))
			for i := range vecs {
				vecs[i] = make([]float32, dims)
				vecs[i][0] = 1
			}
			json.NewEncoder(w).Encode(map[string]any{"model": model, "dims": dims, "embeddings": vecs})
		default:
			http.NotFound(w, r)
		}
	}))
	t.Cleanup(srv.Close)
	return embedder.New(srv.URL)
}

func vectorRows(t *testing.T, db *gorm.DB) map[string]int {
	t.Helper()
	var rows []struct {
		Model string
		N     int
	}
	if err := db.Raw(`SELECT model, count(*) AS n FROM search_embeddings GROUP BY model`).Scan(&rows).Error; err != nil {
		t.Fatal(err)
	}
	out := map[string]int{}
	for _, r := range rows {
		out[r.Model] = r.N
	}
	return out
}

// Two replicas run the filler against one database. While one is inside its
// /embed call (held by a gate, no clock), the other's round neither asks the
// service nor writes: the same work is not spent twice.
//
// Breakage caught: dropping pg_try_advisory_xact_lock (the second round calls
// /embed, a second call).
func TestFillerOnlyOneReplicaWorksAtATime(t *testing.T) {
	db := fillerDB(t)
	fake := &fakeEmbedder{model: "fake-e5@1", embedDims: domain.EmbeddingDims,
		hold: make(chan struct{}), entered: make(chan struct{}, 1)}
	client := fake.serve(t)
	// Registered after serve, so it runs before srv.Close: a failure while the
	// first call is held must not leave Close waiting on it forever.
	var release sync.Once
	open := func() { release.Do(func() { close(fake.hold) }) }
	t.Cleanup(open)
	first := NewEmbeddingFiller(repository.NewEmbeddingRepository(db), client)
	second := NewEmbeddingFiller(repository.NewEmbeddingRepository(db), client)

	var r1 FillRound
	var err1 error
	done := make(chan struct{})
	go func() {
		defer close(done)
		r1, err1 = first.Round(context.Background())
	}()
	<-fake.entered

	r2, err := second.Round(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if !r2.Skipped || r2.Embedded != 0 {
		t.Fatalf("the second replica worked while the first held the lock: %+v", r2)
	}
	if n := fake.calls.Load(); n != 1 {
		t.Fatalf("/embed was called %d times while one replica held the lock", n)
	}

	open()
	<-done
	if err1 != nil {
		t.Fatal(err1)
	}
	if r1.Skipped || r1.Embedded != 3 {
		t.Fatalf("first round: %+v", r1)
	}
	if got := vectorRows(t, db); got["fake-e5@1"] != 3 {
		t.Fatalf("rows: %v", got)
	}
}

// A service answering vectors of another width is an outage: the round fails
// and nothing is written.
//
// Breakage caught: a round that swallows the /embed error and reports
// success. The client's own dims checks are guarded in adapters/embedder.
func TestFillerWritesNothingWhenTheDimsDoNotMatch(t *testing.T) {
	db := fillerDB(t)
	fake := &fakeEmbedder{model: "old-e5@1", embedDims: 384}
	f := NewEmbeddingFiller(repository.NewEmbeddingRepository(db), fake.serve(t))
	if _, err := f.Round(context.Background()); err == nil {
		t.Fatal("a 384-wide answer was accepted")
	}
	if got := vectorRows(t, db); len(got) != 0 {
		t.Fatalf("rows written from a bad answer: %v", got)
	}
}

// The filler fills, then idles; when the service switches models it fills
// the new one and, once it covers everything, drops the old rows.
//
// Breakages caught: not learning the model every round (the switch is never
// seen); dropping other models before the new one covers every unit; a round
// with nothing pending that still calls /embed.
func TestFillerFollowsAModelSwitch(t *testing.T) {
	db := fillerDB(t)
	fake := &fakeEmbedder{model: "e5@1", embedDims: domain.EmbeddingDims}
	f := NewEmbeddingFiller(repository.NewEmbeddingRepository(db), fake.serve(t))
	f.batch = 2
	ctx := context.Background()

	round := func() FillRound {
		t.Helper()
		r, err := f.Round(ctx)
		if err != nil {
			t.Fatal(err)
		}
		return r
	}
	if r := round(); r.Embedded != 2 {
		t.Fatalf("first round: %+v", r)
	}
	if r := round(); r.Embedded != 1 {
		t.Fatalf("second round: %+v", r)
	}
	before := fake.calls.Load()
	if r := round(); r.Embedded != 0 {
		t.Fatalf("idle round: %+v", r)
	}
	if fake.calls.Load() != before {
		t.Fatal("/embed called with nothing pending")
	}

	fake.mu.Lock()
	fake.model = "e5@2"
	fake.mu.Unlock()
	if r := round(); r.Embedded != 2 {
		t.Fatalf("first round after the switch: %+v", r)
	}
	if got := vectorRows(t, db); got["e5@1"] != 3 || got["e5@2"] != 2 {
		t.Fatalf("the old model must stay until the new one covers everything: %v", got)
	}
	round()
	round()
	if got := vectorRows(t, db); len(got) != 1 || got["e5@2"] != 3 {
		t.Fatalf("after covering everything only the new model stays: %v", got)
	}
}

// fillerRound runs one round and fails the test on an error.
func fillerRound(t *testing.T, f *EmbeddingFiller) FillRound {
	t.Helper()
	r, err := f.Round(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	return r
}

// Once a round finds nothing to do, the next ones skip the pending query
// (it hashes every unit: 100-200 ms on production's ~4 000) until something
// it reads changes. Every change that alters a unit or its row must be seen:
// editing a section, renaming a page or the node a tab is named after,
// trashing and restoring a page, a new tab, vectors deleted under the
// filler, a section reconciled alone, a page restored by hand. And every 10
// minutes (of a fake clock) it looks anyway.
//
// Breakages caught: a stamp without doc_sections (the lone section waits),
// without doc_pages or their deleted_at (the rename, the trash and the hand
// restore wait), without
// task_lists (the renamed node's tab lead keeps its old text), without
// doc_tabs (the new tab waits), without search_embeddings (deleted vectors
// are not refilled); no 10-minute look.
func TestAnUnchangedCorpusSkipsThePendingQuery(t *testing.T) {
	db := fillerDB(t)
	fake := &fakeEmbedder{model: "e5@1", embedDims: domain.EmbeddingDims}
	f := NewEmbeddingFiller(repository.NewEmbeddingRepository(db), fake.serve(t))
	clock := time.Date(2026, 12, 8, 12, 0, 0, 0, time.UTC)
	f.now = func() time.Time { return clock }
	docs := repository.NewDocRepository(db)
	var page domain.DocPage
	if err := db.Where("title = ?", "Cobranza").First(&page).Error; err != nil {
		t.Fatal(err)
	}

	settle := func(step string) {
		t.Helper()
		for range 5 {
			if r := fillerRound(t, f); r.Unchanged {
				return
			}
		}
		t.Fatalf("%s: the filler never settled", step)
	}
	worked := func(step string) {
		t.Helper()
		r := fillerRound(t, f)
		if r.Unchanged || r.Embedded+int(r.Swept) == 0 {
			t.Fatalf("%s was not seen: %+v", step, r)
		}
		settle(step)
	}

	settle("the first fill")
	before := fake.calls.Load()
	if r := fillerRound(t, f); !r.Unchanged {
		t.Fatalf("an unchanged corpus ran the pending query: %+v", r)
	}
	if fake.calls.Load() != before {
		t.Fatal("an unchanged round called /embed")
	}

	body := "Cómo cobramos.\n\n## Facturas\n\nEl día 5.\n\n## Recordatorios\n\nA los 15 días."
	if err := docs.SavePage(&page, nil, &body, "u-1"); err != nil {
		t.Fatal(err)
	}
	worked("editing a section")

	title := "Cobranza y pagos"
	p, _ := docs.FindPage(page.DocID, page.ID)
	if err := docs.SavePage(p, &title, nil, "u-1"); err != nil {
		t.Fatal(err)
	}
	worked("renaming the page")

	if _, err := docs.SaveTab("org-1", domain.DocOwnerList, "l", domain.DocOverview, "Resumen de la lista.", "u-1"); err != nil {
		t.Fatal(err)
	}
	worked("a new tab")

	if err := db.Model(&domain.TaskList{}).Where("id = ?", "l").Update("name", "Lista nueva").Error; err != nil {
		t.Fatal(err)
	}
	worked("renaming the node a tab is named after")

	if _, err := docs.TrashPage(page.DocID, page.ID); err != nil {
		t.Fatal(err)
	}
	worked("trashing the page")
	if err := docs.RestorePage(page.DocID, page.ID); err != nil {
		t.Fatal(err)
	}
	worked("restoring the page")

	// Writes that touch only one table: a section reconciled on its own (the
	// boot backfill does), and a page restored by hand in SQL.
	if err := db.Exec(`UPDATE doc_sections SET own_text = 'El día 9.', updated_at = now()
		WHERE heading = 'Facturas' AND removed_at IS NULL`).Error; err != nil {
		t.Fatal(err)
	}
	worked("a section reconciled without its page")
	if _, err := docs.TrashPage(page.DocID, page.ID); err != nil {
		t.Fatal(err)
	}
	worked("trashing the page again")
	if err := db.Exec(`UPDATE doc_pages SET deleted_at = NULL WHERE id = ?`, page.ID).Error; err != nil {
		t.Fatal(err)
	}
	worked("a page restored by hand")

	if err := db.Exec(`DELETE FROM search_embeddings WHERE unit = 'lead'`).Error; err != nil {
		t.Fatal(err)
	}
	worked("vectors deleted under the filler")

	clock = clock.Add(10 * time.Minute)
	if r := fillerRound(t, f); r.Unchanged {
		t.Fatal("after 10 minutes the pending query must run even with an unchanged stamp")
	}
}

// Rounds come every 5 s while there is work, spread out to a minute while
// there is none, and back to 5 s as soon as one finds work. A failing
// service backs off to a minute too.
//
// Breakages caught: a fixed idle tick; never coming back to 5 s; no cap.
func TestFillerSpacesIdleRoundsAndComesBackWithWork(t *testing.T) {
	var s fillSchedule
	idle, work := FillRound{Unchanged: true}, FillRound{Embedded: 3}
	var got []time.Duration
	for range 6 {
		got = append(got, s.next(idle, nil))
	}
	if fmt.Sprint(got) != "[5s 10s 20s 40s 1m0s 1m0s]" {
		t.Fatalf("idle waits %v", got)
	}
	if w := s.next(work, nil); w != fillBusyTick {
		t.Fatalf("work after idling waits %v, want 5s", w)
	}
	if w := s.next(FillRound{Swept: 1}, nil); w != fillBusyTick {
		t.Fatalf("a sweep waits %v, want 5s", w)
	}
	got = got[:0]
	for range 6 {
		got = append(got, s.next(FillRound{}, errors.New("down")))
	}
	if fmt.Sprint(got) != "[10s 20s 40s 1m0s 1m0s 1m0s]" {
		t.Fatalf("failure waits %v", got)
	}
	if w := s.next(work, nil); w != fillBusyTick {
		t.Fatalf("work after failures waits %v", w)
	}
}
