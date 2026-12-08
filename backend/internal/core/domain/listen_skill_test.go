package domain

import (
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"testing"
)

// The listen skill tells a session what to do with each journal event, so its
// table and the journal must name the same types: a row for a type the server
// never writes is a rule nobody can follow, and a type without a row is an
// event the session does not know how to treat.
func TestTheListenSkillNamesWhatTheJournalWrites(t *testing.T) {
	raw, err := os.ReadFile(filepath.Join("..", "..", "..", "..", "mcp", "skills", "cac-listen", "SKILL.md"))
	if err != nil {
		t.Fatal(err)
	}
	var rows []string
	for _, m := range regexp.MustCompile("(?m)^\\| `([a-z]+:[a-z-]+)` \\|").FindAllStringSubmatch(string(raw), -1) {
		rows = append(rows, m[1])
	}
	for _, row := range rows {
		if !slices.Contains(JournalEventTypes, row) {
			t.Errorf("the skill has a row for %q, which the journal never writes", row)
		}
	}
	for _, typ := range JournalEventTypes {
		if !slices.Contains(rows, typ) {
			t.Errorf("the journal writes %q and the skill has no row for it", typ)
		}
	}
}
