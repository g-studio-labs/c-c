package handler

import (
	"context"
	"net/http"
	"net/http/httptest"
	"reflect"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// Buscar sin org mira las orgs de las que el token es miembro, y ninguna más:
// tampoco siendo superadmin, que vería las de todo el servidor. Lo que sale va
// al contexto de un agente por el MCP.
func TestSearchingWithoutAnOrgOnlyLooksAtYourMemberships(t *testing.T) {
	user := &domain.ClaimsJWT{
		Superadmin: true,
		Orgs: []domain.OrgMembershipClaim{
			{OrgID: "org-1", Role: domain.OrgRoleAdmin},
			{OrgID: "org-3", Role: domain.OrgRoleViewer},
			{OrgID: ""},
		},
	}
	if got := MemberOrgs(user); !reflect.DeepEqual(got, []string{"org-1", "org-3"}) {
		t.Errorf("MemberOrgs = %v, se esperaban sólo las membresías", got)
	}
	if got := MemberOrgs(&domain.ClaimsJWT{Superadmin: true}); len(got) != 0 {
		t.Errorf("un superadmin sin membresías buscaría en %v", got)
	}
}

// A superadmin who is not a member of org B and names it gets B dropped,
// like anyone else: the service is asked with no org, which every source
// answers with nothing of any org. A member keeps it.
//
// Breakage caught: putting back the superadmin bypass (the service is asked
// for org-b).
func TestASuperadminDoesNotSearchAnOrgTheyAreNotIn(t *testing.T) {
	ask := func(claims *domain.ClaimsJWT) string {
		t.Helper()
		f := &fakeSearcher{res: domain.SearchResults{Tasks: []domain.SearchHit{{ID: "t"}}}}
		h := &searchHandler{svc: f}
		r := httptest.NewRequest(http.MethodGet, "/api/v1/search/?q=despliegue&orgId=org-b", nil)
		ctx := context.WithValue(r.Context(), repository.UserContextKey, claims)
		h.Search(httptest.NewRecorder(), r.WithContext(domain.WithVia(ctx, domain.ViaMCP)))
		if len(f.orgsAsked) != 1 {
			t.Fatalf("the service was asked %d times", len(f.orgsAsked))
		}
		return f.orgsAsked[0]
	}
	root := &domain.ClaimsJWT{UserID: "root", Superadmin: true, Orgs: []domain.OrgMembershipClaim{{OrgID: "org-a", Role: domain.OrgRoleAdmin}}}
	if got := ask(root); got != "" {
		t.Errorf("a superadmin outside org-b searched %q", got)
	}
	member := &domain.ClaimsJWT{UserID: "u-ana", Orgs: []domain.OrgMembershipClaim{{OrgID: "org-b", Role: domain.OrgRoleMember}}}
	if got := ask(member); got != "org-b" {
		t.Errorf("a member of org-b searched %q", got)
	}
}
