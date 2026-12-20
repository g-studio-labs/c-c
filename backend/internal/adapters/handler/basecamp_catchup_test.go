package handler

import (
	"bytes"
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"
	"time"

	"github.com/go-chi/chi/v5"
	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

type stubCatchupRunner struct {
	view       *domain.BasecampCatchupView
	lastSpace  string
	lastDay    string
	lastForce  bool
	getErr     error
	refreshErr error
}

func (s *stubCatchupRunner) GetSpaceCatchup(spaceID, day string) (*domain.BasecampCatchupView, error) {
	s.lastSpace, s.lastDay = spaceID, day
	return s.view, s.getErr
}

func (s *stubCatchupRunner) RunSpaceCatchup(_ context.Context, spaceID string, refresh bool) (*domain.BasecampCatchupView, error) {
	s.lastSpace, s.lastForce = spaceID, refresh
	return s.view, s.refreshErr
}

type stubSpaceFinder struct {
	spaces map[string]*domain.TaskSpace
}

func (s stubSpaceFinder) FindSpace(id string) (*domain.TaskSpace, error) {
	sp, ok := s.spaces[id]
	if !ok {
		return nil, gorm.ErrRecordNotFound
	}
	return sp, nil
}

func withClaims(r *http.Request, claims *domain.ClaimsJWT) *http.Request {
	return r.WithContext(context.WithValue(r.Context(), repository.UserContextKey, claims))
}

func TestBasecampCatchupHandlerAuthAndFilters(t *testing.T) {
	view := &domain.BasecampCatchupView{
		ID:      "cu-1",
		OrgID:   "org-1",
		SpaceID: "sp-1",
		Day:     "2026-12-10",
		BuiltAt: time.Date(2026, 12, 10, 14, 0, 0, 0, time.UTC),
		Summary: domain.BasecampCatchupSummary{TotalCandidates: 2, Pending: 1, Answered: 1},
		Items: []domain.BasecampCatchupItem{
			{CanonicalURL: "https://3.basecamp.com/1/buckets/2/todos/10", RecordingID: 10, Status: domain.CatchupStatusPending, Urgency: domain.CatchupUrgencyUrgent},
			{CanonicalURL: "https://3.basecamp.com/1/buckets/2/todos/11", RecordingID: 11, Status: domain.CatchupStatusAnswered, Urgency: domain.CatchupUrgencyLow},
		},
	}

	stub := &stubCatchupRunner{view: view}
	spaces := stubSpaceFinder{
		spaces: map[string]*domain.TaskSpace{
			"sp-1": {BaseModel: domain.BaseModel{ID: "sp-1"}, OrgID: "org-1", Name: "Project Alpha"},
		},
	}
	h := NewBasecampCatchupHandler(stub, spaces)

	r := chi.NewRouter()
	r.Get("/api/v1/task-spaces/{id}/basecamp/catchup", h.Get)
	r.Post("/api/v1/task-spaces/{id}/basecamp/catchup", h.Refresh)

	outsider := &domain.ClaimsJWT{UserID: "u-out", Orgs: []domain.OrgMembershipClaim{{OrgID: "org-other", Role: domain.OrgRoleAdmin}}}
	viewer := &domain.ClaimsJWT{UserID: "u-view", Orgs: []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleViewer}}}
	member := &domain.ClaimsJWT{UserID: "u-mem", Orgs: []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleMember}}}

	// 1. Outsider gets 404 (never leaks space existence across organizations).
	rec := httptest.NewRecorder()
	r.ServeHTTP(rec, withClaims(httptest.NewRequest(http.MethodGet, "/api/v1/task-spaces/sp-1/basecamp/catchup", nil), outsider))
	if rec.Code != http.StatusNotFound {
		t.Fatalf("outsider GET status = %d, want 404", rec.Code)
	}

	// 2. Unknown space gets 404.
	rec = httptest.NewRecorder()
	r.ServeHTTP(rec, withClaims(httptest.NewRequest(http.MethodGet, "/api/v1/task-spaces/sp-missing/basecamp/catchup", nil), member))
	if rec.Code != http.StatusNotFound {
		t.Fatalf("missing space GET status = %d, want 404", rec.Code)
	}

	// 3. Viewer can GET and filter by ?status=pending while keeping full summary counts.
	rec = httptest.NewRecorder()
	r.ServeHTTP(rec, withClaims(httptest.NewRequest(http.MethodGet, "/api/v1/task-spaces/sp-1/basecamp/catchup?day=2026-12-10&status=pending", nil), viewer))
	if rec.Code != http.StatusOK {
		t.Fatalf("viewer GET status = %d, want 200: %s", rec.Code, rec.Body.String())
	}
	var resp struct {
		Success bool                        `json:"success"`
		Data    *domain.BasecampCatchupView `json:"data"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil || !resp.Success || resp.Data == nil {
		t.Fatalf("decode GET response: %v %s", err, rec.Body.String())
	}
	if len(resp.Data.Items) != 1 || resp.Data.Items[0].RecordingID != 10 || resp.Data.Summary.TotalCandidates != 2 {
		t.Fatalf("filtered items = %+v", resp.Data)
	}

	// 4. Invalid status filter returns 400.
	rec = httptest.NewRecorder()
	r.ServeHTTP(rec, withClaims(httptest.NewRequest(http.MethodGet, "/api/v1/task-spaces/sp-1/basecamp/catchup?status=invalid", nil), viewer))
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("bad status filter = %d, want 400", rec.Code)
	}

	// 5. Invalid day returns 400.
	stub.getErr = service.ErrBadBriefDay
	rec = httptest.NewRecorder()
	r.ServeHTTP(rec, withClaims(httptest.NewRequest(http.MethodGet, "/api/v1/task-spaces/sp-1/basecamp/catchup?day=bad", nil), viewer))
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("bad day = %d, want 400", rec.Code)
	}
	stub.getErr = nil

	// 6. Viewer cannot POST refresh (403); outsider gets 404.
	rec = httptest.NewRecorder()
	r.ServeHTTP(rec, withClaims(httptest.NewRequest(http.MethodPost, "/api/v1/task-spaces/sp-1/basecamp/catchup", nil), viewer))
	if rec.Code != http.StatusForbidden {
		t.Fatalf("viewer POST status = %d, want 403", rec.Code)
	}
	rec = httptest.NewRecorder()
	r.ServeHTTP(rec, withClaims(httptest.NewRequest(http.MethodPost, "/api/v1/task-spaces/sp-1/basecamp/catchup", nil), outsider))
	if rec.Code != http.StatusNotFound {
		t.Fatalf("outsider POST status = %d, want 404", rec.Code)
	}

	// 7. Member can POST refresh.
	rec = httptest.NewRecorder()
	r.ServeHTTP(rec, withClaims(httptest.NewRequest(http.MethodPost, "/api/v1/task-spaces/sp-1/basecamp/catchup", bytes.NewBufferString(`{"refresh":true}`)), member))
	if rec.Code != http.StatusOK || !stub.lastForce {
		t.Fatalf("member POST status = %d force=%v", rec.Code, stub.lastForce)
	}
}
