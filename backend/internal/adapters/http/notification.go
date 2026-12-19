package http

import (
	"github.com/go-chi/chi/v5"
	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/adapters/embedder"
	"github.com/guz-studio/cac/backend/internal/adapters/handler"
	"github.com/guz-studio/cac/backend/internal/adapters/middleware"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// InitNotificationRoutes mounts the inbox.
//
// No id anywhere in these paths: every one of them answers for whoever is
// holding the token, because an inbox is not a thing you can ask about on
// somebody else's behalf.
func InitNotificationRoutes(db *gorm.DB, r *chi.Mux, hub *events.Hub, push *service.PushService) {
	inbox := service.NewNotificationService(repository.NewNotificationRepository(db))
	h := handler.NewNotificationHandler(inbox)
	orgs := repository.NewOrganizationRepository(db)
	self := handler.NewSelfNoticeHandler(service.NewSelfNoticeService(hub, inbox, func(id string) string {
		if o, err := orgs.FindByID(id); err == nil {
			return o.Name
		}
		return ""
	}))
	searchSvc := service.NewSearchService(repository.NewSearchRepository(db))
	// A nil *Client must not become a non-nil interface.
	if c := embedder.FromEnv(); c != nil {
		searchSvc.WithSemantic(service.SemanticSearchFromEnv(c))
	}
	search := handler.NewSearchHandler(searchSvc)
	// Qué herramientas usan los agentes y si lo que les enseñan los hooks se
	// abre (command-and-control-347).
	usage := repository.NewAgentUsageRepository(db)
	middleware.UseAgentCallRecorder(func(userID, tool, callID, target string, meta domain.AgentCallMeta) {
		_ = usage.RecordCall(userID, tool, callID, target, meta)
	})
	agents := handler.NewAgentUsageHandler(usage)
	r.Route("/api/v1/agents", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Post("/shown", agents.Shown)
		r.Get("/usage", agents.Usage)
	})

	// Lo relacionado con cualquier cosa (command-and-control-348).
	graph := handler.NewGraphHandler(service.NewGraphService(repository.NewGraphRepository(db), repository.NewTaskRepository(db)).
		WithRules(repository.NewSpaceSourceRepository(db)))
	r.Route("/api/v1/graph", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Get("/{kind}/{id}", graph.Related)
		r.Get("/{kind}/{id}/similar", graph.Similar)
	})

	r.Route("/api/v1/search", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Get("/", search.Search)
		r.Get("/misses", search.Misses)
		r.Get("/map-proposals", search.MapProposals)
	})

	r.Route("/api/v1/notifications", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Get("/", h.Feed)
		r.Post("/read", h.MarkRead)
		r.Post("/read-all", h.MarkAllRead)
		r.Get("/preferences", h.Prefs)
		r.Patch("/preferences", h.SavePrefs)
		// Un agente avisa a la persona de su token, y sólo a ella (#153).
		r.Post("/self", self.Send)
		// Este dispositivo, a la campana (W2). Ver domain/push.go.
		ph := handler.NewPushHandler(push)
		r.Get("/push/key", ph.Key)
		r.Post("/push/subscriptions", ph.Subscribe)
		r.Delete("/push/subscriptions", ph.Unsubscribe)
	})
}
