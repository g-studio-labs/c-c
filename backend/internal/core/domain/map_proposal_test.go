package domain

import (
	"reflect"
	"testing"
	"time"
)

// Breakage caught: a note or a semantic-only hit proposed for a shared map, a
// partial answer taken as the resolution, or the first hit skipped.
func TestOnlyALexicalDocOrTaskResolvesAMiss(t *testing.T) {
	doc := SearchHit{Kind: SearchDoc, ID: "d1", Match: BranchLexical}
	task := SearchHit{Kind: SearchTask, ID: "t1"}
	sem := SearchHit{Kind: SearchDoc, ID: "s1", Match: BranchSemantic}

	if h, ok := (SearchResults{Docs: []SearchHit{sem, doc}, Tasks: []SearchHit{task}}).ResolvingHit(); !ok || h.ID != "d1" {
		t.Errorf("the lexical doc after a semantic one: %+v %v", h, ok)
	}
	if h, ok := (SearchResults{Tasks: []SearchHit{task}}).ResolvingHit(); !ok || h.ID != "t1" {
		t.Errorf("a task: %+v %v", h, ok)
	}
	for name, r := range map[string]SearchResults{
		"nothing":  {},
		"a note":   {Notes: []SearchHit{{Kind: SearchNote, ID: "n"}}},
		"semantic": {Docs: []SearchHit{sem}},
		"partial":  {Docs: []SearchHit{doc}, Partial: true},
	} {
		if h, ok := r.ResolvingHit(); ok {
			t.Errorf("%s resolved a miss: %+v", name, h)
		}
	}
}

// Breakage caught: one line per query instead of per thing found, losing a
// query, repeating one, proposing what already sits on the map, or ordering by
// recency instead of by how often it failed.
func TestProposalsGroupByWhatResolvedThem(t *testing.T) {
	at := time.Now()
	row := func(q, id, title string) SearchMiss {
		return SearchMiss{Query: q, ResolvedKind: "doc", ResolvedID: id, ResolvedTitle: title, ResolvedLink: "/docs/" + id, CreatedAt: at}
	}
	got := ProposeMapLines([]SearchMiss{
		row("Cómo despliego", "a", "Soltar"),
		row("como despliego", "x", "Otra"),
		row("cómo despliego", "a", "Soltar"),
		row("publicar release", "a", "Soltar"),
		row("dónde vive", "m", MapTitle),
		{Query: "sin resolver"},
	})
	if len(got) != 2 {
		t.Fatalf("proposals: %+v", got)
	}
	if got[0].Hit.ID != "a" || got[0].Count != 3 || !reflect.DeepEqual(got[0].Queries, []string{"cómo despliego", "publicar release"}) {
		t.Errorf("the most failed first, queries listed once: %+v", got[0])
	}
	if got[0].Where != "/docs/a" || got[0].What != "Soltar (searched as: cómo despliego; publicar release)" {
		t.Errorf("the line to write: %q / %q", got[0].What, got[0].Where)
	}
	if got[1].Hit.ID != "x" {
		t.Errorf("second: %+v", got[1])
	}
}
