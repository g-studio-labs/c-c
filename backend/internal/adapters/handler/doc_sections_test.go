package handler

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// A superadmin who is not a member of org B gets no section of B: the
// handler answers an empty list without asking the service (here nil, so
// reaching it is a recovered panic).
//
// Breakage caught: putting back `&& !user.Superadmin` (the sections of B are
// searched).
func TestASuperadminGetsNoSectionsOfAnOrgTheyAreNotIn(t *testing.T) {
	h := &docHandler{}
	root := &domain.ClaimsJWT{UserID: "root", Superadmin: true, Orgs: []domain.OrgMembershipClaim{{OrgID: "org-a", Role: domain.OrgRoleAdmin}}}
	r := httptest.NewRequest(http.MethodGet, "/api/v1/docs/sections?orgId=org-b&q=despliegue", nil)
	r = r.WithContext(context.WithValue(r.Context(), repository.UserContextKey, root))
	w := httptest.NewRecorder()
	searched := func() (searched bool) {
		defer func() {
			if recover() != nil {
				searched = true
			}
		}()
		h.Sections(w, r)
		return false
	}()
	if searched {
		t.Fatal("a superadmin outside org-b had its sections searched")
	}
	var body domain.APIResponse[[]domain.DocSectionHit]
	if err := json.Unmarshal(w.Body.Bytes(), &body); err != nil || w.Code != http.StatusOK || len(body.Data) != 0 {
		t.Fatalf("want 200 with no sections, got %d %s", w.Code, w.Body.String())
	}
}
