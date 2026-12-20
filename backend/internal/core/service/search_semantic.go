package service

import (
	"container/list"
	"context"
	"errors"
	"os"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// The semantic branch of search (command-and-control-692): the query vector,
// asked once per search through a breaker, and what is needed to use it.

// QueryEmbedder is the part of the embedding service a search needs.
type QueryEmbedder interface {
	Embed(ctx context.Context, kind string, texts []string) (model string, vecs [][]float32, err error)
}

const (
	// DefaultSemanticTimeout: what a search waits for its query vector. The
	// service answers a query in ~20-40 ms; past this, lexical alone.
	DefaultSemanticTimeout = 300 * time.Millisecond
	// DefaultSemanticMinSim: the cosine similarity a semantic hit needs.
	// Without a floor the nearest neighbours always return something, junk
	// queries get answers and search_misses stops counting failures.
	//
	// Calibrated on 19-12-2026 with bge-m3-int8@0826f8c1ab9e on the invented
	// exam (search_exam_test.go: 24 natural/English queries, 8 junk):
	// right answers found in the top 5 and junk queries answered, per floor:
	//   0.35 21/6, 0.40 21/3, 0.45 21/0, 0.48 21/0, 0.50 21/0, 0.52 21/0,
	//   0.55 20/0, 0.58 19/0, 0.60 18/0.
	// Unlike e5-small (which compressed everything into 0.76-0.91 and leaked
	// 1 junk query at 0.82), bge-m3 separates junk (max <= 0.421) from real
	// matches cleanly across 0.45-0.52. 0.48 sits in the middle of the
	// zero-junk band. Override with SEARCH_SEMANTIC_MIN_SIM in
	// backend/k8s/2-deployment.yaml (no build).
	DefaultSemanticMinSim = 0.48
	// SemanticDepth: how deep each branch goes before the fusion.
	SemanticDepth = 30

	breakerFailures = 3
	breakerOpenFor  = 30 * time.Second
	queryCacheSize  = 256
)

// semanticGate hands out query vectors and stops asking a failing service:
// after breakerFailures failures in a row it opens for breakerOpenFor, with
// no HTTP call at all (no timeout per search), then lets one probe through;
// an answer closes it. The clock is injected.
type semanticGate struct {
	emb     QueryEmbedder
	timeout time.Duration
	now     func() time.Time

	mu        sync.Mutex
	fails     int
	openUntil time.Time
	probing   bool
	cache     *queryCache
}

func newSemanticGate(emb QueryEmbedder, timeout time.Duration, now func() time.Time) *semanticGate {
	if timeout <= 0 {
		timeout = DefaultSemanticTimeout
	}
	if now == nil {
		now = time.Now
	}
	return &semanticGate{emb: emb, timeout: timeout, now: now, cache: newQueryCache(queryCacheSize)}
}

// QueryVector: the vector of `query` and its model, or ok=false when there
// is none to be had now (service down, breaker open, slow answer). Never an
// error: the caller then searches lexically.
func (g *semanticGate) QueryVector(ctx context.Context, query string) (string, []float32, bool) {
	key := strings.ToLower(strings.Join(strings.Fields(query), " "))
	if key == "" {
		return "", nil, false
	}
	if v, ok := g.cache.get(key); ok {
		return v.model, v.vec, true
	}
	if !g.admit() {
		return "", nil, false
	}
	cctx, cancel := context.WithTimeout(ctx, g.timeout)
	model, vecs, err := g.emb.Embed(cctx, domain.EmbedKindQuery, []string{query})
	cancel()
	if err == nil && (len(vecs) != 1 || len(vecs[0]) != domain.EmbeddingDims || model == "") {
		err = errors.New("embedder: malformed query vector")
	}
	g.settle(err)
	if err != nil {
		return "", nil, false
	}
	g.cache.put(key, cachedVector{model: model, vec: vecs[0]})
	return model, vecs[0], true
}

// admit: whether a call may go out now. While open, none; once the window
// passes, exactly one probe at a time.
func (g *semanticGate) admit() bool {
	g.mu.Lock()
	defer g.mu.Unlock()
	if g.fails < breakerFailures {
		return true
	}
	if g.now().Before(g.openUntil) || g.probing {
		return false
	}
	g.probing = true
	return true
}

func (g *semanticGate) settle(err error) {
	g.mu.Lock()
	defer g.mu.Unlock()
	wasProbe := g.probing
	g.probing = false
	if err == nil {
		g.fails = 0
		return
	}
	g.fails++
	if g.fails >= breakerFailures {
		if !wasProbe && g.fails == breakerFailures {
			lg.Warn("search: embedder failing, semantic branch off for " + breakerOpenFor.String() + ": " + err.Error())
		}
		g.openUntil = g.now().Add(breakerOpenFor)
	}
}

type cachedVector struct {
	model string
	vec   []float32
}

// queryCache: the last queries' vectors. Agents repeat themselves.
type queryCache struct {
	mu    sync.Mutex
	size  int
	order *list.List
	items map[string]*list.Element
}

type queryCacheEntry struct {
	key string
	val cachedVector
}

func newQueryCache(size int) *queryCache {
	return &queryCache{size: size, order: list.New(), items: map[string]*list.Element{}}
}

func (c *queryCache) get(key string) (cachedVector, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if el, ok := c.items[key]; ok {
		c.order.MoveToFront(el)
		return el.Value.(*queryCacheEntry).val, true
	}
	return cachedVector{}, false
}

func (c *queryCache) put(key string, v cachedVector) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if el, ok := c.items[key]; ok {
		el.Value.(*queryCacheEntry).val = v
		c.order.MoveToFront(el)
		return
	}
	c.items[key] = c.order.PushFront(&queryCacheEntry{key: key, val: v})
	for c.order.Len() > c.size {
		last := c.order.Back()
		c.order.Remove(last)
		delete(c.items, last.Value.(*queryCacheEntry).key)
	}
}

