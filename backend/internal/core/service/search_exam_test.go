package service

import (
	"context"
	_ "embed"
	"encoding/json"
	"fmt"
	"math"
	"os"
	"strings"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/adapters/embedder"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// The search exam (command-and-control-693, 5a): an invented Spanish corpus
// and queries shaped like the failures agents really had (natural phrases,
// English over Spanish text, codes and proper names, junk), run against the
// real embedder. Nothing here is a client's: the real-data exam lives in
// cac, not in the repo.
//
// It only runs with EMBEDDER_URL set (CI starts the image). With it set, a
// service that does not answer fails: a skipped exam is not a passed one.
//
//go:embed testdata/search_exam/corpus.json
var examCorpus []byte

type examPage struct {
	Title string `json:"title"`
	Body  string `json:"body"`
}

type examQuery struct {
	Category string   `json:"category"`
	Query    string   `json:"query"`
	Want     []string `json:"want"` // «Page › Section», or just «Page» when it has no headings
}

type examData struct {
	Pages   []examPage  `json:"pages"`
	Queries []examQuery `json:"queries"`
}

func examLabel(h domain.SearchHit) string {
	if h.Section == "" {
		return h.Title
	}
	return h.Title + " › " + h.Section
}

// rankOf: the 1-based position of the first wanted section among the hits
// (a repeated label counts once), 0 when absent.
func rankOf(hits []domain.SearchHit, want []string) int {
	seen := map[string]bool{}
	pos := 0
	for _, h := range hits {
		l := examLabel(h)
		if seen[l] {
			continue
		}
		seen[l] = true
		pos++
		for _, w := range want {
			if l == w {
				return pos
			}
		}
	}
	return 0
}

// ndcg10: binary relevance over distinct sections.
func ndcg10(hits []domain.SearchHit, want []string) float64 {
	var dcg float64
	seen := map[string]bool{}
	pos := 0
	for _, h := range hits {
		l := examLabel(h)
		if seen[l] {
			continue
		}
		seen[l] = true
		pos++
		if pos > 10 {
			break
		}
		for _, w := range want {
			if l == w {
				dcg += 1 / math.Log2(float64(pos)+1)
			}
		}
	}
	var ideal float64
	for i := 1; i <= min(len(want), 10); i++ {
		ideal += 1 / math.Log2(float64(i)+1)
	}
	if ideal == 0 {
		return 0
	}
	return dcg / ideal
}

type examRun struct {
	q    examQuery
	hits []domain.SearchHit
	rank int
}

func runExam(t *testing.T, svc *SearchService, queries []examQuery) []examRun {
	t.Helper()
	out := make([]examRun, len(queries))
	for i, q := range queries {
		res, err := svc.SearchWith(q.Query, "org-1", "u-1", 10, domain.SearchForAgent())
		if err != nil {
			t.Fatalf("%q: %v", q.Query, err)
		}
		out[i] = examRun{q: q, hits: res.Docs, rank: rankOf(res.Docs, q.Want)}
	}
	return out
}

// semanticHits: hits the semantic branch put in. The lexical second pass
// (any word) answers a query made of words like «de» or «la» on its own, with
// or without embeddings; that is not what the floor is for.
func semanticHits(hits []domain.SearchHit) int {
	n := 0
	for _, h := range hits {
		if h.Match == domain.BranchSemantic || h.Match == domain.BranchBoth {
			n++
		}
	}
	return n
}

func natural(c string) bool { return c == "phrase" || c == "english" }

type examScore struct {
	n       int
	ndcg    float64
	atFive  int
	atOne   int
	answers int
}

func score(runs []examRun, keep func(string) bool) examScore {
	var s examScore
	for _, r := range runs {
		if !keep(r.q.Category) {
			continue
		}
		s.n++
		s.ndcg += ndcg10(r.hits, r.q.Want)
		if r.rank >= 1 && r.rank <= 5 {
			s.atFive++
		}
		if r.rank == 1 {
			s.atOne++
		}
		if r.q.Category == "junk" && semanticHits(r.hits) > 0 {
			s.answers++
		}
	}
	if s.n > 0 {
		s.ndcg /= float64(s.n)
	}
	return s
}

// The hybrid answers the natural-language and English queries the lexical
// search cannot, keeps every code and name first, and answers junk with
// nothing. Prints the table (go test -v) and the sweep of the similarity
// floor that DefaultSemanticMinSim was calibrated on.
//
// Measured 08-12-2026 with multilingual-e5-small-int8@f80102d3f2a1, floor
// 0.82, 13 pages and 43 queries (24 natural/English, 2 past the cut, 9 codes
// and names, 8 junk):
//   - natural/English: nDCG@10 0.33 lexical, 0.82 hybrid; found in the top 5
//     10 of 24 against 20 of 24; of the 14 the lexical search misses the
//     hybrid rescues 10 (71 %);
//   - codes and names: 1st in both;
//   - junk: one gibberish-with-digits query still gets semantic hits.
//
// Breakages caught (each applied by hand, the exam fails):
//   - lexical only (no vector branch): rescues 0 of 14;
//   - no `query: ` prefix (the query goes as a passage): rescues 8 of 14, and
//     6 junk queries get answers;
//   - no floor (DefaultSemanticMinSim 0): 8 junk queries get answers.
//
// Not caught here: dropping LooksLikeCode. On natural data e5 and the lexical
// branch agree on the exact page of a code, so plain RRF also puts it first;
// the divergence that needs the rule is built with chosen vectors in
// TestCodesStayFirstThroughTheService.
func TestSearchExam(t *testing.T) {
	url := strings.TrimSpace(os.Getenv("EMBEDDER_URL"))
	if url == "" {
		t.Skip("EMBEDDER_URL not set: the search exam needs the embedding service")
	}
	if repository.GetEnv("DB_HOST", "") == "" {
		t.Fatal("EMBEDDER_URL is set but DB_HOST is not: the exam needs the database, a skipped exam is not a passed one")
	}
	client := embedder.New(url)
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	model, err := client.Model(ctx)
	if err != nil {
		t.Fatalf("EMBEDDER_URL is set but the embedding service does not answer (a skipped exam is not a passed one): %v", err)
	}

	var data examData
	if err := json.Unmarshal(examCorpus, &data); err != nil {
		t.Fatal(err)
	}
	db := vectorSearchDB(t, "cac_test_search_exam")
	docs := repository.NewDocRepository(db)
	for _, p := range data.Pages {
		if _, err := docs.CreatePage("org-1", domain.DocOwnerList, "l1", domain.CreateDocPageRequest{Title: p.Title, Body: p.Body}, "u-1"); err != nil {
			t.Fatal(err)
		}
	}
	fill(t, db, client)

	repo := repository.NewSearchRepository(db)
	lexical := runExam(t, NewSearchService(repo), data.Queries)
	hybridAt := func(floor float64) []examRun {
		sem := NewSemanticSearch(client, 5*time.Second, floor, nil)
		return runExam(t, NewSearchService(repo).WithSemantic(sem), data.Queries)
	}
	hybrid := hybridAt(DefaultSemanticMinSim)

	all := func(string) bool { return true }
	cats := []struct {
		name string
		keep func(string) bool
	}{
		{"natural + English", natural},
		{"past the 512-token cut", func(c string) bool { return c == "tail" }},
		{"codes + names", func(c string) bool { return c == "code" || c == "name" }},
		{"all with an answer", func(c string) bool { return c != "junk" }},
	}
	var tbl strings.Builder
	fmt.Fprintf(&tbl, "\nsearch exam · %s · floor %.2f · %d pages, %d queries\n", model, DefaultSemanticMinSim, len(data.Pages), len(data.Queries))
	fmt.Fprintf(&tbl, "%-24s %3s | %-22s | %-22s\n", "", "n", "lexical nDCG@10 / @5", "hybrid  nDCG@10 / @5")
	for _, c := range cats {
		l, h := score(lexical, c.keep), score(hybrid, c.keep)
		fmt.Fprintf(&tbl, "%-24s %3d | %5.2f   %2d/%-2d (1st %2d) | %5.2f   %2d/%-2d (1st %2d)\n",
			c.name, l.n, l.ndcg, l.atFive, l.n, l.atOne, h.ndcg, h.atFive, h.n, h.atOne)
	}
	junk := func(c string) bool { return c == "junk" }
	fmt.Fprintf(&tbl, "%-24s %3d | answered %-12d | answered %d\n", "junk, semantic hits (0)", score(lexical, junk).n, score(lexical, junk).answers, score(hybrid, junk).answers)
	fmt.Fprintf(&tbl, "\nfloor sweep (natural + English found@5 of %d, junk answered of %d)\n", score(hybrid, natural).n, score(hybrid, junk).n)
	for _, floor := range []float64{0, 0.78, 0.80, 0.81, 0.82, 0.83, 0.84, 0.85, 0.86, 0.88} {
		r := hybridAt(floor)
		fmt.Fprintf(&tbl, "  %.2f  found %2d  junk %d\n", floor, score(r, natural).atFive, score(r, junk).answers)
	}
	for _, r := range hybrid {
		if natural(r.q.Category) && r.rank == 0 {
			fmt.Fprintf(&tbl, "missed: %q → want %v\n", r.q.Query, r.q.Want)
		}
	}
	t.Log(tbl.String())

	// The 70 % of the plan: of the natural-language and English queries the
	// lexical search does not find in its top 5, the hybrid finds this share.
	var lexMiss, rescued int
	for i, l := range lexical {
		if natural(l.q.Category) && (l.rank == 0 || l.rank > 5) {
			lexMiss++
			if r := hybrid[i].rank; r >= 1 && r <= 5 {
				rescued++
			}
		}
	}
	if lexMiss < 12 {
		t.Fatalf("the premise does not hold: the lexical search misses only %d of %d natural/English queries", lexMiss, score(lexical, natural).n)
	}
	t.Logf("rescued: %d of the %d natural/English queries the lexical search misses in its top 5", rescued, lexMiss)
	if share := float64(rescued) / float64(lexMiss); share < 0.7 {
		t.Errorf("the hybrid rescues %d of the %d natural/English queries the lexical search misses (%.0f%%), the plan asks for 70%%", rescued, lexMiss, 100*share)
	}
	if l, h := score(lexical, all), score(hybrid, all); h.ndcg < l.ndcg {
		t.Errorf("the hybrid is worse than the lexical search overall: nDCG@10 %.2f against %.2f", h.ndcg, l.ndcg)
	}
	if h := score(hybrid, natural); h.ndcg < 0.6 {
		t.Errorf("natural/English nDCG@10 is %.2f, the minimum is 0.60", h.ndcg)
	}

	// What already worked keeps working, and first.
	for i, r := range hybrid {
		if r.q.Category != "code" && r.q.Category != "name" {
			continue
		}
		if lexical[i].rank != 1 {
			t.Errorf("the premise does not hold, %q is not first lexically (%d)", r.q.Query, lexical[i].rank)
		}
		if r.rank != 1 {
			t.Errorf("%q must stay first, it is at %d: %v", r.q.Query, r.rank, pageTitles(r.hits))
		}
	}

	// Junk gets (almost) nothing from the semantic branch, so search_misses
	// keeps counting it. One leak is measured at the default floor: a
	// gibberish query with digits («zzxx 99991 qqpp») lands at 0.82-0.83 from
	// two sections about codes. Raising the floor to 0.84 closes it and costs
	// 4 of the 24 right answers, so it stays open and is recorded as a
	// `semantic` miss. A second leak is a floor that moved down.
	const junkLeaks = 1
	leaks := 0
	for _, r := range hybrid {
		if r.q.Category == "junk" && semanticHits(r.hits) > 0 {
			leaks++
			t.Logf("junk that got semantic hits: %q: %v", r.q.Query, pageTitles(r.hits))
		}
	}
	if leaks > junkLeaks {
		t.Errorf("%d junk queries get semantic hits above the floor, at most %d are known", leaks, junkLeaks)
	}
}
