package main

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
	"time"

	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/adapters/embedder"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

func TestCategorize(t *testing.T) {
	for q, want := range map[string]string{
		"1b0add6d-0909-43eb-8135-bc8ecd0f282c": CatRef,
		"proteus-12":                           CatRef,
		"9471128305":                           CatRef,
		"d-039":                                CatCode,
		"PED-4471":                             CatRef, // a Jira key
		"command-and-control-687":              CatRef,
		"fx_rate_used":                         CatCode,
		"Tostatronic":                          CatName,
		"compromisos incumplidos de mayo":      CatPhrase,
		"how are invoices issued":              CatEnglish,
		"zzxx qqpp":                            CatJunk,
		"zzxx 99991 qqpp":                      CatJunk,
		"aaa bbb":                              CatJunk,
	} {
		if got := Categorize(q); got != want {
			t.Errorf("Categorize(%q) = %s, want %s", q, got, want)
		}
	}
}

func TestFirstDocChanged(t *testing.T) {
	a := domain.SearchHit{Kind: domain.SearchDoc, ID: "a", Link: "/a"}
	b := domain.SearchHit{Kind: domain.SearchDoc, ID: "b", Link: "/b"}
	for _, c := range []struct {
		lex, hyb []domain.SearchHit
		want     bool
	}{
		{nil, []domain.SearchHit{a}, false},
		{[]domain.SearchHit{a}, []domain.SearchHit{a, b}, false},
		{[]domain.SearchHit{a}, []domain.SearchHit{b, a}, true},
		{[]domain.SearchHit{a}, nil, true},
	} {
		if got := firstDocChanged(c.lex, c.hyb); got != c.want {
			t.Errorf("firstDocChanged(%v, %v) = %v", c.lex, c.hyb, got)
		}
	}
}

// examDSN: a DSN for database `name` on the test server.
func examDSN(name string) string {
	return fmt.Sprintf("host=%s port=%s user=%s password=%s dbname=%s sslmode=%s",
		repository.GetEnv("DB_HOST", "localhost"), repository.GetEnv("DB_PORT", "5432"),
		repository.GetEnv("DB_USER", "postgres"), repository.GetEnv("DB_PASSWORD", ""),
		name, repository.GetEnv("DB_SSLMODE", "disable"))
}

// throwawayDB creates a database of its own and returns a writable
// connection to it and its DSN.
func throwawayDB(t *testing.T, name string) (*gorm.DB, string) {
	t.Helper()
	if repository.GetEnv("DB_HOST", "") == "" {
		t.Skip("no database configured")
	}
	admin, err := gorm.Open(postgres.Open(examDSN(repository.GetEnv("DB_NAME", "cac"))), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatalf("DB_HOST is set but the database does not answer (a skipped test is not a green one): %v", err)
	}
	admin.Exec("DROP DATABASE IF EXISTS " + name + " WITH (FORCE)")
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatalf("DB_HOST is set but a throwaway database cannot be created: %v", err)
	}
	db, err := gorm.Open(postgres.Open(examDSN(name)), &gorm.Config{Logger: logger.Discard})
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
	return db, examDSN(name)
}

// Every connection the exam opens refuses to write, also several at once
// (each pooled connection, not only the first), and also inside an explicit
// transaction.
//
// Breakage caught: dropping the default_transaction_read_only startup
// parameter (the insert goes through); setting it with a plain SET on the
// first connection only (the concurrent inserts land on other connections).
func TestTheExamConnectionCannotWrite(t *testing.T) {
	rw, dsn := throwawayDB(t, "cac_test_searchexam_ro")
	if err := rw.Exec(`CREATE TABLE scratch (n int)`).Error; err != nil {
		t.Fatal(err)
	}
	ro, err := OpenReadOnly(dsn)
	if err != nil {
		t.Fatal(err)
	}
	var wg sync.WaitGroup
	errs := make([]error, 8)
	for i := range errs {
		wg.Add(1)
		go func(i int) {
			defer wg.Done()
			errs[i] = ro.Transaction(func(tx *gorm.DB) error {
				if err := tx.Exec(`SELECT pg_sleep(0.05)`).Error; err != nil {
					return err
				}
				return tx.Exec(`INSERT INTO scratch VALUES (?)`, i).Error
			})
		}(i)
	}
	wg.Wait()
	for i, err := range errs {
		if err == nil || !strings.Contains(err.Error(), "read-only") {
			t.Errorf("write %d: want a read-only refusal, got %v", i, err)
		}
	}
	var n int64
	rw.Raw(`SELECT count(*) FROM scratch`).Scan(&n)
	if n != 0 {
		t.Fatalf("the read-only connection wrote %d rows", n)
	}
}

func axis(k int) []float32 {
	v := make([]float32, domain.EmbeddingDims)
	v[k] = 1
	return v
}

