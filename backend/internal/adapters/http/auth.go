package http

import (
	"time"

	"github.com/go-chi/chi/v5"
	"github.com/guz-studio/cac/backend/internal/adapters/handler"
	"github.com/guz-studio/cac/backend/internal/adapters/middleware"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
	"gorm.io/gorm"
)

func InitAuthRoutes(db *gorm.DB, r *chi.Mux, hub *events.Hub) {
	initAuthRoutes(db, r, hub, time.Now)
}

// initAuthRoutes: con el reloj de la entrada de la nativa, para que sus
// pruebas caduquen pedidos y códigos sin dormir.
func initAuthRoutes(db *gorm.DB, r *chi.Mux, hub *events.Hub, now func() time.Time) {
	repo := repository.NewAuthRepository(db)
	svc := service.NewAuthService(repo).WithHub(hub)
	desktop := service.NewDesktopSignInService(repository.NewDesktopSignInRepository(db), svc,
		repository.GetEnv("PUBLIC_WEB_URL", "https://cac.guz-studio.dev")).WithClock(now)
	h, d := handler.NewAuthHandlers(svc, desktop)

	// Personal access tokens (read-only programmatic access, e.g. the MCP server).
	tokenSvc := service.NewTokenService(repository.NewTokenRepository(db), repo)
	tokens := handler.NewTokenHandler(tokenSvc)
	middleware.UsePATAuthenticator(tokenSvc.Authenticate)
	// Who is around, for the members table. Throttled inside the repository, so
	// this is one conditional UPDATE every few minutes per person and not one
	// per request.
	middleware.UseSeenRecorder(repo.TouchLastSeen)
	handler.UseSessionCheck(svc.SessionClosed)

	r.Route("/api/v1/auth", func(r chi.Router) {
		r.Post("/login", h.Login)
		r.With(middleware.RefreshMiddleware).Post("/refresh", h.RefreshToken)
		// Con el refresh en la cabecera, como /refresh, pero sin exigir que
		// valga: salir con uno caducado tiene que funcionar igual.
		r.Post("/logout", h.Logout)
		mountDesktopSignIn(r, d)
		r.With(middleware.AuthMiddleware).Get("/me", h.Me)
		r.With(middleware.AuthMiddleware).Post("/url-ticket", h.URLTicket)
		r.With(middleware.AuthMiddleware).Post("/change-password", h.ChangePassword)
		r.With(middleware.AuthMiddleware).Patch("/locale", h.SetLocale)
		r.With(middleware.AuthMiddleware).Patch("/me", h.UpdateMe)
		// Signed-in devices. The handlers refuse personal tokens.
		r.With(middleware.AuthMiddleware).Get("/sessions", h.ListSessions)
		r.With(middleware.AuthMiddleware).Delete("/sessions", h.CloseOtherSessions)
		r.With(middleware.AuthMiddleware).Delete("/sessions/{sessionId}", h.CloseSession)
		// Token management is JWT-only in practice: minting/revoking are non-GET,
		// which the middleware refuses for PATs.
		r.With(middleware.AuthMiddleware).Get("/tokens", tokens.List)
		r.With(middleware.AuthMiddleware).Post("/tokens", tokens.Create)
		r.With(middleware.AuthMiddleware).Patch("/tokens/{id}", tokens.Update)
		r.With(middleware.AuthMiddleware).Delete("/tokens/{id}", tokens.Revoke)
	})
}

// mountDesktopSignIn: entrar en la nativa con el navegador. Sin JWT a
// propósito —quien llama aún no tiene sesión— y sin nada secreto en la ruta:
// el id del pedido y el código viajan en el cuerpo. Ver
// TestTheDesktopSignInRoutesArePublic y TestEverySecretInAPathIsRedacted.
func mountDesktopSignIn(r chi.Router, d *handler.DesktopSignInHandler) {
	r.Post("/desktop/requests", d.Start)
	r.Post("/desktop/inspect", d.Inspect)
	r.Post("/desktop/approve", d.Approve)
	r.Post("/desktop/token", d.Exchange)
}
