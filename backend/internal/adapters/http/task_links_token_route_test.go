package http_test

import (
	"fmt"
	"net/http"
	"testing"

	"github.com/guz-studio/cac/backend/internal/adapters/middleware"
	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// The MCP writes links with a personal token, which only reaches the routes on
// patWritable: with a person's session the three routes passed every test and
// answered endpoint-not-scoped to every agent (command-and-control-764).
func TestATokenWithTasksWriteLinksATask(t *testing.T) {
	r := newLinkRig(t)
	task := r.task("Deliverable", nil)
	page := r.page("Requirements", "## Overtime\n\nPaid double.\n")
	body := `{"rel":"satisfies","sectionId":"` + r.section(page, "Overtime") + `"}`

	member := []domain.OrgMembershipClaim{{OrgID: r.org, Role: domain.OrgRoleMember}}
	outside := []domain.OrgMembershipClaim{{OrgID: "another-org", Role: domain.OrgRoleMember}}
	tokens := map[string]domain.ClaimsJWT{
		"cac_pat_write":   {UserID: r.userID, Orgs: member, Scopes: []string{domain.ScopeTasksWrite}},
		"cac_pat_none":    {UserID: r.userID, Orgs: member, Scopes: []string{domain.ScopeDocsWrite}},
		"cac_pat_outside": {UserID: "outsider", Orgs: outside, Scopes: []string{domain.ScopeTasksWrite}},
	}
	middleware.UsePATAuthenticator(func(tok string) (*domain.ClaimsJWT, error) {
		c, ok := tokens[tok]
		if !ok {
			return nil, fmt.Errorf("unknown")
		}
		return &c, nil
	})
	t.Cleanup(func() { middleware.UsePATAuthenticator(nil) })

	links := "/api/v1/tasks/" + task.ID + "/links"
	want := func(status int, method, path, token, payload string) {
		t.Helper()
		if code, out := r.call(method, path, token, payload); code != status {
			t.Fatalf("%s %s as %s → %d %s, want %d", method, path, token, code, out, status)
		}
	}
	refused := func(link string) {
		t.Helper()
		for token, status := range map[string]int{"cac_pat_none": http.StatusForbidden, "cac_pat_outside": http.StatusNotFound} {
			want(status, http.MethodPut, links, token, body)
			want(status, http.MethodPost, links+"/"+link+"/review", token, "{}")
			want(status, http.MethodDelete, links+"/"+link, token, "")
		}
	}

	refused("00000000-0000-0000-0000-000000000000")
	if n := len(r.links(task)); n != 0 {
		t.Fatalf("a refused token linked: %d", n)
	}
	want(http.StatusOK, http.MethodPut, links, "cac_pat_write", body)
	id := r.links(task)[0].ID
	refused(id)
	if got := r.links(task); len(got) != 1 || got[0].ReviewedAt != nil {
		t.Fatalf("a refused token changed the link: %+v", got)
	}
	want(http.StatusOK, http.MethodPost, links+"/"+id+"/review", "cac_pat_write", "{}")
	want(http.StatusOK, http.MethodDelete, links+"/"+id, "cac_pat_write", "")
	if n := len(r.links(task)); n != 0 {
		t.Fatalf("not removed: %d", n)
	}
}

// A subtask that links its deliverable's requirement as its plan still shows the
// requirement.
func TestOwnLinkDoesNotHideAnInheritedRequirement(t *testing.T) {
	r := newLinkRig(t)
	deliverable := r.task("Deliverable", nil)
	step := r.task("Step", deliverable)
	page := r.page("Requirements", "## Overtime\n\nPaid double.\n")
	section := r.section(page, "Overtime")
	r.put(deliverable, `{"rel":"satisfies","sectionId":"`+section+`"}`)
	r.put(step, `{"rel":"planned_in","sectionId":"`+section+`"}`)
	got := r.links(step)
	if len(got) != 2 || got[1].Rel != domain.RelSatisfies || !got[1].Inherited || got[1].Text == "" {
		t.Fatalf("links: %+v", got)
	}
}
