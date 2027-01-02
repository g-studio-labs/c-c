package handler

import (
	"errors"
	"net/http"
	"strings"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// Entrar en la nativa con el navegador (command-and-control-632). Las cuatro
// rutas son públicas: quien las llama todavía no tiene sesión.
type DesktopSignInHandler struct {
	svc *service.DesktopSignInService
	// limiter: **el mismo** que el de Login. Aprobar es dar una contraseña, y
	// con un limitador aparte un intruso tendría dos presupuestos de intentos.
	limiter *loginLimiter
}

const (
	// Cada llamada cuenta, salga bien o no: lo que se frena es pedir.
	desktopStartMaxPerIP   = 20
	desktopInspectMaxPerIP = 60
)

// NewAuthHandlers: el login, la entrada de la nativa y las passkeys, con un
// solo limitador. Es la única forma de armarlos juntos, para que no se separen.
func NewAuthHandlers(auth *service.AuthService, desktop *service.DesktopSignInService, passkeys *service.PasskeyService) (AuthHandler, *DesktopSignInHandler, *PasskeyHandler) {
	l := newLoginLimiter()
	return &authHandler{authService: auth, limiter: l}, &DesktopSignInHandler{svc: desktop, limiter: l},
		&PasskeyHandler{svc: passkeys, limiter: l}
}

// Start: `POST /auth/desktop/requests`.
func (h *DesktopSignInHandler) Start(w http.ResponseWriter, r *http.Request) {
	ip := clientIP(r)
	if !h.count(w, "desktop-start-ip:"+ip, desktopStartMaxPerIP) {
		return
	}
	req, err := ValidateRequest[domain.StartDesktopSignInRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", "bad-request")
		return
	}
	out, err := h.svc.Start(req, ip)
	if err != nil {
		desktopError(w, err)
		return
	}
	SendResult(w, http.StatusCreated, domain.APIResponse[*domain.StartDesktopSignInResponse]{Success: true, Data: out})
}

// Inspect: `POST /auth/desktop/inspect`, qué equipo pide entrar.
func (h *DesktopSignInHandler) Inspect(w http.ResponseWriter, r *http.Request) {
	if !h.count(w, "desktop-inspect-ip:"+clientIP(r), desktopInspectMaxPerIP) {
		return
	}
	req, err := ValidateRequest[domain.DesktopSignInRequestRef](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", "bad-request")
		return
	}
	info, err := h.svc.Inspect(req.RequestID)
	if err != nil {
		desktopError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.DesktopSignInInfo]{Success: true, Data: info})
}

// Approve: `POST /auth/desktop/approve`. Cuenta como un login: las mismas
// claves del mismo limitador, por usuario y por IP. No lee `Authorization`.
func (h *DesktopSignInHandler) Approve(w http.ResponseWriter, r *http.Request) {
	req, err := ValidateRequest[domain.ApproveDesktopSignInRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", "bad-request")
		return
	}
	key := strings.ToLower(strings.TrimSpace(req.Username))
	ipKey := "ip:" + clientIP(r)
	if h.limiter.locked(key, loginMaxFailures) || h.limiter.locked(ipKey, loginMaxFailuresPerIP) {
		SendErrorResponse(w, http.StatusTooManyRequests, "Too many attempts", "rate-limited")
		return
	}
	redirect, err := h.svc.Approve(req)
	if errors.Is(err, service.ErrInvalidCredentials) {
		h.limiter.fail(key)
		h.limiter.fail(ipKey)
		SendErrorResponse(w, http.StatusUnauthorized, "Authentication failed", err.Error())
		return
	}
	if err != nil {
		desktopError(w, err)
		return
	}
	h.limiter.reset(key)
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.ApproveDesktopSignInResponse]{
		Success: true, Data: &domain.ApproveDesktopSignInResponse{Redirect: redirect},
	})
}

// Exchange: `POST /auth/desktop/token`. Contesta lo mismo que `/auth/login`.
// Un canje fallido cuenta en la cuenta por IP del login.
func (h *DesktopSignInHandler) Exchange(w http.ResponseWriter, r *http.Request) {
	ipKey := "ip:" + clientIP(r)
	if h.limiter.locked(ipKey, loginMaxFailuresPerIP) {
		SendErrorResponse(w, http.StatusTooManyRequests, "Too many attempts", "rate-limited")
		return
	}
	req, err := ValidateRequest[domain.ExchangeDesktopCodeRequest](r)
	if err != nil {
		h.limiter.fail(ipKey)
		SendErrorResponse(w, http.StatusBadRequest, "Could not sign in", "code-invalid")
		return
	}
	out, err := h.svc.Exchange(req)
	if errors.Is(err, repository.ErrDesktopCodeInvalid) {
		h.limiter.fail(ipKey)
		SendErrorResponse(w, http.StatusBadRequest, "Could not sign in", "code-invalid")
		return
	}
	if err != nil {
		desktopError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.AuthResponse]{Success: true, Message: "Login successful", Data: out})
}

// count: cuenta la llamada y dice si puede seguir.
func (h *DesktopSignInHandler) count(w http.ResponseWriter, key string, max int) bool {
	if h.limiter.locked(key, max) {
		SendErrorResponse(w, http.StatusTooManyRequests, "Too many attempts", "rate-limited")
		return false
	}
	h.limiter.fail(key)
	return true
}

func desktopError(w http.ResponseWriter, err error) {
	switch {
	case errors.Is(err, service.ErrPKCEMethod):
		SendErrorResponse(w, http.StatusBadRequest, "Only S256 is accepted", "pkce-method")
	case errors.Is(err, service.ErrDesktopBadRequest):
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", "bad-request")
	case errors.Is(err, repository.ErrDesktopRequestUnknown):
		SendErrorResponse(w, http.StatusNotFound, "Unknown request", "request-unknown")
	case errors.Is(err, repository.ErrDesktopRequestExpired):
		SendErrorResponse(w, http.StatusGone, "This request expired", "request-expired")
	case errors.Is(err, repository.ErrDesktopAlreadyApproved):
		SendErrorResponse(w, http.StatusConflict, "This request was already approved", "already-approved")
	default:
		SendErrorResponse(w, http.StatusInternalServerError, "Desktop sign-in failed", "desktop-sign-in-failed")
	}
}
