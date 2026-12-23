package handler

import (
	"errors"
	"net/http"
	"strings"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// PasskeyHandler serves the passkey routes. The sign-in ones are public; the
// ones that manage a person's passkeys ask for that person, in person.
type PasskeyHandler struct {
	svc *service.PasskeyService
	// limiter is the one of Login: a password given here counts like there.
	limiter *loginLimiter
}

// Asking for a challenge writes a row, so it is counted per IP.
const passkeyOptionsMaxPerIP = 120

func (h *PasskeyHandler) challenge(w http.ResponseWriter, r *http.Request, open func() (*domain.PasskeyChallenge, error)) {
	key := "passkey-options-ip:" + clientIP(r)
	if h.limiter.locked(key, passkeyOptionsMaxPerIP) {
		SendErrorResponse(w, http.StatusTooManyRequests, "Too many attempts", "rate-limited")
		return
	}
	h.limiter.fail(key)
	out, err := open()
	if err != nil {
		passkeyError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.PasskeyChallenge]{Success: true, Data: out})
}

// SignInOptions: `POST /auth/passkey/options`.
func (h *PasskeyHandler) SignInOptions(w http.ResponseWriter, r *http.Request) {
	h.challenge(w, r, h.svc.BeginSignIn)
}

// SignIn: `POST /auth/passkey/login`. Answers like `/auth/login`.
func (h *PasskeyHandler) SignIn(w http.ResponseWriter, r *http.Request) {
	ipKey := "ip:" + clientIP(r)
	if h.limiter.locked(ipKey, loginMaxFailuresPerIP) {
		SendErrorResponse(w, http.StatusTooManyRequests, "Too many attempts", "rate-limited")
		return
	}
	req, err := ValidateRequest[domain.PasskeyLoginRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", "bad-request")
		return
	}
	device := domain.DescribeDevice(req.Device, r.UserAgent(), req.Client == "web")
	req.Device = &device
	out, err := h.svc.SignIn(req)
	if err != nil {
		if errors.Is(err, service.ErrPasskeyRejected) || errors.Is(err, repository.ErrPasskeyCeremony) {
			h.limiter.fail(ipKey)
		}
		passkeyError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.AuthResponse]{Success: true, Message: "Login successful", Data: out})
}

// DesktopOptions: `POST /auth/desktop/passkey/options`.
func (h *PasskeyHandler) DesktopOptions(w http.ResponseWriter, r *http.Request) {
	req, err := ValidateRequest[domain.DesktopSignInRequestRef](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", "bad-request")
		return
	}
	h.challenge(w, r, func() (*domain.PasskeyChallenge, error) { return h.svc.BeginDesktopApproval(req.RequestID) })
}

// ApproveDesktop: `POST /auth/desktop/passkey/approve`.
func (h *PasskeyHandler) ApproveDesktop(w http.ResponseWriter, r *http.Request) {
	ipKey := "ip:" + clientIP(r)
	if h.limiter.locked(ipKey, loginMaxFailuresPerIP) {
		SendErrorResponse(w, http.StatusTooManyRequests, "Too many attempts", "rate-limited")
		return
	}
	req, err := ValidateRequest[domain.DesktopPasskeyApproveRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", "bad-request")
		return
	}
	redirect, err := h.svc.ApproveDesktop(req)
	switch {
	case errors.Is(err, service.ErrPasskeyRejected), errors.Is(err, repository.ErrPasskeyCeremony):
		h.limiter.fail(ipKey)
		passkeyError(w, err)
	case err != nil:
		desktopError(w, err)
	default:
		SendResult(w, http.StatusOK, domain.APIResponse[*domain.ApproveDesktopSignInResponse]{
			Success: true, Data: &domain.ApproveDesktopSignInResponse{Redirect: redirect},
		})
	}
}

func (h *PasskeyHandler) List(w http.ResponseWriter, r *http.Request) {
	claims, ok := sessionOwner(w, r)
	if !ok {
		return
	}
	out, err := h.svc.List(claims.UserID)
	if err != nil {
		passkeyError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.PasskeyInfo]{Success: true, Data: out})
}

// ProofOptions: `POST /auth/passkeys/proof-options`.
func (h *PasskeyHandler) ProofOptions(w http.ResponseWriter, r *http.Request) {
	claims, ok := sessionOwner(w, r)
	if !ok {
		return
	}
	h.challenge(w, r, func() (*domain.PasskeyChallenge, error) { return h.svc.BeginProof(claims.UserID) })
}

