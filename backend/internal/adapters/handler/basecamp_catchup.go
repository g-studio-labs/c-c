package handler

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"strings"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

type basecampCatchupRunner interface {
	GetSpaceCatchup(spaceID, day string) (*domain.BasecampCatchupView, error)
	RunSpaceCatchup(ctx context.Context, spaceID string, refresh bool) (*domain.BasecampCatchupView, error)
}

type spaceFinder interface {
	FindSpace(id string) (*domain.TaskSpace, error)
}

// BasecampCatchupHandler serves and refreshes a space's daily classified Basecamp catch-up.
type BasecampCatchupHandler struct {
	svc    basecampCatchupRunner
	spaces spaceFinder
}

func NewBasecampCatchupHandler(svc basecampCatchupRunner, spaces spaceFinder) *BasecampCatchupHandler {
	return &BasecampCatchupHandler{svc: svc, spaces: spaces}
}

func (h *BasecampCatchupHandler) space(w http.ResponseWriter, r *http.Request, needWrite bool) (*domain.TaskSpace, bool) {
	sp, err := h.spaces.FindSpace(chi.URLParam(r, "id"))
	if err != nil {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, false
	}
	if _, ok := authorizeOrg(w, r, sp.OrgID, needWrite); !ok {
		return nil, false
	}
	return sp, true
}

// Get handles GET /api/v1/task-spaces/{id}/basecamp/catchup?day=YYYY-MM-DD&status=pending.
func (h *BasecampCatchupHandler) Get(w http.ResponseWriter, r *http.Request) {
	sp, ok := h.space(w, r, false)
	if !ok {
		return
	}
	statusFilter := strings.TrimSpace(r.URL.Query().Get("status"))
	if statusFilter != "" &&
		statusFilter != domain.CatchupStatusPending &&
		statusFilter != domain.CatchupStatusAnswered &&
		statusFilter != domain.CatchupStatusNoReplyNeeded {
		SendErrorResponse(w, http.StatusBadRequest, "status must be pending, answered, or no_reply_needed", "basecamp-catchup-bad-status")
		return
	}

	view, err := h.svc.GetSpaceCatchup(sp.ID, strings.TrimSpace(r.URL.Query().Get("day")))
	if errors.Is(err, service.ErrBadBriefDay) {
		SendErrorResponse(w, http.StatusBadRequest, err.Error(), "brief-bad-day")
		return
	}
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Basecamp catch-up failed", err.Error())
		return
	}
	if view != nil && statusFilter != "" {
		filtered := make([]domain.BasecampCatchupItem, 0, len(view.Items))
		for _, it := range view.Items {
			if it.Status == statusFilter {
				filtered = append(filtered, it)
			}
		}
		view.Items = filtered
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.BasecampCatchupView]{Success: true, Data: view})
}

type refreshBasecampCatchupRequest struct {
	Refresh *bool `json:"refresh"`
}

// Refresh handles POST /api/v1/task-spaces/{id}/basecamp/catchup.
func (h *BasecampCatchupHandler) Refresh(w http.ResponseWriter, r *http.Request) {
	sp, ok := h.space(w, r, true)
	if !ok {
		return
	}
	refresh := true
	if r.Body != nil {
		raw, err := io.ReadAll(io.LimitReader(r.Body, 4096))
		if err != nil {
			SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
			return
		}
		if len(strings.TrimSpace(string(raw))) > 0 {
			var req refreshBasecampCatchupRequest
			if err := json.Unmarshal(raw, &req); err != nil {
				SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
				return
			}
			if req.Refresh != nil {
				refresh = *req.Refresh
			}
		}
	}
	view, err := h.svc.RunSpaceCatchup(r.Context(), sp.ID, refresh)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Basecamp catch-up failed", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.BasecampCatchupView]{Success: true, Data: view})
}
