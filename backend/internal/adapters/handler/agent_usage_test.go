package handler

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

type stubAgentUsageStore struct {
	gotFilter domain.AgentUsageFilter
	out       domain.AgentUsage
}

func (s *stubAgentUsageStore) RecordShown(string, domain.AgentShownRequest) error { return nil }

func (s *stubAgentUsageStore) Usage(filter domain.AgentUsageFilter) (domain.AgentUsage, error) {
	s.gotFilter = filter
	return s.out, nil
}

func TestAgentUsageHandlerParsesFiltersAndGrouping(t *testing.T) {
	store := &stubAgentUsageStore{
		out: domain.AgentUsage{
			Since:            time.Now().Add(-7 * 24 * time.Hour),
			Tools:            []domain.AgentToolUsage{},
			Shown:            []domain.AgentShownUsage{},
			BySkillVersion:   []domain.AgentSkillVersionUsage{},
			ByHarnessAgent:   []domain.AgentHarnessAgentUsage{},
			ByHarnessVersion: []domain.AgentHarnessVersionUsage{},
			GroupBy:          domain.AgentGroupHarnessAgent,
			Groups:           []domain.AgentUsageGroup{},
		},
	}
	h := NewAgentUsageHandler(store)

	call := func(query string, superadmin bool) *httptest.ResponseRecorder {
		r := httptest.NewRequest(http.MethodGet, "/api/v1/agents/usage"+query, nil)
		ctx := context.WithValue(r.Context(), repository.UserContextKey, &domain.ClaimsJWT{
			UserID:     "u-1",
			Superadmin: superadmin,
		})
		rec := httptest.NewRecorder()
		h.Usage(rec, r.WithContext(ctx))
		return rec
	}

	rec := call("?days=7&all=1&groupBy=harness_agent&skillVersion=V33&harnessAgent=Builder&harnessVersion=1.4.0", true)
	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, body = %s", rec.Code, rec.Body.String())
	}
	if store.gotFilter.UserID != "" {
		t.Errorf("superadmin with all=1 should clear UserID filter, got %q", store.gotFilter.UserID)
	}
	if store.gotFilter.GroupBy != domain.AgentGroupHarnessAgent ||
		store.gotFilter.SkillVersion != "v33" ||
		store.gotFilter.HarnessAgent != "builder" ||
		store.gotFilter.HarnessVersion != "1.4.0" {
		t.Errorf("unexpected filter: %+v", store.gotFilter)
	}

	var resp domain.APIResponse[domain.AgentUsage]
	if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil {
		t.Fatal(err)
	}
	if !resp.Success || resp.Data.GroupBy != domain.AgentGroupHarnessAgent {
		t.Fatalf("unexpected response: %+v", resp)
	}

	// Non-superadmin cannot request all=1 to escape their own userID.
	rec = call("?all=1", false)
	if rec.Code != http.StatusOK || store.gotFilter.UserID != "u-1" {
		t.Fatalf("non-superadmin escaped user scope: code=%d filter=%+v", rec.Code, store.gotFilter)
	}

	for _, bad := range []string{
		"?groupBy=bogus",
		"?skillVersion=bad+space",
		"?harnessAgent=1invalid",
		"?harnessVersion=bad%0Aline",
	} {
		rec = call(bad, true)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("%s: got %d, want 400", bad, rec.Code)
		}
	}
}
