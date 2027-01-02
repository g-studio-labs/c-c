package handler

import (
	"context"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// The token allowlist already leaves these routes out, so this door is only
// seen by calling the handlers directly: it is what holds if a route is ever
// added there (command-and-control-798).
func TestATokenNeverDecidesWhoIsInAGroup(t *testing.T) {
	h := &taskHandler{}
	for name, call := range map[string]http.HandlerFunc{
		"create": h.CreateDMGroup, "rename": h.RenameDMGroup, "add": h.AddDMGroupMembers,
		"remove": h.RemoveDMGroupMember, "leave": h.LeaveDMGroup,
	} {
		t.Run(name, func(t *testing.T) {
			r := httptest.NewRequest(http.MethodPost, "/", strings.NewReader("{}"))
			r = r.WithContext(context.WithValue(r.Context(), repository.UserContextKey,
				&domain.ClaimsJWT{UserID: "ana", Superadmin: true, ViaToken: true}))
			rec := httptest.NewRecorder()
			defer func() {
				if recover() != nil {
					t.Error("it went past the door")
				}
			}()
			call(rec, r)
			if rec.Code != http.StatusForbidden || !strings.Contains(rec.Body.String(), "group-in-person") {
				t.Errorf("→ %d %s", rec.Code, rec.Body.String())
			}
		})
	}
}
