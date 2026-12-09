// Command searchexam replays the failed agent searches of the last N days
// (search_misses) against today's corpus, lexical only and hybrid, and prints
// what each one finds now (command-and-control-693, phase 5b of 687).
//
// It runs inside a live cac-service pod and must never write: its
// connection is read-only from the first statement, and it calls
// SearchService directly, not the handler, so replaying a miss does not
// record a new one. The output carries real queries: it stays on the
// terminal that ran it.
//
//	kubectl -n cac exec deploy/cac-service -- /app/searchexam -days 30 [-lexical-only | -force-hybrid]
package main

import (
	"flag"
	"fmt"
	"os"
	"strings"
	"time"

	"github.com/guz-studio/cac/backend/internal/adapters/embedder"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

func main() {
	days := flag.Int("days", 30, "how many days of search_misses to replay")
	lexicalOnly := flag.Bool("lexical-only", false, "only the lexical baseline (search as it was before the hybrid)")
	forceHybrid := flag.Bool("force-hybrid", false, "measure the hybrid from EMBEDDER_URL even when SEARCH_SEMANTIC is not on in this deployment")
	limit := flag.Int("limit", 8, "hits per kind, as the MCP asks")
	minSim := flag.Float64("min-sim", envFloat("SEARCH_SEMANTIC_MIN_SIM", service.DefaultSemanticMinSim), "semantic floor")
	// Longer than a live search waits: the exam measures what the vectors
	// find, not whether the service answered within 300 ms.
	timeout := flag.Duration("embed-timeout", 3*time.Second, "how long to wait for a query vector")
	flag.Parse()

	db, err := OpenReadOnly(repository.DSNFromEnv())
	if err != nil {
		fmt.Fprintln(os.Stderr, "searchexam:", err)
		os.Exit(1)
	}

	var hybrid *service.SearchService
	var counter *countingEmbedder
	if !*lexicalOnly {
		client := embedder.FromEnv()
		if err := hybridAllowed(*forceHybrid, os.Getenv("SEARCH_SEMANTIC"), client != nil); err != nil {
			fmt.Fprintln(os.Stderr, "searchexam:", err)
			os.Exit(1)
		}
		counter = &countingEmbedder{inner: client}
		hybrid = service.NewSearchService(repository.NewSearchRepository(db)).
			WithSemantic(service.NewSemanticSearch(counter, *timeout, *minSim, nil))
	}
	exam := Exam{
		DB:      db,
		Lexical: service.NewSearchService(repository.NewSearchRepository(db)),
		Hybrid:  hybrid,
		Limit:   *limit,
		Out:     os.Stdout,
	}
	fmt.Fprintf(os.Stdout, "searchexam · %d days · limit %d · %s\n", *days, *limit, mode(*lexicalOnly, *minSim))
	if err := exam.Run(time.Now().AddDate(0, 0, -*days)); err != nil {
		fmt.Fprintln(os.Stderr, "searchexam:", err)
		os.Exit(1)
	}
	if counter != nil {
		fmt.Fprintf(os.Stdout, "embedder: %d calls, %d failed\n", counter.calls.Load(), counter.failed.Load())
	}
}

// hybridAllowed: the hybrid run needs the embedder, and either the hybrid on
// in this deployment or -force-hybrid. Forcing measures it with production
// search left lexical: it only changes what this process asks, never the
// deployment.
func hybridAllowed(force bool, semanticEnv string, hasEmbedder bool) error {
	if !hasEmbedder {
		return fmt.Errorf("EMBEDDER_URL is not set; run with -lexical-only")
	}
	if !force && !strings.EqualFold(strings.TrimSpace(semanticEnv), "on") {
		return fmt.Errorf("SEARCH_SEMANTIC is not on here, so the live search is lexical; pass -force-hybrid to measure the hybrid anyway, or -lexical-only")
	}
	return nil
}

func mode(lexicalOnly bool, minSim float64) string {
	if lexicalOnly {
		return "lexical only"
	}
	return fmt.Sprintf("lexical and hybrid (min similarity %.2f)", minSim)
}

func envFloat(name string, def float64) float64 {
	var f float64
	if _, err := fmt.Sscanf(strings.TrimSpace(os.Getenv(name)), "%g", &f); err == nil && f >= 0 && f <= 1 {
		return f
	}
	return def
}