// SemanticSearch is the configured semantic branch; nil means lexical only.
type SemanticSearch struct {
	gate   *semanticGate
	minSim float64
}

// NewSemanticSearch: the branch over an embedder. A nil embedder gives nil.
func NewSemanticSearch(emb QueryEmbedder, timeout time.Duration, minSim float64, now func() time.Time) *SemanticSearch {
	if emb == nil {
		return nil
	}
	return &SemanticSearch{gate: newSemanticGate(emb, timeout, now), minSim: minSim}
}

// SemanticSearchFromEnv: SEARCH_SEMANTIC must be "on" (default off: it is
// switched on in 2-deployment.yaml once the backfill is done), and the
// embedder must be there. SEARCH_EMBED_TIMEOUT (a Go duration) and
// SEARCH_SEMANTIC_MIN_SIM (0..1) override the defaults above.
func SemanticSearchFromEnv(emb QueryEmbedder) *SemanticSearch {
	if emb == nil || !strings.EqualFold(strings.TrimSpace(repository.GetEnv("SEARCH_SEMANTIC", "off")), "on") {
		return nil
	}
	timeout := DefaultSemanticTimeout
	if d, err := time.ParseDuration(strings.TrimSpace(os.Getenv("SEARCH_EMBED_TIMEOUT"))); err == nil && d > 0 {
		timeout = d
	}
	minSim := DefaultSemanticMinSim
	if f, err := strconv.ParseFloat(strings.TrimSpace(os.Getenv("SEARCH_SEMANTIC_MIN_SIM")), 64); err == nil && f >= 0 && f <= 1 {
		minSim = f
	}
	lg.Info("search: semantic branch on (min similarity " + strconv.FormatFloat(minSim, 'f', 2, 64) +
		", timeout " + timeout.String() + ")")
	return NewSemanticSearch(emb, timeout, minSim, nil)
}
