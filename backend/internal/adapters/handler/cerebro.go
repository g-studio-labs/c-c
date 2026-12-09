package handler

import (
	"errors"
	"io"
	"net/http"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// CerebroHandler: the notices of the knowledge base (see domain/cerebro_notice.go).
type CerebroHandler struct {
	svc    *service.CerebroNoticeService
	spaces *repository.TaskRepository
}

func NewCerebroHandler(svc *service.CerebroNoticeService, spaces *repository.TaskRepository) *CerebroHandler {
	return &CerebroHandler{svc: svc, spaces: spaces}
}

// Webhook: `POST /webhooks/cerebro/{sourceId}`, outside the JWT. The proof is
// the signature; the path is not a secret. An unknown source is a bare 404.
func (h *CerebroHandler) Webhook(w http.ResponseWriter, r *http.Request) {
	body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, domain.CerebroNoticeMaxBody))
	if err != nil {
		w.WriteHeader(http.StatusRequestEntityTooLarge)
		return
	}
	err = h.svc.HandleNotice(chi.URLParam(r, "sourceId"), r.Header.Get(domain.CerebroTimestampHeader),
		r.Header.Get(domain.CerebroSignatureHeader), body)
	switch {
	case err == nil:
		w.WriteHeader(http.StatusNoContent)
	case errors.Is(err, domain.ErrCerebroNoSource):
		w.WriteHeader(http.StatusNotFound)
	case errors.Is(err, domain.ErrCerebroSignature), errors.Is(err, domain.ErrCerebroStale):
		w.WriteHeader(http.StatusUnauthorized)
	case errors.Is(err, domain.ErrCerebroBody):
		w.WriteHeader(http.StatusBadRequest)
	case errors.Is(err, service.ErrCerebroRateLimited):
		w.WriteHeader(http.StatusTooManyRequests)
	default:
		// The sender retries what is not 2xx.
		w.WriteHeader(http.StatusInternalServerError)
	}
}

// SetSecret: `PUT /api/v1/task-spaces/{id}/sources/{sourceId}/secret`. The
// secret is sealed and never returned.
func (h *CerebroHandler) SetSecret(w http.ResponseWriter, r *http.Request) {
	sp, err := h.spaces.FindSpace(chi.URLParam(r, "id"))
	if err != nil {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return
	}
	if _, ok := authorizeOrg(w, r, sp.OrgID, true); !ok {
		return
	}
	req, err := ValidateRequest[domain.CerebroSecretRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	sourceID := chi.URLParam(r, "sourceId")
	if src, err := h.svc.Source(sourceID); err != nil || src.SpaceID != sp.ID {
		SendErrorResponse(w, http.StatusNotFound, "No knowledge-base source with that id in this space", domain.ErrSourceNotFound.Error())
		return
	}
	switch err := h.svc.SetSecret(sourceID, req.Secret); {
	case err == nil:
		w.WriteHeader(http.StatusNoContent)
	case errors.Is(err, domain.ErrCerebroSecret):
		SendErrorResponse(w, http.StatusBadRequest, "The secret is between 32 and 256 characters", err.Error())
	case errors.Is(err, service.ErrCerebroOff):
		SendErrorResponse(w, http.StatusServiceUnavailable, "This server cannot seal secrets (REPORTS_KEK is not set)", err.Error())
	default:
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to store the secret", err.Error())
	}
}