// fakeEmbedder: a passage containing "facturas" and the query "when are
// invoices issued" share axis 1; everything else is far from everything.
func fakeEmbedder(t *testing.T) *embedder.Client {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path == "/healthz" {
			_ = json.NewEncoder(w).Encode(map[string]any{"ok": true, "model": "fake@1", "dims": domain.EmbeddingDims})
			return
		}
		var req struct {
			Kind  string   `json:"kind"`
			Texts []string `json:"texts"`
		}
		_ = json.NewDecoder(r.Body).Decode(&req)
		vecs := make([][]float32, len(req.Texts))
		for i, text := range req.Texts {
			switch {
			case req.Kind == domain.EmbedKindQuery && text == "when are invoices issued":
				vecs[i] = axis(1)
			case req.Kind == domain.EmbedKindQuery:
				vecs[i] = axis(300)
			case strings.Contains(strings.ToLower(text), "facturas"):
				vecs[i] = axis(1)
			default:
				vecs[i] = axis(domain.EmbeddingDims - 1)
			}
		}
		_ = json.NewEncoder(w).Encode(map[string]any{"model": "fake@1", "dims": domain.EmbeddingDims, "embeddings": vecs})
	}))
	t.Cleanup(srv.Close)
	return embedder.New(srv.URL)
}

// The exam replays every miss inside the searcher's fence, prints both runs
// with what found each hit, and leaves search_misses as it found it.
//
// Breakages caught: searching the row's org for a user who left it (the
// former member's miss would show org-2's page); replaying a row without an
// org across the user's orgs (it would find Cobranza); the hybrid run built
// without the semantic branch (the English query finds nothing); losing the
// similarity of a semantic hit; a code whose first doc changes going
// unreported (checked by the totals line).
func TestTheExamReplaysMissesInTheirFenceAndRecordsNone(t *testing.T) {
	rw, dsn := throwawayDB(t, "cac_test_searchexam")
	if err := rw.Exec(`CREATE EXTENSION IF NOT EXISTS vector`).Error; err != nil {
		t.Fatalf("the test database needs pgvector (pgvector/pgvector image): %v", err)
	}
	if err := rw.AutoMigrate(
		&domain.Organization{}, &domain.OrgMembership{}, &domain.TaskSpace{}, &domain.TaskFolder{}, &domain.TaskList{},
		&domain.User{}, &domain.Doc{}, &domain.DocTab{}, &domain.DocVersion{}, &domain.DocAttachment{},
		&domain.DocPage{}, &domain.DocPagePoint{}, &domain.DocPointMessage{}, &domain.DocPointMessageFile{},
		&domain.DocShareResponder{}, &domain.DocPageVersion{}, &domain.Item{}, &domain.Note{},
		&domain.DocSection{}, &domain.GraphLink{}, &domain.ItemComment{}, &domain.Decision{}, &domain.Incident{},
		&domain.ExternalRef{}, &domain.GitHubRepo{}, &domain.RepoDoc{}, &domain.SearchMiss{},
	); err != nil {
		t.Fatal(err)
	}
	if err := repository.EnsureSearchIndexes(rw); err != nil {
		t.Fatal(err)
	}
	if err := repository.EnsureSearchEmbeddings(rw); err != nil {
		t.Fatal(err)
	}
	for _, o := range []string{"1", "2"} {
		for _, s := range []string{
			`INSERT INTO task_spaces (id, org_id, name, rank, created_at, updated_at) VALUES ('s` + o + `','org-` + o + `','Espacio',0.5,now(),now())`,
			`INSERT INTO task_lists (id, space_id, name, created_at, updated_at) VALUES ('l` + o + `','s` + o + `','Lista',now(),now())`,
		} {
			if err := rw.Exec(s).Error; err != nil {
				t.Fatal(err)
			}
		}
	}
	if err := rw.Exec(`INSERT INTO org_memberships (org_id, user_id, role, created_at) VALUES ('org-1','u-1','member',now())`).Error; err != nil {
		t.Fatal(err)
	}
	docs := repository.NewDocRepository(rw)
	for _, p := range []struct {
		org, list string
		req       domain.CreateDocPageRequest
	}{
		{"org-1", "l1", domain.CreateDocPageRequest{Title: "Cobranza", Body: "## Facturas\n\nLas facturas se emiten el día primero."}},
		{"org-1", "l1", domain.CreateDocPageRequest{Title: "Tipo de cambio d-039", Body: "La regla d-039 fija el tipo de cambio."}},
		{"org-2", "l2", domain.CreateDocPageRequest{Title: "Ajeno", Body: "Página de otra org: Ajeno."}},
	} {
		if _, err := docs.CreatePage(p.org, domain.DocOwnerList, p.list, p.req, "u-1"); err != nil {
			t.Fatal(err)
		}
	}
	client := fakeEmbedder(t)
	filler := service.NewEmbeddingFiller(repository.NewEmbeddingRepository(rw), client)
	for range 10 {
		r, err := filler.Round(context.Background())
		if err != nil {
			t.Fatal(err)
		}
		if r.Embedded == 0 {
			break
		}
	}
	now := time.Now()
	for i, m := range []struct {
		user, org, query string
		at               time.Time
	}{
		{"u-1", "org-1", "when are invoices issued", now},
		{"u-1", "org-1", "When are invoices issued", now.Add(-1 * time.Hour)},
		{"u-1", "", "when are invoices issued", now.Add(1 * time.Hour)},
		{"u-1", "org-1", "d-039", now.Add(-3 * time.Hour)},
		{"u-1", "org-2", "Ajeno", now.Add(-4 * time.Hour)},
		{"u-1", "", "Cobranza", now.Add(-5 * time.Hour)},
	} {
		if err := rw.Exec(`INSERT INTO search_misses (id, user_id, org_id, query, kind, created_at) VALUES (?,?,?,?,'none',?)`,
			fmt.Sprintf("m%d", i), m.user, m.org, m.query, m.at).Error; err != nil {
			t.Fatal(err)
		}
	}

	ro, err := OpenReadOnly(dsn)
	if err != nil {
		t.Fatal(err)
	}
	var out bytes.Buffer
	exam := Exam{
		DB:      ro,
		Lexical: service.NewSearchService(repository.NewSearchRepository(ro)),
		Hybrid: service.NewSearchService(repository.NewSearchRepository(ro)).
			WithSemantic(service.NewSemanticSearch(client, 2*time.Second, 0.82, nil)),
		Limit: 8,
		Out:   &out,
	}
	if err := exam.Run(now.AddDate(0, 0, -30)); err != nil {
		t.Fatal(err)
	}
	got := out.String()

	english := block(got, "invoices issued")
	if !strings.Contains(english, "×3") || !strings.Contains(english, "[english]") {
		t.Errorf("the spellings (including a no-org row) collapse to one org-scoped miss of category english:\n%s", english)
	}
	if !strings.Contains(english, "lexical: 0 docs") {
		t.Errorf("the lexical run should find nothing for the English query:\n%s", english)
	}
	if !strings.Contains(english, "«Cobranza» § Facturas · match semantic · sim 1.000") {
		t.Errorf("the hybrid run should find Cobranza by meaning, with its similarity:\n%s", english)
	}
	code := block(got, "«d-039»")
	if !strings.Contains(code, "[code]") || strings.Count(code, "doc 1. «Tipo de cambio d-039»") != 2 {
		t.Errorf("the code is first in both runs:\n%s", code)
	}
	if !strings.Contains(got, "refs and codes: every first lexical doc is still first") {
		t.Errorf("the totals must say the codes kept their first doc:\n%s", got)
	}
	former := block(got, "«Ajeno»")
	if !strings.Contains(former, "no longer a member") || strings.Contains(former, "doc 1.") {
		t.Errorf("a miss in an org the user left is not searched there:\n%s", former)
	}
	noOrg := block(got, "«Cobranza»")
	if !strings.Contains(noOrg, "no org recorded") || strings.Contains(noOrg, "doc 1.") {
		t.Errorf("a miss without an org is skipped, not searched across the user's orgs:\n%s", noOrg)
	}
	if !strings.Contains(got, "== totals: 4 queries, 2 skipped (1 without an org, 1 no longer a member) ==") {
		t.Errorf("the totals must count the skipped misses by why:\n%s", got)
	}
	if !strings.Contains(got, "english\t1\t0\t1\t0\t1\t1") {
		t.Errorf("totals for english: want 1 query, found by the hybrid only:\n%s", got)
	}

	var n int64
	rw.Raw(`SELECT count(*) FROM search_misses`).Scan(&n)
	if n != 6 {
		t.Fatalf("the exam recorded misses: %d rows, want 6", n)
	}
}

