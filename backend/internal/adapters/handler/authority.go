package handler

import (
	"errors"
	"net/http"
	"strconv"
	"strings"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// AuthorityHandler: el mapa de autoridad y el registro de acciones
// (command-and-control-605, ver domain/authority.go). Leer basta con ser
// miembro; escribir una regla pide ser admin **en persona**.
type AuthorityHandler struct {
	requests *service.RequestService
}

func NewAuthorityHandler(requests *service.RequestService) *AuthorityHandler {
	return &AuthorityHandler{requests: requests}
}

func authorityError(w http.ResponseWriter, err error) {
	var ruleErr *service.AuthorityRuleError
	var incomplete *service.ActionRecordIncompleteError
	switch {
	case errors.Is(err, service.ErrAuthorityInPerson):
		SendErrorResponse(w, http.StatusForbidden,
			"The authority map is changed by an admin in person, never with a personal token.", "authority-in-person")
	case errors.Is(err, service.ErrAuthorityNotAdmin):
		SendErrorResponse(w, http.StatusForbidden, "Only an admin of the organization changes the authority map.", "admin-required")
	case errors.Is(err, service.ErrAuthorityLocked):
		SendErrorResponse(w, http.StatusConflict, "A locked rule is never lowered nor unlocked.", "authority-locked")
	case errors.Is(err, repository.ErrAuthorityRuleReplaced):
		SendErrorResponse(w, http.StatusConflict, "That rule was already replaced by another. Read the map again.", "authority-rule-replaced")
	case errors.Is(err, repository.ErrAuthorityRuleNotFound), errors.Is(err, service.ErrRequestTask):
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
	case errors.As(err, &ruleErr):
		SendErrorResponse(w, http.StatusBadRequest, err.Error(), "authority-rule-invalid")
	case errors.As(err, &incomplete):
		SendErrorResponse(w, http.StatusBadRequest, err.Error(), "action-record-incomplete")
	case errors.Is(err, service.ErrActionNeedsRequest):
		SendErrorResponse(w, http.StatusUnprocessableEntity,
			"The authority map makes this class 3 or 4: ask for it with create_request instead of logging it as done.", "action-needs-request")
	case errors.Is(err, domain.ErrActionForbidden):
		SendErrorResponse(w, http.StatusUnprocessableEntity, err.Error(), "action-forbidden")
	default:
		SendErrorResponse(w, http.StatusInternalServerError, "Request failed", err.Error())
	}
}

// orgOf: la organización de la consulta, por `orgId` o por la tarea.
func (h *AuthorityHandler) task(w http.ResponseWriter, r *http.Request, user *domain.ClaimsJWT, ref string, needWrite bool) (*domain.Task, bool) {
	task, err := h.requests.ResolveTask(MemberOrgs(user), ref)
	if err != nil {
		authorityError(w, err)
		return nil, false
	}
	if _, ok := authorizeOrg(w, r, task.OrgID, needWrite); !ok {
		return nil, false
	}
	return task, true
}

// Classify: GET /api/v1/authority/classify?action=&surface=&taskId=
func (h *AuthorityHandler) Classify(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "no-claims")
		return
	}
	q := r.URL.Query()
	if strings.TrimSpace(q.Get("action")) == "" || strings.TrimSpace(q.Get("taskId")) == "" {
		SendErrorResponse(w, http.StatusBadRequest, "action and taskId are required", "authority-rule-invalid")
		return
	}
	task, ok := h.task(w, r, user, q.Get("taskId"), false)
	if !ok {
		return
	}
	v, err := h.requests.Authority().ClassifyView(task, user.UserID, q.Get("action"), q.Get("surface"))
	if err != nil {
		authorityError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[domain.AuthorityClassifyView]{Success: true, Data: v})
}

