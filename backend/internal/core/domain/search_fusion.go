package domain

import (
	"sort"
	"strings"
	"unicode"
)

// Hybrid search: lexical and semantic ranks fused with RRF
// (command-and-control-692, decision 819a4eed).

// RRFK is the k of reciprocal rank fusion. 50 is what the measurement of
// 764a891b settled on (nDCG@10 0.91); tuning the weights changed nothing.
const RRFK = 50

// SearchBranch says which branch of the hybrid found a doc hit.
type SearchBranch string

const (
	BranchLexical  SearchBranch = "lexical"
	BranchSemantic SearchBranch = "semantic"
	BranchBoth     SearchBranch = "both"
)

// SearchHitKey is how two hits are the same thing: two tabs or two pages of
// one doc share their node and are not.
func SearchHitKey(h SearchHit) string { return string(h.Kind) + ":" + h.ID + "|" + h.Link }

// FuseRRF merges two rankings by Σ 1/(RRFK + rank), rank counted from 1, and
// tags every hit with the branch that found it. A hit in both keeps the
// lexical copy (it is added first): its snippet marks the words that
// matched; it takes the semantic copy's similarity. A hit repeated within one ranking counts once, at its best rank.
//
// With codeFirst the lexical ranking stays first, in its order, and the
// semantic-only hits follow: with plain RRF an exact hit found only by the
// lexical branch (1/51) loses to one that is second in both (2/52).
func FuseRRF(lexical, semantic []SearchHit, codeFirst bool, limit int) []SearchHit {
	type entry struct {
		hit          SearchHit
		score        float64
		lexRank      int
		semRank      int
		firstSeenPos int
	}
	byKey := map[string]*entry{}
	var order []*entry
	add := func(h SearchHit, rank int, lexical bool) {
		k := SearchHitKey(h)
		e, ok := byKey[k]
		if !ok {
			e = &entry{hit: h, firstSeenPos: len(order)}
			byKey[k] = e
			order = append(order, e)
		}
		if lexical {
			if e.lexRank != 0 {
				return
			}
			e.lexRank = rank
		} else {
			if e.semRank != 0 {
				return
			}
			e.semRank = rank
			e.hit.Similarity = h.Similarity
		}
		e.score += 1 / float64(RRFK+rank)
	}
	for i, h := range lexical {
		add(h, i+1, true)
	}
	for i, h := range semantic {
		add(h, i+1, false)
	}
	for _, e := range order {
		switch {
		case e.lexRank > 0 && e.semRank > 0:
			e.hit.Match = BranchBoth
		case e.lexRank > 0:
			e.hit.Match = BranchLexical
		default:
			e.hit.Match = BranchSemantic
		}
	}
	if codeFirst {
		sort.SliceStable(order, func(i, j int) bool {
			a, b := order[i], order[j]
			if (a.lexRank > 0) != (b.lexRank > 0) {
				return a.lexRank > 0
			}
			if a.lexRank > 0 {
				return a.lexRank < b.lexRank
			}
			return a.semRank < b.semRank
		})
	} else {
		sort.SliceStable(order, func(i, j int) bool {
			a, b := order[i], order[j]
			if a.score != b.score {
				return a.score > b.score
			}
			return a.firstSeenPos < b.firstSeenPos
		})
	}
	out := make([]SearchHit, 0, min(len(order), max(limit, 0)))
	for _, e := range order {
		if len(out) == limit {
			break
		}
		out = append(out, e.hit)
	}
	return out
}

// LooksLikeCode: a query naming something rather than describing it — a
// digit, or `-`, `_` or `.` inside a word: `d-039`, `fx_rate_used`,
// `agents.md`, a ref, a Basecamp number, a uuid. Its exact match must stay
// first (see FuseRRF).
func LooksLikeCode(q string) bool {
	for _, w := range strings.Fields(q) {
		w = strings.TrimFunc(w, func(r rune) bool { return !unicode.IsLetter(r) && !unicode.IsDigit(r) })
		rs := []rune(w)
		for i, r := range rs {
			if unicode.IsDigit(r) {
				return true
			}
			if (r == '-' || r == '_' || r == '.') && i > 0 && i < len(rs)-1 {
				return true
			}
		}
	}
	return false
}

// Why a search of an agent counts as failed (search_misses.kind).
const (
	MissNone     = "none"
	MissPartial  = "partial"
	MissSemantic = "semantic"
)

// MissKind: "" when the agent got an answer; otherwise why it did not. Only
// semantic hits is recorded too: the review still needs to see what the
// lexical branch misses, and whether the hybrid saved it.
func (r SearchResults) MissKind() string {
	switch {
	case r.NothingForAnAgent():
		return MissNone
	case r.Partial:
		return MissPartial
	case len(r.Tasks) == 0 && len(r.Notes) == 0 && allSemantic(r.Docs):
		return MissSemantic
	}
	return ""
}

// NoLexicalForAnAgent: nothing an agent sees came from the words — no task,
// no note, and every doc (if any) found by meaning alone. The second round
// ("any of the words") is decided on this, not on NothingForAnAgent: the
// production exam of 08-12 lost 20 right answers because a semantic
// neighbour was enough to skip it (command-and-control-698).
func (r SearchResults) NoLexicalForAnAgent() bool {
	return len(r.Tasks) == 0 && len(r.Notes) == 0 && (len(r.Docs) == 0 || allSemantic(r.Docs))
}

func allSemantic(hits []SearchHit) bool {
	for _, h := range hits {
		if h.Match != BranchSemantic {
			return false
		}
	}
	return len(hits) > 0
}
