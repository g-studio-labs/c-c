package handler

import (
	"errors"
	"net/http"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// ConfirmEmail canjea el enlace de confirmación con la sesión de la persona: un
// token personal no confirma correos.
func ConfirmEmail(accounts *service.AccountService) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		claims, ok := currentUser(r)
		if !ok || claims.ViaToken {
			SendErrorResponse(w, http.StatusForbidden, "Sign in to confirm your email", "forbidden")
			return
		}
		req, err := ValidateRequest[domain.AccountLinkRequest](r)
		if err != nil {
			SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
			return
		}
		email, err := accounts.ConfirmEmail(claims.UserID, req.Token)
		switch {
		case errors.Is(err, repository.ErrLinkInvalid):
			SendErrorResponse(w, http.StatusGone, "This link no longer works", "link-invalid")
		case errors.Is(err, repository.ErrEmailTaken):
			SendErrorResponse(w, http.StatusConflict, "That email belongs to another account", "email-taken")
		case err != nil:
			SendErrorResponse(w, http.StatusInternalServerError, "Could not confirm the email", "confirm-failed")
		default:
			SendResult(w, http.StatusOK, domain.APIResponse[domain.ConfirmEmailResponse]{Success: true,
				Data: domain.ConfirmEmailResponse{Email: email}})
		}
	}
}