// Mode: GET /api/v1/authority/mode?orgId=
func (h *AuthorityHandler) Mode(w http.ResponseWriter, r *http.Request) {
	org := strings.TrimSpace(r.URL.Query().Get("orgId"))
	if org == "" {
		SendErrorResponse(w, http.StatusBadRequest, "orgId is required", "authority-rule-invalid")
		return
	}
	if _, ok := authorizeOrg(w, r, org, false); !ok {
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[domain.AuthorityModeView]{Success: true, Data: domain.AuthorityModeView{Mode: h.requests.Authority().Mode(org)}})
}

// Rules: GET /api/v1/authority/rules?orgId=&all=1
func (h *AuthorityHandler) Rules(w http.ResponseWriter, r *http.Request) {
	org := strings.TrimSpace(r.URL.Query().Get("orgId"))
	if org == "" {
		SendErrorResponse(w, http.StatusBadRequest, "orgId is required", "authority-rule-invalid")
		return
	}
	if _, ok := authorizeOrg(w, r, org, false); !ok {
		return
	}
	out, err := h.requests.Authority().Rules(org, r.URL.Query().Get("all") == "1")
	if err != nil {
		authorityError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.AuthorityRuleView]{Success: true, Data: out})
}

// WriteRule: POST /api/v1/authority/rules. Admin y en persona: el middleware
// ya no deja pasar un token aquí, y el servicio lo vuelve a mirar.
func (h *AuthorityHandler) WriteRule(w http.ResponseWriter, r *http.Request) {
	req, err := ValidateRequest[domain.WriteAuthorityRuleRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	user, ok := authorizeOrg(w, r, req.OrgID, true)
	if !ok {
		return
	}
	role, _ := user.RoleInOrg(req.OrgID)
	author := service.AuthorityAuthor{UserID: user.UserID, Admin: user.Superadmin || role == domain.OrgRoleAdmin, ViaToken: user.ViaToken}
	v, err := h.requests.Authority().WriteRule(author, req)
	if err != nil {
		authorityError(w, err)
		return
	}
	SendResult(w, http.StatusCreated, domain.APIResponse[*domain.AuthorityRuleView]{Success: true, Data: v})
}

// RecordAction: POST /api/v1/actions.
func (h *AuthorityHandler) RecordAction(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "no-claims")
		return
	}
	req, err := ValidateRequest[domain.RecordActionRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	task, ok := h.task(w, r, user, req.TaskID, true)
	if !ok {
		return
	}
	v, err := h.requests.Authority().RecordAction(task, user.UserID, requestVia(r, user), req)
	if err != nil {
		authorityError(w, err)
		return
	}
	SendResult(w, http.StatusCreated, domain.APIResponse[*domain.ActionRecordView]{Success: true, Data: v})
}

// ListActions: GET /api/v1/actions?taskId=&orgId=&since=<RFC3339>&limit=
func (h *AuthorityHandler) ListActions(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "no-claims")
		return
	}
	q := r.URL.Query()
	f := repository.ActionFilter{OrgIDs: MemberOrgs(user)}
	if org := strings.TrimSpace(q.Get("orgId")); org != "" {
		if _, ok := authorizeOrg(w, r, org, false); !ok {
			return
		}
		f.OrgIDs = []string{org}
	}
	if t := strings.TrimSpace(q.Get("taskId")); t != "" {
		task, ok := h.task(w, r, user, t, false)
		if !ok {
			return
		}
		f.TaskID, f.OrgIDs = task.ID, []string{task.OrgID}
	}
	if raw := strings.TrimSpace(q.Get("since")); raw != "" {
		since, err := time.Parse(time.RFC3339, raw)
		if err != nil {
			SendErrorResponse(w, http.StatusBadRequest, "since is an RFC 3339 time", "bad-since")
			return
		}
		f.Since = &since
	}
	if n, err := strconv.Atoi(q.Get("limit")); err == nil {
		f.Limit = n
	}
	out, err := h.requests.Authority().ListActions(f)
	if err != nil {
		authorityError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.ActionRecordView]{Success: true, Data: out})
}