// block: the lines printed for the miss whose header contains `marker`.
func block(out, marker string) string {
	for _, b := range strings.Split(out, "\n#") {
		head, _, _ := strings.Cut(b, "\n")
		if strings.Contains(head, marker) {
			return b
		}
	}
	return ""
}

// The hybrid run needs the embedder, and SEARCH_SEMANTIC on or -force-hybrid:
// production keeps the live search lexical and is still measured.
//
// Breakage caught: -force-hybrid ignored (the off deployment cannot be
// measured); the hybrid run built with SEARCH_SEMANTIC off and no flag (a
// run that says "hybrid" about a search nobody gets).
func TestTheHybridRunIsArmedOnlyWhenOnOrForced(t *testing.T) {
	for _, c := range []struct {
		force    bool
		env      string
		embedder bool
		ok       bool
	}{
		{false, "on", true, true},
		{false, " On ", true, true},
		{false, "", true, false},
		{false, "off", true, false},
		{true, "", true, true},
		{true, "off", true, true},
		{true, "on", false, false},
	} {
		if err := hybridAllowed(c.force, c.env, c.embedder); (err == nil) != c.ok {
			t.Errorf("force=%v SEARCH_SEMANTIC=%q embedder=%v: %v", c.force, c.env, c.embedder, err)
		}
	}
}
