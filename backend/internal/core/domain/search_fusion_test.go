package domain

import (
	"fmt"
	"testing"
)

func docHit(id string) SearchHit {
	return SearchHit{Kind: SearchDoc, ID: id, Link: "/tasks?doc=list:l&page=" + id}
}

func fuseHits(prefix string, n int) []SearchHit {
	out := make([]SearchHit, n)
	for i := range out {
		out[i] = docHit(fmt.Sprintf("%s%02d", prefix, i+1))
	}
	return out
}

func hitIDs(hs []SearchHit) []string {
	out := make([]string, len(hs))
	for i, h := range hs {
		out[i] = h.ID
	}
	return out
}

// RRF by hand. A hit first in the lexical ranking only scores 1/(k+1); one at
// rank r in both scores 2/(k+r), which wins exactly when r < k+2. With k = 50
// that is rank 51 winning (2/101 > 1/51) and rank 53 losing (2/103 < 1/51).
// A hit in both rankings beats one that heads a single ranking at a usual
// depth, and appears once, tagged both.
//
// Breakages caught: k other than 50 (40 flips the rank-51 case, 60 the
// rank-53 one); summing scores of distances instead of ranks would not
// produce this table; a hit found by both counted twice.
func TestRRFPrefersAgreement(t *testing.T) {
	for _, tc := range []struct {
		rank      int
		bothFirst bool
	}{{51, true}, {53, false}} {
		lex := append([]SearchHit{docHit("solo")}, fuseHits("lx", tc.rank-2)...)
		lex = append(lex, docHit("agree"))
		sem := append(fuseHits("sm", tc.rank-1), docHit("agree"))
		got := FuseRRF(lex, sem, false, 200)
		at := map[string]int{}
		for i, h := range got {
			at[h.ID] = i
		}
		if (at["agree"] < at["solo"]) != tc.bothFirst {
			t.Fatalf("rank %d in both vs first in one: agree at %d, solo at %d", tc.rank, at["agree"], at["solo"])
		}
	}

	got := FuseRRF(
		[]SearchHit{docHit("a"), docHit("b"), docHit("c")},
		[]SearchHit{docHit("c"), docHit("d")},
		false, 10)
	// b and d both score 1/52: a tie keeps the lexical one first.
	want := []string{"c", "a", "b", "d"}
	if fmt.Sprint(hitIDs(got)) != fmt.Sprint(want) {
		t.Fatalf("order %v, want %v", hitIDs(got), want)
	}
	match := map[string]SearchBranch{}
	for _, h := range got {
		match[h.ID] = h.Match
	}
	if match["c"] != BranchBoth || match["a"] != BranchLexical || match["d"] != BranchSemantic {
		t.Fatalf("branches: %v", match)
	}
	if n := len(FuseRRF([]SearchHit{docHit("a")}, []SearchHit{docHit("a")}, false, 10)); n != 1 {
		t.Fatalf("a hit found by both appears %d times", n)
	}
	// A repeat within one ranking does not add up: «a» (2nd and 3rd lexical)
	// stays behind «x» and «b», each first in one ranking.
	for _, tc := range [][2][]SearchHit{
		{{docHit("x"), docHit("a"), docHit("a")}, {docHit("b")}},
		{{docHit("x")}, {docHit("b"), docHit("a"), docHit("a")}},
	} {
		if got := FuseRRF(tc[0], tc[1], false, 5); got[0].ID == "a" || len(got) != 3 {
			t.Fatalf("a repeated hit counted twice: %v", hitIDs(got))
		}
	}
	if n := len(FuseRRF(fuseHits("x", 5), fuseHits("y", 5), false, 3)); n != 3 {
		t.Fatalf("limit 3 gave %d", n)
	}
}

// A hit in both keeps the lexical copy: its snippet marks the matched words
// and its section is the one the words are in.
func TestAHitFoundByBothKeepsTheLexicalSnippet(t *testing.T) {
	lex := docHit("p")
	lex.Snippet, lex.Section = "las **facturas** salen", "Facturas"
	sem := docHit("p")
	sem.Snippet, sem.Section, sem.Similarity = "Recordatorios: a los 15 días", "Recordatorios", 0.87
	got := FuseRRF([]SearchHit{lex}, []SearchHit{sem}, false, 5)
	if got[0].Snippet != lex.Snippet || got[0].Section != "Facturas" {
		t.Fatalf("kept %+v", got[0])
	}
	// The search exam prints it: without the copy a hit found by both reads
	// as if the semantic branch had not seen it.
	if got[0].Similarity != 0.87 {
		t.Fatalf("a hit found by both lost the semantic similarity: %v", got[0].Similarity)
	}
}

// A query that names something keeps its exact lexical hits first, in their
// order, even when plain RRF would put a hit found by both ranks ahead.
//
// Breakage caught: dropping LooksLikeCode (or codeFirst in FuseRRF): the
// hit found second by both (2/52) beats the exact one (1/51).
func TestCodesStayFirst(t *testing.T) {
	for _, q := range []string{"d-039", "fx_rate_used", "agents.md", "proteus-125", "9876543210", "¿qué dice agents.md?"} {
		if !LooksLikeCode(q) {
			t.Errorf("%q does not look like code", q)
		}
	}
	for _, q := range []string{"compromisos incumplidos de mayo", "calendar counters say what they count", "cómo se despliega.", "lo que mordió en gstd"} {
		if LooksLikeCode(q) {
			t.Errorf("%q looks like code", q)
		}
	}

	exact := docHit("exact")
	lex := []SearchHit{exact, docHit("both")}
	sem := []SearchHit{docHit("near"), docHit("both")}
	if got := FuseRRF(lex, sem, false, 3); got[0].ID == "exact" {
		t.Fatalf("the premise does not hold: plain RRF already puts the exact hit first: %v", hitIDs(got))
	}
	got := FuseRRF(lex, sem, LooksLikeCode("d-039"), 3)
	if fmt.Sprint(hitIDs(got)) != fmt.Sprint([]string{"exact", "both", "near"}) {
		t.Fatalf("a code query: %v, want the lexical order then the semantic-only", hitIDs(got))
	}
}

// Recording a search of an agent: nothing, only partial hits, or only
// semantic doc hits are misses of their kind; a lexical hit, a task or a
// note is an answer.
//
// Breakage caught: counting a semantic-only answer as found (the review
// would stop seeing what the lexical branch misses), or a mixed one as lost.
func TestSemanticOnlyIsAMissOfItsOwnKind(t *testing.T) {
	sem := docHit("s")
	sem.Match = BranchSemantic
	lex := docHit("l")
	lex.Match = BranchLexical
	for _, tc := range []struct {
		name string
		r    SearchResults
		want string
	}{
		{"nothing", SearchResults{}, MissNone},
		{"partial", SearchResults{Docs: []SearchHit{lex}, Partial: true}, MissPartial},
		{"semantic only", SearchResults{Docs: []SearchHit{sem, sem}}, MissSemantic},
		{"semantic and lexical", SearchResults{Docs: []SearchHit{sem, lex}}, ""},
		{"semantic and a task", SearchResults{Docs: []SearchHit{sem}, Tasks: []SearchHit{{ID: "t"}}}, ""},
		{"lexical without the hybrid", SearchResults{Docs: []SearchHit{docHit("x")}}, ""},
	} {
		if got := tc.r.MissKind(); got != tc.want {
			t.Errorf("%s: %q, want %q", tc.name, got, tc.want)
		}
	}
}
