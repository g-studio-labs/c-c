package http

import (
	"context"
	"fmt"
	"os/signal"
	"syscall"
	"time"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/adapters/handler"
	"github.com/guz-studio/cac/backend/internal/adapters/middleware"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// mountAuthorityRoutes: el mapa de autoridad y el registro de acciones
// (command-and-control-605, ver domain/authority.go).
func mountAuthorityRoutes(r chi.Router, h *handler.AuthorityHandler) {
	r.Route("/api/v1/authority", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Get("/classify", h.Classify)
		r.Get("/mode", h.Mode)
		r.Get("/rules", h.Rules)
		r.Post("/rules", h.WriteRule)
	})
	r.Route("/api/v1/actions", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Get("/", h.ListActions)
		r.Post("/", h.RecordAction)
	})
}

// requestRelayTick: cada cuánto se mira si un pedido de clase 3 tiene que
// pasar al siguiente dueño. Los plazos son de horas: un minuto sobra.
const requestRelayTick = time.Minute

// startRequestRelay: el relevo, en segundo plano. Sólo mueve pedidos de las
// organizaciones en `enforce`; sin ninguna, cada vuelta es una consulta vacía.
func startRequestRelay(svc *service.RequestService) {
	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGINT, syscall.SIGTERM)
	go func() {
		defer stop()
		tick := time.NewTicker(requestRelayTick)
		defer tick.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case now := <-tick.C:
				if n, err := svc.Reroute(now.UTC()); err != nil {
					lg.Warn("requests: relay of owner questions: " + err.Error())
				} else if n > 0 {
					lg.Info(fmt.Sprintf("requests: %d owner questions moved to the next owner", n))
				}
			}
		}
	}()
}
