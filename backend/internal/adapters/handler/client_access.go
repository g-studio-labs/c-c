package handler

import (
	"errors"
	"io"
	"net/http"
	"strconv"
	"strings"

	"github.com/go-chi/chi/v5"
	"github.com/guz-studio/cac/backend/internal/adapters/mediastore"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

type ClientAccessHandler struct {
	svc   *service.ClientAccessService
	store *mediastore.Store
}

func NewClientAccessHandler(svc *service.ClientAccessService, store *mediastore.Store) *ClientAccessHandler {
	return &ClientAccessHandler{svc: svc, store: store}
}

func clientError(w http.ResponseWriter, err error) {
	switch {
	case errors.Is(err, repository.ErrReportNotFound), errors.Is(err, repository.ErrImageNotFound),
		errors.Is(err, repository.ErrClientNotFound):
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
	case errors.Is(err, service.ErrForbidden):
		SendErrorResponse(w, http.StatusForbidden, "Forbidden", "forbidden")
	case errors.Is(err, service.ErrClientSpaces):
		SendErrorResponse(w, http.StatusBadRequest, "Unknown space", err.Error())
	case errors.Is(err, service.ErrClientIsMember), errors.Is(err, repository.ErrEmailTaken):
		SendErrorResponse(w, http.StatusConflict, err.Error(), err.Error())
	case errors.Is(err, service.ErrEmptyComment):
		SendErrorResponse(w, http.StatusBadRequest, "Comment needs a body or at least one image", err.Error())
	case errors.Is(err, service.ErrImagesUnavailable):
		SendErrorResponse(w, http.StatusServiceUnavailable, "Image storage unavailable", "images-unavailable")
	default:
		lg.Error("client access: " + err.Error())
		SendErrorResponse(w, http.StatusInternalServerError, "Request failed", "client-access-failed")
	}
}

func clientResult[T any](w http.ResponseWriter, status int, data T, err error) {
	if err != nil {
		clientError(w, err)
		return
	}
	SendResult(w, status, domain.APIResponse[T]{Success: true, Data: data})
}

func (h *ClientAccessHandler) user(w http.ResponseWriter, r *http.Request) (*domain.ClaimsJWT, bool) {
	user, ok := currentUser(r)
	if !ok || user.UserID == "" {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "no-claims")
		return nil, false
	}
	return user, true
}

// ─── Admin de la organización ────────────────────────────────────────────────

func (h *ClientAccessHandler) List(w http.ResponseWriter, r *http.Request) {
	user, ok := h.user(w, r)
	if !ok {
		return
	}
	out, err := h.svc.List(chi.URLParam(r, "id"), user.UserID, user.Superadmin)
	clientResult(w, http.StatusOK, out, err)
}

func (h *ClientAccessHandler) Invite(w http.ResponseWriter, r *http.Request) {
	user, ok := h.user(w, r)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.InviteClientRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	out, err := h.svc.Invite(r.Context(), chi.URLParam(r, "id"), user.UserID, user.Superadmin,
		r.Header.Get("Accept-Language"), req)
	clientResult(w, http.StatusCreated, out, err)
}

func (h *ClientAccessHandler) SetSpaces(w http.ResponseWriter, r *http.Request) {
	user, ok := h.user(w, r)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.SetClientSpacesRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	out, err := h.svc.SetSpaces(r.Context(), chi.URLParam(r, "id"), chi.URLParam(r, "userId"), user.UserID, user.Superadmin,
		r.Header.Get("Accept-Language"), req.SpaceIDs)
	clientResult(w, http.StatusOK, out, err)
}

func (h *ClientAccessHandler) Remove(w http.ResponseWriter, r *http.Request) {
	user, ok := h.user(w, r)
	if !ok {
		return
	}
	_, err := h.svc.SetSpaces(r.Context(), chi.URLParam(r, "id"), chi.URLParam(r, "userId"), user.UserID, user.Superadmin, "", nil)
	clientResult[any](w, http.StatusOK, nil, err)
}

// ─── El cliente ──────────────────────────────────────────────────────────────

func (h *ClientAccessHandler) Spaces(w http.ResponseWriter, r *http.Request) {
	user, ok := h.user(w, r)
	if !ok {
		return
	}
	out, err := h.svc.Spaces(user.UserID)
	clientResult(w, http.StatusOK, out, err)
}

func (h *ClientAccessHandler) Items(w http.ResponseWriter, r *http.Request) {
	user, ok := h.user(w, r)
	if !ok {
		return
	}
	qs := r.URL.Query()
	limit, offset := 50, 0
	if n, err := strconv.Atoi(qs.Get("limit")); err == nil && n > 0 {
		limit = min(n, 200)
	}
	if n, err := strconv.Atoi(qs.Get("offset")); err == nil && n > 0 {
		offset = n
	}
	out, err := h.svc.Items(user.UserID, chi.URLParam(r, "spaceId"), strings.TrimSpace(qs.Get("q")), limit, offset)
	clientResult(w, http.StatusOK, out, err)
}

func (h *ClientAccessHandler) Item(w http.ResponseWriter, r *http.Request) {
	user, ok := h.user(w, r)
	if !ok {
		return
	}
	out, err := h.svc.Item(user.UserID, chi.URLParam(r, "spaceId"), chi.URLParam(r, "itemId"))
	clientResult(w, http.StatusOK, out, err)
}

// Image sirve los bytes con la sesión, sin dirección firmada: una firmada
// seguiría valiendo después de quitar el acceso.
func (h *ClientAccessHandler) Image(w http.ResponseWriter, r *http.Request) {
	user, ok := h.user(w, r)
	if !ok {
		return
	}
	img, err := h.svc.Image(user.UserID, chi.URLParam(r, "spaceId"), chi.URLParam(r, "itemId"), chi.URLParam(r, "imageId"))
	if err != nil {
		clientError(w, err)
		return
	}
	if h.store == nil || !h.store.Enabled() {
		SendErrorResponse(w, http.StatusServiceUnavailable, "Image storage unavailable", "store-disabled")
		return
	}
	obj, err := h.store.Get(r.Context(), img.Path)
	if err != nil {
		SendErrorResponse(w, http.StatusBadGateway, "Failed to fetch image", "fetch-failed")
		return
	}
	defer obj.Body.Close()
	ct := img.ContentType
	if ct == "" {
		ct = obj.ContentType
	}
	setFileHeaders(w, ct, img.FileName)
	w.Header().Set("Cache-Control", "private, no-store")
	w.WriteHeader(http.StatusOK)
	_, _ = io.Copy(w, obj.Body)
}

func (h *ClientAccessHandler) Reply(w http.ResponseWriter, r *http.Request) {
	user, ok := h.user(w, r)
	if !ok {
		return
	}
	images, ok := readMultipartImages(w, r, "images")
	if !ok {
		return
	}
	out, err := h.svc.Reply(r.Context(), user.UserID, chi.URLParam(r, "spaceId"), chi.URLParam(r, "itemId"),
		strings.TrimSpace(r.FormValue("body")), images)
	clientResult(w, http.StatusCreated, out, err)
}
