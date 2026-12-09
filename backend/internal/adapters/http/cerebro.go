package http

import (
	"github.com/go-chi/chi/v5"
	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/adapters/handler"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

func newCerebroHandler(db *gorm.DB) *handler.CerebroHandler {
	return handler.NewCerebroHandler(
		service.NewCerebroNoticeService(repository.NewCerebroRepository(db), service.Journal()),
		repository.NewTaskRepository(db))
}

// InitCerebroRoutes mounts the webhook of the knowledge base, outside the JWT:
// what proves the sender is the signature, not the path.
func InitCerebroRoutes(db *gorm.DB, r *chi.Mux) {
	r.Post("/webhooks/cerebro/{sourceId}", newCerebroHandler(db).Webhook)
}
