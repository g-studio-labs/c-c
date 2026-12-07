package handler

import (
	"errors"
	"net/http"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// PinHandler: lo fijado en los espacios y quién trabaja ahora
// (command-and-control-670).
type PinHandler struct {
	svc    *service.PinService
	spaces *repository.TaskRepository
}

func NewPinHandler(svc *service.PinService, spaces *repository.TaskRepository) *PinHandler {
	return &PinHandler{svc: svc, spaces: spaces}
}

// org: la organización de `?orgId=`, sólo para quien es de ella.
func (h *PinHandler) org(w http.ResponseWriter, r *http.Request) (string, bool) {
	orgID := r.URL.Query().Get("orgId")
	if orgID == "" {
		SendErrorResponse(w, http.StatusBadRequest, "orgId is required", "org-required")
		return "", false
	}
	if _, ok := authorizeOrg(w, r, orgID, false); !ok {
		return "", false
	}
	return orgID, true
}

// List: GET /api/v1/pins?orgId=.
func (h *PinHandler) List(w http.ResponseWriter, r *http.Request) {
	orgID, ok := h.org(w, r)
	if !ok {
		return
	}
	out, err := h.svc.List(orgID)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to read the pins", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.PinView]{Success: true, Data: out})
}

// WorkingNow: GET /api/v1/pins/working-now?orgId=.
func (h *PinHandler) WorkingNow(w http.ResponseWriter, r *http.Request) {
	orgID, ok := h.org(w, r)
	if !ok {
		return
	}
	out, err := h.svc.WorkingNow(orgID)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to read who is working", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.WorkingNow]{Success: true, Data: out})
}

// Pin: POST /api/v1/pins. Fija cualquier miembro que escribe.
func (h *PinHandler) Pin(w http.ResponseWriter, r *http.Request) {
	req, err := ValidateRequest[domain.PinRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	sp, err := h.spaces.FindSpace(req.SpaceID)
	if err != nil {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return
	}
	user, ok := authorizeOrg(w, r, sp.OrgID, true)
	if !ok {
		return
	}
	p, err := h.svc.Pin(sp, req, user.UserID)
	switch {
	case errors.Is(err, domain.ErrPinKind):
		SendErrorResponse(w, http.StatusBadRequest, "A pin's kind is one of: doc_page, task, list, goal", err.Error())
	case errors.Is(err, domain.ErrPinTarget):
		SendErrorResponse(w, http.StatusNotFound, "Nothing of that kind with that id in this space", err.Error())
	case err != nil:
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to pin", err.Error())
	default:
		SendResult(w, http.StatusOK, domain.APIResponse[*domain.Pin]{Success: true, Data: p})
	}
}

// Unpin: DELETE /api/v1/pins/{id}.
func (h *PinHandler) Unpin(w http.ResponseWriter, r *http.Request) {
	p, err := h.svc.Find(chi.URLParam(r, "id"))
	if err != nil {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return
	}
	if _, ok := authorizeOrg(w, r, p.OrgID, true); !ok {
		return
	}
	if err := h.svc.Unpin(p); err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to unpin", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.Pin]{Success: true, Data: p})
}
