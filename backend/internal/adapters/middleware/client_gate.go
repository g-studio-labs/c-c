package middleware

import (
	"net/http"
	"regexp"
	"slices"
	"strings"

	"github.com/guz-studio/cac/backend/internal/adapters/handler"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// El portero de las cuentas de cliente (command-and-control-769).
//
// Es el único sitio donde vive la regla: corre antes que cualquier ruta y a una
// cuenta restringida sólo le deja pasar lo de clientRoutes. Lo que se registre
// mañana queda negado sin que nadie haga nada.

// clientRoutes: todo lo que una cuenta de cliente alcanza. Cada entrada es una
// ruta, no un prefijo.
var clientRoutes = []struct {
	method string
	path   *regexp.Regexp
}{
	{http.MethodGet, regexp.MustCompile(`^/health$`)},
	// Su propia sesión y su propia cuenta.
	{http.MethodPost, regexp.MustCompile(`^/api/v1/auth/(login|refresh|logout)$`)},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/auth/desktop/(requests|inspect|approve|token)$`)},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/auth/passkey/(options|login)$`)},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/auth/desktop/passkey/(options|approve)$`)},
	{http.MethodGet, regexp.MustCompile(`^/api/v1/auth/passkeys$`)},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/auth/passkeys(/(options|proof-options))?$`)},
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/auth/passkeys/[^/]+$`)},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/auth/passkeys/[^/]+/remove$`)},
	{http.MethodGet, regexp.MustCompile(`^/api/v1/auth/(me|awaiting)$`)},
	{http.MethodPatch, regexp.MustCompile(`^/api/v1/auth/(me|locale)$`)},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/auth/change-password$`)},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/auth/confirm-email$`)},
	{http.MethodGet, regexp.MustCompile(`^/api/v1/auth/sessions$`)},
	{http.MethodDelete, regexp.MustCompile(`^/api/v1/auth/sessions(/[^/]+)?$`)},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/public/account/(inspect|welcome|forgot|reset)$`)},
	// Una invitación a ser miembro es de quien la recibe.
	{http.MethodGet, regexp.MustCompile(`^/api/v1/invitations/?$`)},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/invitations/[^/]+/(accept|decline)$`)},
	// Lo suyo como cliente.
	{http.MethodGet, regexp.MustCompile(`^/api/v1/client/spaces/?$`)},
	{http.MethodGet, regexp.MustCompile(`^/api/v1/client/spaces/[^/]+/items$`)},
	{http.MethodGet, regexp.MustCompile(`^/api/v1/client/spaces/[^/]+/items/[^/]+$`)},
	{http.MethodGet, regexp.MustCompile(`^/api/v1/client/spaces/[^/]+/items/[^/]+/images/[^/]+$`)},
	{http.MethodPost, regexp.MustCompile(`^/api/v1/client/spaces/[^/]+/items/[^/]+/comments$`)},
}

// ClientMayReach: si una cuenta de cliente alcanza esa ruta.
func ClientMayReach(method, path string) bool {
	for _, e := range clientRoutes {
		if e.method == method && e.path.MatchString(path) {
			return true
		}
	}
	return false
}

// requestAccounts: las cuentas que la petición acredita, venga la credencial
// en la cabecera o en `?token=` (eventos y adjuntos autentican fuera de
// AuthMiddleware). Lo que no es de una persona —llave de canal, firma, token
// de agente— no sale aquí.
func requestAccounts(r *http.Request) []*domain.ClaimsJWT {
	var out []*domain.ClaimsJWT
	add := func(c *domain.ClaimsJWT, err error) {
		if err == nil && c != nil && c.UserID != "" {
			out = append(out, c)
		}
	}
	if tok, ok := strings.CutPrefix(r.Header.Get("Authorization"), bearerPrefix); ok {
		if strings.HasPrefix(tok, repository.PATPrefix) {
			if patAuth != nil {
				add(patAuth(tok))
			}
		} else {
			add(repository.ValidateAccessToken(tok))
		}
	}
	if tok := r.URL.Query().Get("token"); tok != "" {
		add(repository.ValidateAccessToken(tok))
		for _, scope := range []string{repository.URLScopeMedia, repository.URLScopeEvents} {
			add(repository.ValidateURLTicket(tok, scope))
		}
	}
	return out
}

// ClientGate niega a una cuenta de cliente todo lo que no esté en clientRoutes.
// Y da por caducada la sesión que aún se dice miembro de una organización que
// la cuenta dejó para ser cliente (`left`): al renovarla sale sin ella.
func ClientGate(restricted func(userID string) (bool, error), left func(userID string) ([]string, error)) func(http.Handler) http.Handler {
	return func(next http.Handler) http.Handler {
		return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			if r.Method == http.MethodOptions || ClientMayReach(r.Method, r.URL.Path) {
				next.ServeHTTP(w, r)
				return
			}
			for _, c := range requestAccounts(r) {
				if c.Superadmin {
					continue
				}
				no, err := restricted(c.UserID)
				if err != nil {
					handler.SendErrorResponse(w, http.StatusInternalServerError, "Could not check access", "access-check-failed")
					return
				}
				if no {
					handler.SendErrorResponse(w, http.StatusForbidden, "Not available to client accounts", "client-account")
					return
				}
				if len(c.Orgs) == 0 {
					continue
				}
				gone, err := left(c.UserID)
				if err != nil {
					handler.SendErrorResponse(w, http.StatusInternalServerError, "Could not check access", "access-check-failed")
					return
				}
				if slices.ContainsFunc(c.Orgs, func(o domain.OrgMembershipClaim) bool { return slices.Contains(gone, o.OrgID) }) {
					handler.SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "expired-token")
					return
				}
			}
			next.ServeHTTP(w, r)
		})
	}
}
