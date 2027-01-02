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

// InitLinkedPCRoutes: «Mi PC» (command-and-control-738).
func InitLinkedPCRoutes(db *gorm.DB, r *chi.Mux, hub *events.Hub) {
	initLinkedPCRoutes(db, r, hub, time.Now)
}

func initLinkedPCRoutes(db *gorm.DB, r *chi.Mux, hub *events.Hub, now func() time.Time) {
	auth := service.NewAuthService(repository.NewAuthRepository(db)).WithHub(hub)
	h := handler.NewLinkedPCHandler(service.NewLinkedPCService(repository.NewLinkedPCRepository(db), auth,
		repository.NewTaskRepository(db), hub).WithClock(now))

	// El teléfono, antes de tener sesión.
	r.Post("/api/v1/auth/pc-link/claim", h.Claim)
	r.Post("/api/v1/auth/pc-link/token", h.Exchange)

	// La máquina, con su acceso: nada más que su conversación.
	r.Route("/api/v1/linked-pc-agent", func(r chi.Router) {
		r.Use(h.Agent)
		r.Get("/me", h.Me)
		r.Post("/sessions", h.Register)
		r.Get("/sessions/{sessionId}/next", h.Next)
		r.Delete("/sessions/{sessionId}", h.Leave)
		r.Post("/sessions/{sessionId}/messages", h.Reply)
		r.Post("/sessions/{sessionId}/messages/{messageId}/take", h.Take)
	})

	// El dueño, en persona.
	r.Route("/api/v1/linked-pc", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware, h.InPerson)
		r.Get("/", h.List)
		r.With(h.FromDesktop).Post("/", h.Connect)
		r.Delete("/{pcId}", h.Disconnect)
		r.Get("/{pcId}/messages", h.Messages)
		r.Post("/{pcId}/messages", h.Post)
		r.Post("/{pcId}/messages/{messageId}/assign", h.Assign)
		r.With(h.FromDesktop).Post("/{pcId}/links", h.CreateLink)
		r.Get("/{pcId}/links/{linkId}", h.LinkStatus)
		r.With(h.FromDesktop).Post("/{pcId}/links/{linkId}/confirm", h.ConfirmLink)
		r.Post("/{pcId}/links/{linkId}/reject", h.RejectLink)
		r.Get("/{pcId}/phones", h.Phones)
		r.Delete("/{pcId}/phones/{linkId}", h.RevokePhone)
	})
}
