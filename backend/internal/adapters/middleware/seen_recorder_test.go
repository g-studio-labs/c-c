package middleware

import (
	"net/http"
	"net/http/httptest"
	"slices"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// The organizations handed to the recorder are who hears that this person
// showed up: none means nobody does.
func TestARequestRecordsPresenceForThePersonsOrganizations(t *testing.T) {
	t.Setenv("JWT_SECRET_ACCESS", "a-test")
	t.Setenv("JWT_SECRET_REFRESH", "r-test")
	previous := seenRecorder
	t.Cleanup(func() { seenRecorder = previous })

	type sighting struct {
		userID string
		orgIDs []string
	}
	var seen []sighting
	UseSeenRecorder(func(userID string, orgIDs []string) { seen = append(seen, sighting{userID, orgIDs}) })

	tok, err := repository.GenerateTokensFor("u-ana", "ana", false, []domain.OrgMembershipClaim{
		{OrgID: "org-1", Role: domain.OrgRoleMember},
		{OrgID: "org-2", Role: domain.OrgRoleAdmin},
	}, false)
	if err != nil {
		t.Fatal(err)
	}
	r := httptest.NewRequest(http.MethodGet, "/api/v1/tasks/mine", nil)
	r.Header.Set("Authorization", "Bearer "+tok.AccessToken)
	rec := httptest.NewRecorder()
	AuthMiddleware(http.HandlerFunc(func(http.ResponseWriter, *http.Request) {})).ServeHTTP(rec, r)

	if rec.Code != http.StatusOK || len(seen) != 1 {
		t.Fatalf("status %d, recorded %+v", rec.Code, seen)
	}
	if seen[0].userID != "u-ana" || !slices.Equal(seen[0].orgIDs, []string{"org-1", "org-2"}) {
		t.Errorf("recorded %+v", seen[0])
	}
}
