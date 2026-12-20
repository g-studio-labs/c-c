package http

import (
	"github.com/go-chi/chi/v5"
	"github.com/guz-studio/cac/backend/internal/adapters/handler"
	"github.com/guz-studio/cac/backend/internal/adapters/middleware"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
	"gorm.io/gorm"
)

func InitOrgSkillRoutes(db *gorm.DB, r *chi.Mux) {
	svc := service.NewOrgSkillService(repository.NewOrgSkillRepository(db))
	h := handler.NewOrgSkillHandler(svc)

	r.Route("/api/v1/orgs/{orgId}/skills", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Get("/", h.List)
		r.Post("/", h.Create)
		r.Get("/{slugOrId}", h.Get)
		r.Put("/{slugOrId}", h.Update)
		r.Delete("/{slugOrId}", h.Delete)
	})
}
