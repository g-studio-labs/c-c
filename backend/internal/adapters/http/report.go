package http

import (
	"context"
	"time"

	"github.com/go-chi/chi/v5"
	"github.com/guz-studio/cac/backend/internal/adapters/handler"
	"github.com/guz-studio/cac/backend/internal/adapters/mediacore"
	"github.com/guz-studio/cac/backend/internal/adapters/mediastore"
	"github.com/guz-studio/cac/backend/internal/adapters/middleware"
	"github.com/guz-studio/cac/backend/internal/core/events"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
	"gorm.io/gorm"
)

func InitReportRoutes(db *gorm.DB, r *chi.Mux, hub *events.Hub) {
	projectRepo := repository.NewReportProjectRepository(db)
	reportRepo := repository.NewReportRepository(db)
	orgRepo := repository.NewOrganizationRepository(db)
	authRepo := repository.NewAuthRepository(db)

	mediaClient := mediacore.New(repository.GetEnv("MEDIA_CORE_URL", ""))
	if mediaClient.Enabled() {
		lg.Info("media-core compression enabled")
	} else {
		lg.Info("MEDIA_CORE_URL not set — report images will upload without compression")
	}

	store, err := mediastore.New(
		context.Background(),
		repository.GetEnv("REPORTS_MEDIA_BUCKET", ""),
		repository.GetEnv("REPORTS_MEDIA_REGION", ""),
		repository.GetEnv("REPORTS_MEDIA_ACCESS_KEY_ID", ""),
		repository.GetEnv("REPORTS_MEDIA_SECRET_ACCESS_KEY", ""),
	)
	if err != nil {
		lg.Error("mediastore init failed: " + err.Error())
	} else if store.Enabled() {
		lg.Info("report image proxy enabled")
	} else {
		lg.Warn("REPORTS_MEDIA_BUCKET not set — report image proxy disabled")
	}

	if repository.TelemetryEncryptionEnabled() {
		lg.Info("telemetry encryption enabled (REPORTS_KEK set)")
	} else {
		lg.Warn("REPORTS_KEK not set — report telemetry will not be stored")
	}

	telemetryRepo := repository.NewTelemetryRepository(db)
	telemetrySvc := service.NewTelemetryService(telemetryRepo, projectRepo)
	// Los dispositivos que sólo tienen lotes de antes de telemetry_devices.
	// Una vez; las siguientes no encuentran ninguno.
	go func() {
		if n, err := telemetrySvc.BackfillDevices(); err != nil {
			lg.Error("telemetry devices backfill failed: " + err.Error())
		} else if n > 0 {
			lg.Info("backfilled telemetry devices")
		}
	}()

	// Hourly purge of expired telemetry: report-attached blobs (decision 4/7) and
	// the passive events store (both past their TTL).
	go func() {
		ticker := time.NewTicker(1 * time.Hour)
		defer ticker.Stop()
		for range ticker.C {
			if n, err := reportRepo.PurgeExpiredTelemetry(); err != nil {
				lg.Error("telemetry purge failed: " + err.Error())
			} else if n > 0 {
				lg.Info("purged expired telemetry blobs")
			}
			if n, err := telemetrySvc.Purge(time.Now()); err != nil {
				lg.Error("telemetry events purge failed: " + err.Error())
			} else if n > 0 {
				lg.Info("purged expired telemetry events")
			}
		}
	}()

	// El vigilante de la telemetría, cada cinco minutos. Avisa una vez al
	// abrirse un incidente y otra al cerrarse (ver telemetry_watch.go).
	watcher := service.NewTelemetryWatcher(telemetryRepo, projectRepo, orgRepo,
		service.NewNotificationService(repository.NewNotificationRepository(db)), hub)
	go func() {
		ticker := time.NewTicker(5 * time.Minute)
		defer ticker.Stop()
		for range ticker.C {
			if err := watcher.Tick(time.Now()); err != nil {
				lg.Error("telemetry watcher failed: " + err.Error())
			}
		}
	}()

	projectSvc := service.NewReportProjectService(projectRepo, orgRepo)
	// Con buzón: lo que escribe un cliente es justo lo que hay que poder leer
	// más tarde, y el aviso en vivo sólo lo oye quien tenga la app abierta.
	reportSvc := service.NewReportService(reportRepo, orgRepo, authRepo, mediaClient, store, hub).
		WithNotifier(service.NewNotificationService(repository.NewNotificationRepository(db)))

	mountClientAccessRoutes(r, handler.NewClientAccessHandler(service.NewClientAccessService(
		repository.NewClientAccessRepository(db), reportRepo, orgRepo, newAccountService(db, hub, MailerFromEnv()), reportSvc, hub), store))

	projects := handler.NewReportProjectHandler(projectSvc)
	ingest := handler.NewIngestHandler(projectRepo, reportSvc, telemetrySvc)
	admin := handler.NewReportAdminHandler(reportSvc)
	telemetryAdmin := handler.NewTelemetryAdminHandler(telemetrySvc)
	imageProxy := handler.NewImageProxyHandler(reportRepo, store)
	// Con el registrador de presencia: ver el comentario en el handler — esta
	// ruta no pasa por el middleware que lo hace en todas las demás.
	eventsH := handler.NewEventsHandler(hub, repository.NewAuthRepository(db).TouchLastSeen,
		service.NewEventJournal(repository.NewUserEventRepository(db), hub))

	// Admin API — JWT, org-scoped.
	r.Route("/api/v1/report-projects", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Get("/", projects.List)
		r.Post("/", projects.Create)
		r.Patch("/{id}", projects.Update)
		r.Delete("/{id}", projects.Delete)
		r.Post("/{id}/rotate-key", projects.RotateKey)
	})

	// Triage console API — JWT, org-scoped (non-members get 404, anti-IDOR).
	r.Route("/api/v1/reports", func(r chi.Router) {
		// Either a person, or the project's own ingest key. Scoped to this group
		// on purpose: a tenant's key must not become a way into tasks or notes.
		r.Use(middleware.ReportKeyOrAuth(projectRepo.FindActiveByIngestKey))
		r.Get("/", admin.List)
		r.Get("/transitions", admin.Transitions)
		r.Get("/taxonomy", admin.Taxonomy)
		r.Get("/{id}", admin.Get)
		r.Patch("/{id}", admin.Update)
		r.Post("/{id}/comments", admin.AddComment)
		r.Patch("/{id}/comments/{commentId}", admin.EditComment)
		r.Delete("/{id}/comments/{commentId}", admin.DeleteComment)
		r.Post("/{id}/images", admin.AttachImages)
		r.Delete("/{id}/images/{imageId}", admin.DetachImage)
	})

	// Image proxy — its own dual auth (signed URL OR JWT), so it lives OUTSIDE
	// the JWT-only group: the webview's <img> can't send an Authorization header.
	r.Get("/api/v1/reports/{id}/images/{imageId}", imageProxy.Serve)

	// SSE notifications — org-scoped. Auth by ?token= (EventSource can't set
	// headers), so it lives outside the JWT-only group.
	r.Get("/api/v1/events", eventsH.Stream)
	// Lo que el diario guarda de quien pregunta, desde un cursor
	// (command-and-control-558). Éste sí por la cabecera, como toda la API.
	r.With(middleware.AuthMiddleware).Get("/api/v1/events/backlog", eventsH.Backlog)

	// Diagnostics (passive telemetry) — JWT, org-scoped. Separate lane from the
	// reports inbox; NOT streamed over SSE (volume).
	r.Route("/api/v1/telemetry", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Get("/devices", telemetryAdmin.ListDevices)
		r.Get("/devices/{projectId}/{deviceId}", telemetryAdmin.Device)
		r.Get("/timeline", telemetryAdmin.Timeline)
	})

	// Public ingest — auth by X-Ingest-Key, per-project CORS/rate limit. No JWT.
	r.Post("/ingest/v1/reports", ingest.CreateReport)
	r.Options("/ingest/v1/reports", ingest.Preflight)

	// Passive telemetry ingest (native apps) — X-Ingest-Key + rate limit, NO
	// Origin guard. Batches of breadcrumbs + device context.
	r.Post("/ingest/v1/events", ingest.CreateEvent)
	r.Options("/ingest/v1/events", ingest.Preflight)

	// Reporter follow-up — auth by the per-report token (?token=). No JWT/email.
	r.Post("/ingest/v1/reports/unread", ingest.UnreadCounts) // batch unread badge
	r.Options("/ingest/v1/reports/unread", ingest.Preflight)
	r.Get("/ingest/v1/reports/{id}", ingest.ReporterView)
	r.Post("/ingest/v1/reports/{id}/comments", ingest.ReporterComment)
	r.Options("/ingest/v1/reports/{id}/comments", ingest.Preflight)
}
