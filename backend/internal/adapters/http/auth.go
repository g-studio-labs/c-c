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
	accounts := newAccountService(db, hub, mailerFactory())
	svc := service.NewAuthService(repo).WithHub(hub).WithEmailChange(accounts.ChangeEmail)
	publicURL := repository.GetEnv("PUBLIC_WEB_URL", "https://cac.guz-studio.dev")
	desktop := service.NewDesktopSignInService(repository.NewDesktopSignInRepository(db), svc, publicURL).WithClock(now)
	passkeys, err := service.NewPasskeyService(repository.NewPasskeyRepository(db), svc, desktop, publicURL)
	if err != nil {
		panic("PUBLIC_WEB_URL cannot hold passkeys: " + err.Error())
	}
	h, d, p := handler.NewAuthHandlers(svc, desktop, passkeys.WithClock(now))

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
		mountPasskeys(r, p)
		r.With(middleware.AuthMiddleware).Get("/me", h.Me)
		r.With(middleware.AuthMiddleware).Post("/url-ticket", h.URLTicket)
		r.With(middleware.AuthMiddleware).Post("/change-password", h.ChangePassword)
		r.With(middleware.AuthMiddleware).Patch("/locale", h.SetLocale)
		r.With(middleware.AuthMiddleware).Patch("/me", h.UpdateMe)
		r.With(middleware.AuthMiddleware).Post("/confirm-email", handler.ConfirmEmail(accounts))
		r.With(middleware.AuthMiddleware).Get("/awaiting", handler.Awaiting(accounts))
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

// mountPasskeys: signing in with a passkey is public, like the password; the
// challenge and the answer travel in the body. Managing them asks for the
// person's own session (the handlers refuse personal tokens).
func mountPasskeys(r chi.Router, p *handler.PasskeyHandler) {
	r.Post("/passkey/options", p.SignInOptions)
	r.Post("/passkey/login", p.SignIn)
	r.Post("/desktop/passkey/options", p.DesktopOptions)
	r.Post("/desktop/passkey/approve", p.ApproveDesktop)
	r.With(middleware.AuthMiddleware).Get("/passkeys", p.List)
	r.With(middleware.AuthMiddleware).Post("/passkeys", p.Add)
	r.With(middleware.AuthMiddleware).Post("/passkeys/options", p.AddOptions)
	r.With(middleware.AuthMiddleware).Post("/passkeys/proof-options", p.ProofOptions)
	r.With(middleware.AuthMiddleware).Patch("/passkeys/{passkeyId}", p.Rename)
	r.With(middleware.AuthMiddleware).Post("/passkeys/{passkeyId}/remove", p.Remove)
}
