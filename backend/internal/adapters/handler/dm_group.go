package handler

import (
	"net/http"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// Private groups (domain/dm_group.go). Reading and writing in one go through
// the same handlers as a pair; these only change who is in it and its name.

// wantsGroups: the client says it knows the private groups. The apps already
// installed do not, and must not be handed one.
func wantsGroups(r *http.Request) bool {
	return r.URL.Query().Get("groups") == "1"
}

// groupPerson is the person changing a group, in person. The token allowlist
// already leaves these routes out; this holds if one is ever added there.
func groupPerson(w http.ResponseWriter, r *http.Request) (*domain.ClaimsJWT, bool) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "unauthorized")
		return nil, false
	}
	if user.ViaToken {
		SendErrorResponse(w, http.StatusForbidden,
			"Who is in a private group is decided in person, never with a personal token.", "group-in-person")
		return nil, false
	}
	return user, true
}

func (h *taskHandler) sendGroup(w http.ResponseWriter, status int, g *domain.DMGroupInfo, err error) {
	if mapDMError(w, err) {
		return
	}
	SendResult(w, status, domain.APIResponse[*domain.DMGroupInfo]{Success: true, Data: g})
}

func (h *taskHandler) CreateDMGroup(w http.ResponseWriter, r *http.Request) {
	user, ok := groupPerson(w, r)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.CreateDMGroupRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	g, err := h.dms.CreateGroup(user.UserID, req)
	h.sendGroup(w, http.StatusCreated, g, err)
}

func (h *taskHandler) RenameDMGroup(w http.ResponseWriter, r *http.Request) {
	user, ok := groupPerson(w, r)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.RenameDMGroupRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	g, err := h.dms.RenameGroup(chi.URLParam(r, "id"), user.UserID, req.Name)
	h.sendGroup(w, http.StatusOK, g, err)
}

func (h *taskHandler) DMGroupMembers(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "unauthorized")
		return
	}
	g, err := h.dms.Group(chi.URLParam(r, "id"), user.UserID)
	h.sendGroup(w, http.StatusOK, g, err)
}

func (h *taskHandler) AddDMGroupMembers(w http.ResponseWriter, r *http.Request) {
	user, ok := groupPerson(w, r)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.AddDMMembersRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	g, err := h.dms.AddGroupMembers(chi.URLParam(r, "id"), user.UserID, req.UserIDs)
	h.sendGroup(w, http.StatusOK, g, err)
}

func (h *taskHandler) RemoveDMGroupMember(w http.ResponseWriter, r *http.Request) {
	user, ok := groupPerson(w, r)
	if !ok {
		return
	}
	g, err := h.dms.RemoveGroupMember(chi.URLParam(r, "id"), user.UserID, chi.URLParam(r, "userId"))
	h.sendGroup(w, http.StatusOK, g, err)
}

func (h *taskHandler) LeaveDMGroup(w http.ResponseWriter, r *http.Request) {
	user, ok := groupPerson(w, r)
	if !ok {
		return
	}
	if mapDMError(w, h.dms.LeaveGroup(chi.URLParam(r, "id"), user.UserID)) {
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true, Message: "You left the group"})
}
