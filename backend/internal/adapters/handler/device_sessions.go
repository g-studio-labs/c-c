package handler

import (
	"errors"
	"net/http"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// sessionClosed is wired by the routes (UseSessionCheck), like patAuth.
var sessionClosed func(familyID string) (bool, error)

// UseSessionCheck: who can tell whether a session was closed.
func UseSessionCheck(fn func(familyID string) (bool, error)) { sessionClosed = fn }

// ErrSessionClosed reads «expired-token» on purpose: every client, installed
// ones too, answers that by refreshing, gets a 401 and signs out cleanly.
var ErrSessionClosed = errors.New("expired-token")

// SessionAlive is what makes closing a device take effect at once instead of
// when its access token expires.
func SessionAlive(c *domain.ClaimsJWT) error {
	if c.SessionID == "" || sessionClosed == nil {
		return nil
	}
	closed, err := sessionClosed(c.SessionID)
	if err != nil {
		return err
	}
	if closed {
		return ErrSessionClosed
	}
	return nil
}

// validAccess: an access token whose session is still open.
func validAccess(token string) (*domain.ClaimsJWT, error) {
	claims, err := repository.ValidateAccessToken(token)
	if err != nil {
		return nil, err
	}
	return claims, SessionAlive(claims)
}

// sessionOwner: the devices of a person are theirs in person; a personal token
// neither lists nor closes them. An access token from before device sessions
// cannot say which one is asking, so it is sent to refresh.
func sessionOwner(w http.ResponseWriter, r *http.Request) (*domain.ClaimsJWT, bool) {
	claims, ok := r.Context().Value(repository.UserContextKey).(*domain.ClaimsJWT)
	switch {
	case !ok:
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "invalid-token")
	case claims.ViaToken:
		SendErrorResponse(w, http.StatusForbidden, "Only you, in the app", "needs-a-person")
	case claims.SessionID == "":
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "expired-token")
	default:
		return claims, true
	}
	return nil, false
}

func (h *authHandler) ListSessions(w http.ResponseWriter, r *http.Request) {
	claims, ok := sessionOwner(w, r)
	if !ok {
		return
	}
	out, err := h.authService.ListSessions(claims.UserID, claims.SessionID)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Could not list your devices", "sessions-failed")
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.DeviceSession]{Success: true, Data: out})
}

func (h *authHandler) CloseSession(w http.ResponseWriter, r *http.Request) {
	claims, ok := sessionOwner(w, r)
	if !ok {
		return
	}
	sessionDone(w, h.authService.CloseSession(claims.UserID, chi.URLParam(r, "sessionId")))
}

func (h *authHandler) CloseOtherSessions(w http.ResponseWriter, r *http.Request) {
	claims, ok := sessionOwner(w, r)
	if !ok {
		return
	}
	sessionDone(w, h.authService.CloseOtherSessions(claims.UserID, claims.SessionID))
}

func sessionDone(w http.ResponseWriter, err error) {
	switch {
	case errors.Is(err, repository.ErrSessionNotFound):
		SendErrorResponse(w, http.StatusNotFound, "No such device", err.Error())
	case err != nil:
		SendErrorResponse(w, http.StatusInternalServerError, "Could not close the session", "sessions-failed")
	default:
		SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true, Message: "Session closed"})
	}
}