// proven runs what asks for the password or a passkey, counting a wrong proof
// like a failed login: a stolen session must not be a place to guess passwords.
func (h *PasskeyHandler) proven(w http.ResponseWriter, r *http.Request, username string, run func() error) bool {
	key := strings.ToLower(username)
	ipKey := "ip:" + clientIP(r)
	if h.limiter.locked(key, loginMaxFailures) || h.limiter.locked(ipKey, loginMaxFailuresPerIP) {
		SendErrorResponse(w, http.StatusTooManyRequests, "Too many attempts", "rate-limited")
		return false
	}
	err := run()
	if errors.Is(err, service.ErrPasskeyProof) {
		h.limiter.fail(key)
		h.limiter.fail(ipKey)
	}
	if err != nil {
		passkeyError(w, err)
		return false
	}
	h.limiter.reset(key)
	return true
}

// AddOptions: `POST /auth/passkeys/options`, with the proof in the body.
func (h *PasskeyHandler) AddOptions(w http.ResponseWriter, r *http.Request) {
	claims, ok := sessionOwner(w, r)
	if !ok {
		return
	}
	proof, err := ValidateRequest[domain.PasskeyProof](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", "bad-request")
		return
	}
	var out *domain.PasskeyChallenge
	if h.proven(w, r, claims.Username, func() (err error) {
		out, err = h.svc.BeginAdd(claims.UserID, proof)
		return err
	}) {
		SendResult(w, http.StatusOK, domain.APIResponse[*domain.PasskeyChallenge]{Success: true, Data: out})
	}
}

func (h *PasskeyHandler) Add(w http.ResponseWriter, r *http.Request) {
	claims, ok := sessionOwner(w, r)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.AddPasskeyRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", "bad-request")
		return
	}
	device := domain.DescribeDevice(nil, r.UserAgent(), true)
	out, err := h.svc.Add(claims.UserID, req, strings.TrimSpace(device.Name+" "+device.OS))
	if err != nil {
		passkeyError(w, err)
		return
	}
	SendResult(w, http.StatusCreated, domain.APIResponse[*domain.PasskeyInfo]{Success: true, Data: out})
}

func (h *PasskeyHandler) Rename(w http.ResponseWriter, r *http.Request) {
	claims, ok := sessionOwner(w, r)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.RenamePasskeyRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", "bad-request")
		return
	}
	if err := h.svc.Rename(claims.UserID, chi.URLParam(r, "passkeyId"), req.Name); err != nil {
		passkeyError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true})
}

// Remove: `POST /auth/passkeys/{passkeyId}/remove`, with the proof in the body.
func (h *PasskeyHandler) Remove(w http.ResponseWriter, r *http.Request) {
	claims, ok := sessionOwner(w, r)
	if !ok {
		return
	}
	proof, err := ValidateRequest[domain.PasskeyProof](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", "bad-request")
		return
	}
	if h.proven(w, r, claims.Username, func() error {
		return h.svc.Remove(claims.UserID, chi.URLParam(r, "passkeyId"), proof)
	}) {
		SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true})
	}
}

// passkeyError: nothing here answers 401 to a signed-in person but the sign-in,
// or the app would take a wrong password for an expired session.
func passkeyError(w http.ResponseWriter, err error) {
	for _, known := range []struct {
		err    error
		status int
		text   string
	}{
		{service.ErrPasskeyRejected, http.StatusUnauthorized, "That passkey did not work"},
		{service.ErrPasskeyProof, http.StatusForbidden, "Could not confirm it is you"},
		{service.ErrPasskeyInvalid, http.StatusBadRequest, "That passkey could not be saved"},
		{service.ErrPasskeyLimit, http.StatusConflict, "Too many passkeys"},
		{service.ErrNoPasskeys, http.StatusConflict, "You have no passkeys"},
		{repository.ErrPasskeyExists, http.StatusConflict, "That passkey is already saved"},
		{repository.ErrPasskeyNotFound, http.StatusNotFound, "No such passkey"},
		{repository.ErrPasskeyCeremony, http.StatusGone, "That took too long, try again"},
	} {
		if errors.Is(err, known.err) {
			SendErrorResponse(w, known.status, known.text, known.err.Error())
			return
		}
	}
	SendErrorResponse(w, http.StatusInternalServerError, "Passkey request failed", "passkey-error")
}
