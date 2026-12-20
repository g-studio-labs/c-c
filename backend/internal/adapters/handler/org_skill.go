package handler

import (
	"errors"
	"net/http"
	"strconv"
	"strings"

	"github.com/go-chi/chi/v5"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

type OrgSkillHandler struct {
	svc *service.OrgSkillService
}

func NewOrgSkillHandler(svc *service.OrgSkillService) *OrgSkillHandler {
	return &OrgSkillHandler{svc: svc}
}

func orgSkillError(w http.ResponseWriter, err error) {
	switch {
	case errors.Is(err, domain.ErrOrgSkillInvalidSlug),
		errors.Is(err, domain.ErrOrgSkillReservedSlug),
		errors.Is(err, domain.ErrOrgSkillInvalidName),
		errors.Is(err, domain.ErrOrgSkillInvalidDesc),
		errors.Is(err, domain.ErrOrgSkillInvalidBody),
		errors.Is(err, domain.ErrOrgSkillInvalidFilePath),
		errors.Is(err, domain.ErrOrgSkillFileTooLarge),
		errors.Is(err, domain.ErrOrgSkillFileBinary),
		errors.Is(err, domain.ErrOrgSkillDuplicateFile),
		errors.Is(err, domain.ErrOrgSkillTooManyFiles),
		errors.Is(err, domain.ErrOrgSkillTooManyDecisions),
		errors.Is(err, domain.ErrOrgSkillInvalidChangeNote),
		errors.Is(err, service.ErrOrgSkillInvalidSpace),
		errors.Is(err, service.ErrOrgSkillInvalidDecision):
		SendErrorResponse(w, http.StatusBadRequest, err.Error(), "org-skill-invalid")
	case errors.Is(err, repository.ErrOrgSkillNotFound):
		SendErrorResponse(w, http.StatusNotFound, "Skill not found", "not-found")
	case errors.Is(err, repository.ErrOrgSkillSlugTaken):
		SendErrorResponse(w, http.StatusConflict, "A skill with that slug already exists in this organization", "org-skill-slug-taken")
	default:
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to handle organization skill", err.Error())
	}
}

func (h *OrgSkillHandler) List(w http.ResponseWriter, r *http.Request) {
	orgID := chi.URLParam(r, "orgId")
	if _, ok := authorizeOrg(w, r, orgID, false); !ok {
		return
	}
	spaceID := strings.TrimSpace(r.URL.Query().Get("spaceId"))
	includeDisabled := strings.EqualFold(strings.TrimSpace(r.URL.Query().Get("includeDisabled")), "true")
	skills, err := h.svc.List(orgID, spaceID, includeDisabled)
	if err != nil {
		orgSkillError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.OrgSkillSummary]{Success: true, Data: skills})
}

func (h *OrgSkillHandler) Get(w http.ResponseWriter, r *http.Request) {
	orgID := chi.URLParam(r, "orgId")
	if _, ok := authorizeOrg(w, r, orgID, false); !ok {
		return
	}
	version := 0
	if raw := strings.TrimSpace(r.URL.Query().Get("version")); raw != "" {
		v, err := strconv.Atoi(raw)
		if err != nil || v < 1 {
			SendErrorResponse(w, http.StatusBadRequest, "version must be a positive integer", "org-skill-invalid-version")
			return
		}
		version = v
	}
	detail, err := h.svc.Get(orgID, chi.URLParam(r, "slugOrId"), version)
	if err != nil {
		orgSkillError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.OrgSkillDetail]{Success: true, Data: detail})
}

func (h *OrgSkillHandler) Create(w http.ResponseWriter, r *http.Request) {
	orgID := chi.URLParam(r, "orgId")
	user, ok := authorizeOrg(w, r, orgID, true)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.CreateOrgSkillRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	detail, err := h.svc.Create(orgID, user.UserID, req)
	if err != nil {
		orgSkillError(w, err)
		return
	}
	SendResult(w, http.StatusCreated, domain.APIResponse[*domain.OrgSkillDetail]{Success: true, Data: detail})
}

func (h *OrgSkillHandler) Update(w http.ResponseWriter, r *http.Request) {
	orgID := chi.URLParam(r, "orgId")
	user, ok := authorizeOrg(w, r, orgID, true)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.UpdateOrgSkillRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	detail, err := h.svc.Update(orgID, chi.URLParam(r, "slugOrId"), user.UserID, req)
	if err != nil {
		orgSkillError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.OrgSkillDetail]{Success: true, Data: detail})
}

func (h *OrgSkillHandler) Delete(w http.ResponseWriter, r *http.Request) {
	orgID := chi.URLParam(r, "orgId")
	if _, ok := authorizeOrg(w, r, orgID, true); !ok {
		return
	}
	if err := h.svc.Delete(orgID, chi.URLParam(r, "slugOrId")); err != nil {
		orgSkillError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[map[string]bool]{Success: true, Data: map[string]bool{"deleted": true}})
}
