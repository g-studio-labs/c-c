package http

import (
	"github.com/go-chi/chi/v5"
	"github.com/guz-studio/cac/backend/internal/adapters/handler"
	"github.com/guz-studio/cac/backend/internal/adapters/middleware"
)

func mountClientAccessRoutes(r chi.Router, h *handler.ClientAccessHandler) {
	r.Route("/api/v1/organizations/{id}/clients", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Get("/", h.List)
		r.Post("/", h.Invite)
		r.Put("/{userId}", h.SetSpaces)
		r.Delete("/{userId}", h.Remove)
	})
	// Una ruta nueva aquí entra además en middleware.clientRoutes, o el portero
	// se la niega a la cuenta de cliente.
	r.Route("/api/v1/client/spaces", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Get("/", h.Spaces)
		r.Get("/{spaceId}/items", h.Items)
		r.Get("/{spaceId}/items/{itemId}", h.Item)
		r.Get("/{spaceId}/items/{itemId}/images/{imageId}", h.Image)
		r.Post("/{spaceId}/items/{itemId}/comments", h.Reply)
	})
}
