package repository_test

import (
	"bytes"
	"strings"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/repository"
	"gorm.io/gorm"
)

// Breakages it catches: a slow or a failed query that writes its values in the
// log, and a logger so quiet that it no longer says which query it was.
func TestTheDatabaseLogNamesTheQueryButNotItsValues(t *testing.T) {
	db, cleanup := assigneeDB(t)
	defer cleanup()
	const written = "what-somebody-wrote"

	for name, query := range map[string]string{
		"slow":   "SELECT pg_sleep(0.25), ?::text",
		"failed": "SELECT ?::text FROM a_table_that_is_not_there",
	} {
		var out bytes.Buffer
		err := db.Session(&gorm.Session{Logger: repository.DBLogger(&out)}).Exec(query, written).Error
		if (name == "failed") != (err != nil) {
			t.Fatalf("%s: unexpected error: %v", name, err)
		}
		if !strings.Contains(out.String(), "SELECT") {
			t.Errorf("%s: the log does not say which query it was: %q", name, out.String())
		}
		if strings.Contains(out.String(), written) {
			t.Errorf("%s: the value is in the log: %q", name, out.String())
		}
	}
}
