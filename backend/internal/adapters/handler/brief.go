package handler

import (
	"errors"
	"net/http"
	"strings"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// briefSource: lo que el handler usa de service.BriefService.
type briefSource interface {
	Get(userID, day string, orgs map[string]bool) (*domain.BriefView, error)
	Seen(userID, day string) (bool, error)
}

// BriefHandler sirve el brief de la mañana de quien pregunta
// (command-and-control-601). **Sólo el suyo**: no hay parámetro de persona,
// así que ni un superadmin ni un token de otro leen el brief de nadie más,
// igual que el diario.
type BriefHandler struct{ svc briefSource }

func NewBriefHandler(svc *service.BriefService) *BriefHandler { return &BriefHandler{svc: svc} }

func (h *BriefHandler) person(w http.ResponseWriter, r *http.Request) (*domain.ClaimsJWT, bool) {
	user, ok := currentUser(r)
	// Una llave de proyecto no es una persona: no tiene brief.
	if !ok || user.UserID == "" || user.ProjectID != "" {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "no-claims")
		return nil, false
	}
	return user, true
}

// Get: GET /api/v1/me/brief?day=YYYY-MM-DD. Sin `day`, el de hoy en la zona de
// la persona. `data: null` si ese día no hay brief.
func (h *BriefHandler) Get(w http.ResponseWriter, r *http.Request) {
	user, ok := h.person(w, r)
	if !ok {
		return
	}
	v, err := h.svc.Get(user.UserID, strings.TrimSpace(r.URL.Query().Get("day")), service.OrgSet(user))
	if errors.Is(err, service.ErrBadBriefDay) {
		SendErrorResponse(w, http.StatusBadRequest, err.Error(), "brief-bad-day")
		return
	}
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Brief failed", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.BriefView]{Success: true, Data: v})
}

// Seen: POST /api/v1/me/brief/seen?day=. Marca visto el brief de quien
// pregunta; `seen: false` si no había o ya estaba visto.
func (h *BriefHandler) Seen(w http.ResponseWriter, r *http.Request) {
	user, ok := h.person(w, r)
	if !ok {
		return
	}
	seen, err := h.svc.Seen(user.UserID, strings.TrimSpace(r.URL.Query().Get("day")))
	if errors.Is(err, service.ErrBadBriefDay) {
		SendErrorResponse(w, http.StatusBadRequest, err.Error(), "brief-bad-day")
		return
	}
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Brief failed", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[map[string]bool]{Success: true, Data: map[string]bool{"seen": seen}})
}
