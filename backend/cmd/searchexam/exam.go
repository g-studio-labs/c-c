package main

import (
	"context"
	"fmt"
	"io"
	"regexp"
	"strings"
	"sync/atomic"
	"time"
	"unicode"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/stdlib"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// OpenReadOnly opens the database with default_transaction_read_only = on
// as a startup parameter of every pooled connection, so no statement of any
// connection can write; and refuses to go on unless the server says so.
func OpenReadOnly(dsn string) (*gorm.DB, error) {
	cfg, err := pgx.ParseConfig(dsn)
	if err != nil {
		return nil, fmt.Errorf("bad database configuration: %w", err)
	}
	if cfg.RuntimeParams == nil {
		cfg.RuntimeParams = map[string]string{}
	}
	cfg.RuntimeParams["default_transaction_read_only"] = "on"
	sqlDB := stdlib.OpenDB(*cfg)
	sqlDB.SetMaxOpenConns(4)
	db, err := gorm.Open(postgres.New(postgres.Config{Conn: sqlDB}), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		return nil, err
	}
	var ro string
	if err := db.Raw(`SHOW default_transaction_read_only`).Scan(&ro).Error; err != nil {
		return nil, err
	}
	if ro != "on" {
		return nil, fmt.Errorf("the connection is not read-only (default_transaction_read_only = %q)", ro)
	}
	return db, nil
}

// Miss is one failed query, grouped case-insensitively, with whoever
// searched it last and the org it was recorded with.
type Miss struct {
	Query  string
	UserID string
	OrgID  string
	Count  int
	LastAt time.Time
}

func loadMisses(db *gorm.DB, since time.Time) ([]Miss, error) {
	var out []Miss
	err := db.Raw(`
		SELECT query, user_id, org_id, count, last_at FROM (
			SELECT query, user_id, coalesce(org_id, '') AS org_id, created_at AS last_at,
			       count(*) OVER (PARTITION BY lower(query)) AS count,
			       row_number() OVER (PARTITION BY lower(query) ORDER BY (coalesce(org_id, '') <> '') DESC, created_at DESC) AS rn
			FROM search_misses WHERE created_at > ?) x
		WHERE rn = 1
		ORDER BY count DESC, last_at DESC, query`, since).Scan(&out).Error
	return out, err
}

func memberOrgs(db *gorm.DB, userID string) ([]string, error) {
	var out []string
	err := db.Raw(`SELECT org_id FROM org_memberships WHERE user_id = ? ORDER BY created_at, org_id`, userID).
		Scan(&out).Error
	return out, err
}

// Categories the exam sorts queries into. Assigned by rule, so they are a
// first guess: the judgment afterwards may correct them.
const (
	CatRef     = "ref"     // a pasted id, a ref like proteus-12, a Basecamp number
	CatCode    = "code"    // names something: d-039, fx_rate_used, agents.md
	CatName    = "name"    // one word, usually a proper name
	CatPhrase  = "phrase"  // several words, Spanish or undecided
	CatEnglish = "english" // several words, English
	CatJunk    = "junk"    // no word a person would write
)

var categoryOrder = []string{CatRef, CatCode, CatName, CatPhrase, CatEnglish, CatJunk}

var englishWords = setOf("the", "of", "is", "are", "how", "what", "why", "when", "which", "where", "who",
	"to", "and", "for", "with", "does", "do", "should", "can", "in", "on", "it", "this", "that", "from",
	"by", "about", "an", "a", "we", "our", "not", "be", "has", "have", "say", "says", "into", "after", "before")

var spanishWords = setOf("de", "la", "el", "que", "en", "los", "las", "por", "para", "con", "se", "como",
	"cómo", "del", "una", "un", "es", "qué", "y", "o", "al", "lo", "su", "sus", "no", "sin", "cuando",
	"dónde", "donde", "cuál", "cual", "quién", "hay", "son", "está", "mas", "más")

func setOf(ws ...string) map[string]bool {
	m := make(map[string]bool, len(ws))
	for _, w := range ws {
		m[w] = true
	}
	return m
}

// Categorize: the exam's guess at what kind of query this is.
func Categorize(q string) string {
	q = strings.TrimSpace(q)
	if _, ok := domain.SearchID(q); ok {
		return CatRef
	}
	if _, ok := domain.ParseRefQuery(q); ok {
		return CatRef
	}
	words := strings.Fields(strings.ToLower(q))
	if len(words) == 1 && (isDigits(words[0]) && len(words[0]) >= 6 || taskRef.MatchString(words[0])) {
		return CatRef
	}
	if looksLikeJunk(words) {
		return CatJunk
	}
	if domain.LooksLikeCode(q) {
		return CatCode
	}
	if len(words) <= 1 {
		return CatName
	}
	en, es := 0, 0
	for _, w := range words {
		w = strings.TrimFunc(w, func(r rune) bool { return !unicode.IsLetter(r) })
		if englishWords[w] {
			en++
		}
		if spanishWords[w] {
			es++
		}
	}
	if en > es {
		return CatEnglish
	}
	return CatPhrase
}

// taskRef: a space key and a number, like proteus-12. A key of four letters
// or more, so d-039 or ped-4471 stay codes.
var taskRef = regexp.MustCompile(`^[a-z]{4,}(-[a-z]+)*-[0-9]+$`)

func isDigits(s string) bool {
	for _, r := range s {
		if !unicode.IsDigit(r) {
			return false
		}
	}
	return s != ""
}

// looksLikeJunk: a word of three letters or more without a vowel, or one
// letter repeated three times running. A heuristic: the judgment decides.
func looksLikeJunk(words []string) bool {
	for _, w := range words {
		letters := 0
		vowel := false
		var prev rune
		run := 0
		for _, r := range w {
			if !unicode.IsLetter(r) {
				prev, run = 0, 0
				continue
			}
			letters++
			if strings.ContainsRune("aeiouyáéíóúü", r) {
				vowel = true
			}
			if r == prev {
				run++
				if run >= 2 {
					return true
				}
			} else {
				prev, run = r, 0
			}
		}
		if letters >= 3 && !vowel {
			return true
		}
	}
	return false
}

// countingEmbedder counts what the hybrid asked of the service, so the
// report says when a query went lexical only because no vector came.
type countingEmbedder struct {
	inner  service.QueryEmbedder
	calls  atomic.Int64
	failed atomic.Int64
}

func (c *countingEmbedder) Embed(ctx context.Context, kind string, texts []string) (string, [][]float32, error) {
	c.calls.Add(1)
	m, v, err := c.inner.Embed(ctx, kind, texts)
	if err != nil {
		c.failed.Add(1)
	}
	return m, v, err
}

// Exam replays the misses. Hybrid nil runs the lexical baseline only.
type Exam struct {
	DB      *gorm.DB
	Lexical *service.SearchService
	Hybrid  *service.SearchService
	Limit   int
	Out     io.Writer
}

// tally: per category, how many queries, how many found anything an agent
// sees, how many found a doc.
type tally struct {
	queries, lexAny, hybAny, lexDoc, hybDoc, semAdded int
}

// Run prints every miss with what each run finds now, then the counts.
func (e Exam) Run(since time.Time) error {
	misses, err := loadMisses(e.DB, since)
	if err != nil {
		return fmt.Errorf("reading search_misses: %w", err)
	}
	tallies := map[string]*tally{}
	for _, c := range categoryOrder {
		tallies[c] = &tally{}
	}
	var firstLost []string
	var skip skipped
	for i, m := range misses {
		cat := Categorize(m.Query)
		org, why, err := e.fence(m)
		if err != nil {
			return err
		}
		fence := "org " + m.OrgID
		if org == "" {
			fence = why
		}
		fmt.Fprintf(e.Out, "\n#%d [%s] ×%d «%s» · last %s · %s\n", i+1, cat, m.Count, m.Query,
			m.LastAt.Format("2006-01-02"), fence)
		if org == "" {
			fmt.Fprintln(e.Out, "  skipped")
			if m.OrgID == "" {
				skip.noOrg++
			} else {
				skip.formerMember++
			}
			continue
		}
		t := tallies[cat]
		t.queries++
		lex, err := e.search(e.Lexical, m, org)
		if err != nil {
			return fmt.Errorf("lexical search of miss #%d: %w", i+1, err)
		}
		printRun(e.Out, "lexical", lex)
		if !lex.NothingForAnAgent() {
			t.lexAny++
		}
		if len(lex.Docs) > 0 {
			t.lexDoc++
		}
		if e.Hybrid == nil {
			continue
		}
		hyb, err := e.search(e.Hybrid, m, org)
		if err != nil {
			return fmt.Errorf("hybrid search of miss #%d: %w", i+1, err)
		}
		printRun(e.Out, "hybrid", hyb)
		if !hyb.NothingForAnAgent() {
			t.hybAny++
		}
		if len(hyb.Docs) > 0 {
			t.hybDoc++
		}
		for _, h := range hyb.Docs {
			if h.Match == domain.BranchSemantic {
				t.semAdded++
				break
			}
		}
		if (cat == CatRef || cat == CatCode) && firstDocChanged(lex.Docs, hyb.Docs) {
			firstLost = append(firstLost, fmt.Sprintf("#%d", i+1))
		}
	}
	e.printTotals(tallies, len(misses), skip, firstLost)
	return nil
}

// firstDocChanged: the lexical run had a first doc and the hybrid's first
// is another one, or none.
func firstDocChanged(lexical, hybrid []domain.SearchHit) bool {
	if len(lexical) == 0 {
		return false
	}
	return len(hybrid) == 0 || domain.SearchHitKey(hybrid[0]) != domain.SearchHitKey(lexical[0])
}

// skipped: the misses the exam does not replay, and why.
type skipped struct{ noOrg, formerMember int }

// fence: the one org a miss is replayed in — the org it was recorded with,
// if the user still belongs to it. A search does not cross organizations
// (decision 498a13c8): a row without an org cannot say which one it meant,
// so it is skipped rather than guessed across all of them.
func (e Exam) fence(m Miss) (org, why string, err error) {
	if m.OrgID == "" {
		return "", "no org recorded", nil
	}
	orgs, err := memberOrgs(e.DB, m.UserID)
	if err != nil {
		return "", "", fmt.Errorf("reading memberships: %w", err)
	}
	for _, o := range orgs {
		if o == m.OrgID {
			return m.OrgID, "", nil
		}
	}
	return "", "org " + m.OrgID + " (no longer a member)", nil
}

func (e Exam) search(s *service.SearchService, m Miss, org string) (domain.SearchResults, error) {
	return s.SearchWith(m.Query, org, m.UserID, e.Limit, domain.SearchForAgent())
}

const shown = 3

func printRun(w io.Writer, name string, r domain.SearchResults) {
	partial := ""
	if r.Partial {
		partial = " · partial (some of the words)"
	}
	fmt.Fprintf(w, "  %s: %d docs, %d tasks, %d notes%s\n", name, len(r.Docs), len(r.Tasks), len(r.Notes), partial)
	for i, h := range r.Docs {
		if i == shown {
			break
		}
		fmt.Fprintf(w, "    doc %d. %s\n", i+1, describeDoc(h))
	}
	for i, h := range r.Tasks {
		if i == shown {
			break
		}
		fmt.Fprintf(w, "    task %d. «%s» · %s · id %s\n", i+1, h.Title, h.Where, h.ID)
	}
	for i, h := range r.Notes {
		if i == shown {
			break
		}
		fmt.Fprintf(w, "    note %d. «%s» · id %s\n", i+1, h.Title, h.ID)
	}
}

func describeDoc(h domain.SearchHit) string {
	var b strings.Builder
	fmt.Fprintf(&b, "«%s»", h.Title)
	if h.Section != "" {
		fmt.Fprintf(&b, " § %s", h.Section)
	}
	match := string(h.Match)
	if match == "" {
		match = "-"
	}
	fmt.Fprintf(&b, " · match %s", match)
	if h.Similarity > 0 {
		fmt.Fprintf(&b, " · sim %.3f", h.Similarity)
	}
	fmt.Fprintf(&b, " · %s:%s", h.OwnerKind, h.OwnerID)
	if h.PageID != "" {
		fmt.Fprintf(&b, " page %s", h.PageID)
	}
	if h.Tab != "" {
		fmt.Fprintf(&b, " tab %s", h.Tab)
	}
	if h.SectionID != "" {
		fmt.Fprintf(&b, " section %s", h.SectionID)
	}
	return b.String()
}

func (e Exam) printTotals(tallies map[string]*tally, total int, skip skipped, firstLost []string) {
	fmt.Fprintf(e.Out, "\n== totals: %d queries, %d skipped (%d without an org, %d no longer a member) ==\n",
		total, skip.noOrg+skip.formerMember, skip.noOrg, skip.formerMember)
	if e.Hybrid == nil {
		fmt.Fprintln(e.Out, "category\tqueries\tlexical any\tlexical doc")
	} else {
		fmt.Fprintln(e.Out, "category\tqueries\tlexical any\thybrid any\tlexical doc\thybrid doc\twith a semantic-only doc")
	}
	for _, c := range categoryOrder {
		t := tallies[c]
		if e.Hybrid == nil {
			fmt.Fprintf(e.Out, "%s\t%d\t%d\t%d\n", c, t.queries, t.lexAny, t.lexDoc)
			continue
		}
		fmt.Fprintf(e.Out, "%s\t%d\t%d\t%d\t%d\t%d\t%d\n", c, t.queries, t.lexAny, t.hybAny, t.lexDoc, t.hybDoc, t.semAdded)
	}
	if e.Hybrid != nil {
		if len(firstLost) == 0 {
			fmt.Fprintln(e.Out, "refs and codes: every first lexical doc is still first")
		} else {
			fmt.Fprintf(e.Out, "refs and codes whose first doc changed: %s\n", strings.Join(firstLost, ", "))
		}
	}
}
