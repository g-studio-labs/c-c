package repository

import (
	"os"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"testing"
)

var (
	coalesceUsernamePattern   = regexp.MustCompile(`(?i)COALESCE\(\s*(?:\w+\.)?username\b[^)]*\)(?:\s+AS\s+(\w+))?`)
	handRolledNullIfPattern   = regexp.MustCompile(`(?i)NULLIF\(\s*(?:\w+\.)?name\s*,`)
	aliasedUsernamePattern    = regexp.MustCompile(`(?i)(?:\bSELECT\s+(?:\w+\.)?username\b[^;\n]*?\bAS\s+(\w+)|(?:^|[,("\s])(?:\w+\.)?username\s+AS\s+(\w+))`)
	bareUsernameLookupPattern = regexp.MustCompile(`(?i)(?:\bSELECT\s+(?:\w+\.)?username\s+FROM\s+users\b|\.Select\(\s*"(?:\w+\.)?username"\s*\))`)

	// Legacy wire fields that intentionally carry the login handle rather than a
	// display name (external report comments expose actor_name via nombreVisible
	// separately; invitations and collections expose handles).
	exemptUsernameAliases = map[string]bool{
		"collection.go:owner_name":   true,
		"invitation.go:invited_by":   true,
		"invitation.go:invited_user": true,
		"report.go:assignee_name":    true,
		"report.go:author_name":      true,
	}
)

func findHandRolledDisplayNames(file, source string) []string {
	var hits []string
	for i, line := range strings.Split(source, "\n") {
		loc := file + ":" + strconv.Itoa(i+1)
		flagged := false

		for _, match := range coalesceUsernamePattern.FindAllStringSubmatch(line, -1) {
			if !strings.EqualFold(match[1], "username") {
				flagged = true
			}
		}
		if handRolledNullIfPattern.MatchString(line) {
			flagged = true
		}
		for _, match := range aliasedUsernamePattern.FindAllStringSubmatch(line, -1) {
			alias := strings.ToLower(match[1] + match[2])
			if alias != "username" && !exemptUsernameAliases[file+":"+alias] {
				flagged = true
			}
		}
		if file != "report.go" && bareUsernameLookupPattern.MatchString(line) {
			flagged = true
		}

		if flagged {
			hits = append(hits, loc)
		}
	}
	return hits
}

// Nadie resuelve el nombre de una persona por su cuenta.
//
// The previous guard only matched unaliased `COALESCE(username`, which missed
// table-aliased `COALESCE(u.username, '') AS author_name` in chat.go and dm.go,
// hand-rolled `COALESCE(NULLIF(u.name, ''), u.username, '')` in dm.go, and bare
// `u.username AS author_name` / `SELECT username FROM users` queries.
func TestNadieResuelveElNombreASuAire(t *testing.T) {
	files, err := filepath.Glob("*.go")
	if err != nil {
		t.Fatal(err)
	}
	var offenders []string
	for _, file := range files {
		if strings.HasSuffix(file, "_test.go") || file == "nombres.go" {
			continue
		}
		raw, err := os.ReadFile(file)
		if err != nil {
			t.Fatal(err)
		}
		offenders = append(offenders, findHandRolledDisplayNames(file, string(raw))...)
	}
	if len(offenders) > 0 {
		t.Fatalf("resolve display names by hand instead of `nombreVisible`, "+
			"which shows login usernames where cac shows people's names: %v", offenders)
	}
}

func TestDisplayNameGuardCatchesBypasses(t *testing.T) {
	bypasses := []struct {
		name string
		file string
		sql  string
	}{
		{"unaliased coalesce username", "doc.go", `SELECT COALESCE(username, '') FROM users WHERE id = ?`},
		{"table-aliased coalesce author_name", "chat.go", `COALESCE(u.username, '') AS author_name`},
		{"table-aliased coalesce reply_author", "dm.go", `COALESCE(ru.username, '') AS reply_author`},
		{"same-line username and display alias", "dm.go", `COALESCE(u.username, '') AS username, COALESCE(u.username, '') AS name`},
		{"hand-rolled nullif display name", "dm.go", `COALESCE(NULLIF(u.name, ''), u.username, '') AS name`},
		{"bare aliased author_name", "chat.go", `SELECT m.id, u.username AS author_name FROM chat_messages m`},
		{"subquery username as author_name", "dm.go", `COALESCE((SELECT username FROM users WHERE id = m.author_user_id), '') AS author_name`},
		{"direct select username from users", "dm.go", `SELECT username FROM users WHERE id = ?`},
		{"gorm select username", "doc.go", `r.db.Table("users").Select("username").Where("id = ?", userID)`},
	}
	for _, tc := range bypasses {
		t.Run(tc.name, func(t *testing.T) {
			if got := findHandRolledDisplayNames(tc.file, tc.sql); len(got) == 0 {
				t.Fatalf("expected guard to flag %q in %s", tc.sql, tc.file)
			}
		})
	}

	allowed := []struct {
		name string
		file string
		sql  string
	}{
		{"coalesce into username field", "dm.go", `COALESCE(u.username, '') AS username`},
		{"lowercased username lookup", "chat.go", `SELECT u.id, lower(u.username) AS username FROM users u`},
		{"explicit username column alias", "task.go", `Select("u.id AS user_id, u.username AS username")`},
		{"exempt report comment handle", "report.go", `SELECT c.id, u.username AS author_name FROM item_comments c`},
	}
	for _, tc := range allowed {
		t.Run(tc.name, func(t *testing.T) {
			if got := findHandRolledDisplayNames(tc.file, tc.sql); len(got) != 0 {
				t.Fatalf("expected guard to allow %q in %s, got %v", tc.sql, tc.file, got)
			}
		})
	}
}
