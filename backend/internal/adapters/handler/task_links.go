package handler

import (
	"errors"
	"net/http"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

func sendTaskLinkError(w http.ResponseWriter, err error) {
	switch {
	case errors.Is(err, repository.ErrTaskLinkTarget):
		SendErrorResponse(w, http.StatusBadRequest, err.Error(), "link-target")
	case errors.Is(err, repository.ErrTaskLinkNotFound):
		SendErrorResponse(w, http.StatusNotFound, err.Error(), "not-found")
	case errors.Is(err, repository.ErrTaskLinkRemoved):
		SendErrorResponse(w, http.StatusConflict, err.Error(), "link-removed")
	default:
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to save the link", err.Error())
	}
}

func (h *taskHandler) SetTaskLink(w http.ResponseWriter, r *http.Request) {
	t, ok := h.resolveTask(w, r, chi.URLParam(r, "id"), true)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.SetTaskLinkRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	if (req.PageID == "") == (req.SectionID == "") {
		SendErrorResponse(w, http.StatusBadRequest, "Send exactly one of pageId and sectionId", "link-target")
		return
	}
	link, err := h.svc.SetLink(t, req)
	if err != nil {
		sendTaskLinkError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.TaskDocLink]{Success: true, Data: link})
}

func (h *taskHandler) DeleteTaskLink(w http.ResponseWriter, r *http.Request) {
	t, ok := h.resolveTask(w, r, chi.URLParam(r, "id"), true)
	if !ok {
		return
	}
	if err := h.svc.DeleteLink(t, chi.URLParam(r, "linkId")); err != nil {
		sendTaskLinkError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true})
}

func (h *taskHandler) ReviewTaskLink(w http.ResponseWriter, r *http.Request) {
	t, ok := h.resolveTask(w, r, chi.URLParam(r, "id"), true)
	if !ok {
		return
	}
	user, _ := currentUser(r)
	link, err := h.svc.ReviewLink(t, chi.URLParam(r, "linkId"), user.UserID)
	if err != nil {
		sendTaskLinkError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.TaskDocLink]{Success: true, Data: link})
}

// Coverage: which tasks point at each section of a page or home tab.
func (h *docHandler) Coverage(w http.ResponseWriter, r *http.Request) {
	kind, id, _, ok := h.resolveOwner(w, r)
	if !ok {
		return
	}
	pageID, tab := chi.URLParam(r, "pageId"), chi.URLParam(r, "tab")
	if pageID == "" && !domain.IsDocTabKey(tab) {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return
	}
	out, err := h.svc.Coverage(kind, id, pageID, domain.DocTabKey(tab))
	if errors.Is(err, repository.ErrTaskLinkTarget) {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return
	}
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to load coverage", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.DocCoverage]{Success: true, Data: out})
}
