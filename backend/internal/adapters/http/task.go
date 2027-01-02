package http

import (
	"context"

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

// InitTaskRoutes mounts the task module. Everything is JWT-authenticated and
// org-scoped through the space that owns each node. `links` enlaza una tarea
// con lo que cita su descripción (Basecamp); nil, nada.
func InitTaskRoutes(db *gorm.DB, r *chi.Mux, hub *events.Hub, calls *service.CallSessionService, links service.DescriptionLinker) {
	taskRepo := repository.NewTaskRepository(db)
	// El buzón se construye antes que nada porque ahora lo comparten cuatro
	// servicios, no dos. Ver el comentario de más abajo, que ya explicaba por
	// qué es uno solo.
	inbox := service.NewNotificationService(repository.NewNotificationRepository(db))
	svc := service.NewTaskService(taskRepo, repository.NewReportRepository(db), repository.NewOrganizationRepository(db), hub).
		WithNotifier(inbox)
	if links != nil {
		svc.WithDescriptionLinker(links)
	}
	// The same channel service the reports screen uses. One row, one set of
	// rules, reachable from wherever the person happens to be.
	channels := service.NewReportProjectService(
		repository.NewReportProjectRepository(db),
		repository.NewOrganizationRepository(db),
	)
	// media-core compresses image attachments internally; store writes/reads
	// directly in S3 so no Dwit image-service credentials are needed.
	media := mediacore.New(repository.GetEnv("MEDIA_CORE_URL", ""))
	// Same private bucket as report screenshots: attachments are streamed back
	// through us because the bucket denies anonymous reads.
	store, err := mediastore.New(
		context.Background(),
		repository.GetEnv("REPORTS_MEDIA_BUCKET", ""),
		repository.GetEnv("REPORTS_MEDIA_REGION", ""),
		repository.GetEnv("REPORTS_MEDIA_ACCESS_KEY_ID", ""),
		repository.GetEnv("REPORTS_MEDIA_SECRET_ACCESS_KEY", ""),
	)
	if err != nil {
		lg.Error("task attachment store init failed: " + err.Error())
	}
	// One notifier for all of them: being mentioned, being written to and being
	// answered are things that happen *to* a person, and they are the ones that
	// have to survive closing the app.
	chat := service.NewChatService(repository.NewChatRepository(db), hub).WithNotifier(inbox)
	dms := service.NewDMService(repository.NewDMRepository(db), hub).WithNotifier(inbox)
	// La voz sale de las mismas envs que consume LiveKit; sin ellas el handler
	// contesta 501 en vez de fingir que hay un SFU.
	voice := service.NewVoiceService(
		repository.GetEnv("LIVEKIT_URL", ""),
		repository.GetEnv("LIVEKIT_API_KEY", ""),
		repository.GetEnv("LIVEKIT_API_SECRET", ""),
	).WithMoves(service.NewCallInviteService(repository.NewCallInviteRepository(db), nil, nil, nil).MovedCallFor).
		WithSessions(calls)
	// Un solo servicio de documentación para las dos rutas: el de abajo sirve el
	// documento, y las tarjetas lo necesitan para `/decision`.
	// Lo fijado en los espacios (command-and-control-670): guardar una página
	// fijada avisa al panel «En vivo».
	pinSvc := service.NewPinService(repository.NewPinRepository(db), hub)
	docSvc := service.NewDocService(repository.NewDocRepository(db)).WithNotifier(inbox).WithPins(pinSvc)
	h := handler.NewTaskHandler(svc, channels, chat, dms, taskRepo, media, store, voice, docSvc)
	// Las metas (command-and-control-606): sus piezas son tareas, así que
	// comparten el servicio y el repositorio de tareas.
	goals := handler.NewGoalHandler(service.NewGoalService(repository.NewGoalRepository(db, taskRepo), svc).WithNotifier(inbox), h)
	sources := handler.NewSpaceSourceHandler(service.NewSpaceSourceService(repository.NewSpaceSourceRepository(db)), taskRepo)
	bcSvc, _ := links.(*service.BasecampService)
	basecampCatchup := service.NewBasecampCatchupService(
		repository.NewBasecampCatchupRepository(db),
		repository.NewBasecampRepository(db),
		repository.NewSpaceSourceRepository(db),
		bcSvc,
	)
	basecampCatchupH := handler.NewBasecampCatchupHandler(basecampCatchup, taskRepo)
	cerebro := newCerebroHandler(db)

	pins := handler.NewPinHandler(pinSvc, taskRepo)
	r.Route("/api/v1/pins", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Get("/", pins.List)
		r.Get("/working-now", pins.WorkingNow)
		r.Post("/", pins.Pin)
		r.Delete("/{id}", pins.Unpin)
	})

	// The navigator: spaces → folders → lists.
	r.Route("/api/v1/task-spaces", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Get("/", h.Tree)
		r.Post("/", h.CreateSpace)
		// Antes que "/{id}": chi casa las rutas literales primero, pero dejarlas
		// juntas evita que alguien mueva una y cree una sala llamada "general".
		r.Post("/general", h.EnsureGeneralSpace)
		r.Patch("/{id}", h.UpdateSpace)
		r.Delete("/{id}", h.DeleteSpace)
		r.Post("/{id}/folders", h.CreateFolder)
		r.Post("/{id}/lists", h.CreateList)
		r.Post("/{id}/move", h.MoveSpace)
		r.Post("/{id}/sort", h.SortSpace)
		// La siguiente pieza lista de cualquier meta activa del espacio.
		r.Post("/{id}/claim-next", goals.ClaimNextInSpace)
		// Las fuentes del espacio: lo de fuera que hay que traer y su registro
		// de reglas (command-and-control-354).
		r.Get("/{id}/sources", sources.List)
		r.Put("/{id}/sources", sources.Replace)
		r.Post("/{id}/sources/{sourceId}/synced", sources.Synced)
		r.Put("/{id}/sources/{sourceId}/secret", cerebro.SetSecret)
		r.Get("/{id}/basecamp/catchup", basecampCatchupH.Get)
		r.Post("/{id}/basecamp/catchup", basecampCatchupH.Refresh)
		// The channel into this space: the credential work arrives with, and the
		// rules it arrives under.
		r.Get("/{id}/channel", h.GetChannel)
		r.Post("/{id}/channel", h.CreateChannel)
		r.Patch("/{id}/channel", h.UpdateChannel)
		r.Post("/{id}/channel/rotate-key", h.RotateChannelKey)
		// The space's channel of conversation. Internal by construction — see
		// domain/chat.go for why the table has no visibility column.
		r.Get("/{id}/chat", h.ListChat)
		r.Post("/{id}/chat", h.PostChat)
		r.Patch("/{id}/chat/{messageId}", h.EditChat)
		r.Delete("/{id}/chat/{messageId}", h.WithdrawChat)
		r.Post("/{id}/chat/{messageId}/reactions", h.ReactChat)
		r.Get("/{id}/chat/agents", h.ChatAgents)
		r.Put("/{id}/chat/agents", h.SetChatAgents)
		r.Post("/{id}/chat/read", h.MarkChatRead)
		r.Post("/{id}/chat/follow", h.FollowChannel)
		r.Delete("/{id}/chat/follow", h.UnfollowChannel)
		r.Post("/{id}/chat/attachments", h.UploadChatAttachment)
		// Las pestañas del canal: lo que se enseñó y lo que se enlazó. Se sacan
		// de los propios mensajes al leer, sin tabla que las guarde — ver
		// `repository/chat.go`.
		r.Get("/{id}/chat/media", h.ChatMedia)
		r.Get("/{id}/chat/links", h.ChatLinks)
		// La entrada a la sala de voz de este espacio. Mismo guard que el chat.
		r.Post("/{id}/voice/token", h.VoiceToken)
		r.Post("/{id}/voice/ring", h.VoiceRing)
		r.Delete("/{id}/voice/ring/{userId}", h.VoiceRingCancel)
		r.Post("/{id}/voice/ring/{userId}/decline", h.VoiceRingDecline)
	})

	r.Route("/api/v1/task-folders", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Patch("/{id}", h.UpdateFolder)
		r.Delete("/{id}", h.DeleteFolder)
		r.Post("/{id}/move", h.MoveFolder)
		r.Post("/{id}/duplicate", h.DuplicateFolder)
		r.Post("/{id}/sort", h.SortFolder)
		r.Post("/{id}/move-to-space", h.MoveFolderToSpace)
	})

	r.Route("/api/v1/task-lists", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Patch("/{id}", h.UpdateList)
		r.Delete("/{id}", h.DeleteList)
		r.Post("/{id}/move", h.MoveList)
		r.Post("/{id}/move-to-space", h.MoveListToSpace)
		r.Get("/{id}/board", h.Board)
		r.Get("/{id}/statuses", h.Statuses)
		r.Post("/{id}/statuses", h.CreateStatus)
		r.Post("/{id}/tasks", h.CreateTask)
		// A list can carry its own binding, so it can configure it too.
		r.Get("/{id}/channel", h.GetListChannel)
		r.Patch("/{id}/channel", h.UpdateListChannel)
		r.Post("/{id}/channel/rotate-key", h.RotateListChannelKey)
	})

	// Every channel with unread lines, in one call — the navigator asks on every
	// load, and one request per space would be one request per space.
	r.With(middleware.AuthMiddleware).Get("/api/v1/chat/unread", h.ChatUnread)
	r.With(middleware.AuthMiddleware).Get("/api/v1/chat/latest", h.ChatLatest)

	// Quién está en cada canal de voz. Una llamada para todos los espacios: la
	// lista de canales los pinta a la vez y una petición por canal sería una
	// petición por canal.
	r.With(middleware.AuthMiddleware).Get("/api/v1/chat/voice-presence", h.VoicePresence)
	r.With(middleware.AuthMiddleware).Get("/api/v1/chat/following", h.FollowedChannels)

	// Direct messages. Their own space in the API for the same reason they have
	// their own tables: nothing about a private conversation should be reachable
	// by asking about a space.
	r.Route("/api/v1/dm", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Get("/", h.ListDMConversations)
		// Opening is a POST because it may create the thread — but it is
		// idempotent: naming the same person again returns the same row.
		r.Post("/open", h.OpenDM)
		r.Get("/{id}/messages", h.ListDMMessages)
		r.Post("/{id}/messages", h.PostDM)
		r.Patch("/{id}/messages/{messageId}", h.EditDM)
		r.Delete("/{id}/messages/{messageId}", h.WithdrawDM)
		r.Post("/{id}/messages/{messageId}/reactions", h.ReactDM)
		r.Post("/{id}/read", h.MarkDMRead)
		r.Post("/{id}/attachments", h.UploadDMAttachment)
		// Private groups. None of these is on the token allowlist: who reads a
		// conversation is decided by a person.
		r.Post("/groups", h.CreateDMGroup)
		r.Patch("/{id}", h.RenameDMGroup)
		r.Get("/{id}/members", h.DMGroupMembers)
		r.Post("/{id}/members", h.AddDMGroupMembers)
		r.Delete("/{id}/members/{userId}", h.RemoveDMGroupMember)
		r.Post("/{id}/leave", h.LeaveDMGroup)
	})

	r.Route("/api/v1/task-statuses", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Patch("/{id}", h.UpdateStatus)
		r.Post("/{id}/move", h.MoveStatus)
		r.Delete("/{id}", h.DeleteStatus) // ?moveTo=<statusId> absorbs its tasks
	})

	r.Route("/api/v1/tasks", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		// Across every list, unlike the board. The dashboard's pending list.
		r.Get("/", h.ListOpen)
		// Por su referencia (`proteus-12`). Antes que `/{id}`: el tramo fijo gana.
		r.Get("/by-ref/{ref}", h.GetTaskByRef)
		// Por una URL de Basecamp o GitHub que la tarea es o cita (?url=).
		r.Get("/by-url", h.GetTaskByURL)
		r.Get("/{id}", h.GetTask)
		r.Get("/{id}/sources", h.TaskSources)
		// Typed links to pages and sections (command-and-control-764).
		r.Put("/{id}/links", h.SetTaskLink)
		r.Delete("/{id}/links/{linkId}", h.DeleteTaskLink)
		r.Post("/{id}/links/{linkId}/review", h.ReviewTaskLink)
		// Lo de GitHub enlazado a la tarea, para que el panel se refresque solo
		// con el evento `task:git` sin volver a pedir el detalle entero.
		r.Get("/{id}/git", h.TaskGit)
		r.Patch("/{id}", h.UpdateTask)
		r.Delete("/{id}", h.DeleteTask)
		r.Post("/{id}/move", h.MoveTask)
		r.Post("/{id}/claim", h.ClaimTask)
		r.Post("/{id}/release", h.ReleaseTask)
		r.Post("/{id}/watch", h.Watch)
		r.Delete("/{id}/watch", h.Unwatch)
		r.Post("/{id}/comments", h.AddComment)
		r.Patch("/{id}/comments/{commentId}", h.EditComment)
		r.Delete("/{id}/comments/{commentId}", h.DeleteComment)
		r.Post("/{id}/attachments", h.UploadAttachment)
		r.Delete("/{id}/attachments/{attachmentId}", h.DeleteAttachment)
	})

	r.With(middleware.AuthMiddleware).Get("/api/v1/organizations/{id}/agents", h.OrgAgents)

	r.Route("/api/v1/goals", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Get("/", goals.List) // ?space=
		r.Post("/", goals.Create)
		r.Get("/{id}", goals.Get)
		r.Patch("/{id}", goals.Update)
		r.Post("/{id}/status", goals.SetStatus)
		r.Post("/{id}/pieces", goals.AddPieces)
		r.Patch("/{id}/pieces/{piece}", goals.SetAcceptanceTest)
		r.Post("/{id}/entries", goals.AddEntry)
		r.Post("/{id}/claim-next", goals.ClaimNext)
	})

	// Outside the JWT group: a webview <img> can't send an Authorization header,
	// so this one authorizes from `?token=` as well. Same pattern as the report
	// image proxy.
	r.Get("/api/v1/tasks/{id}/attachments/{attachmentId}/raw", h.RawAttachment)
	r.Get("/api/v1/tasks/{id}/attachments/{attachmentId}/zip", h.ZipAttachment)
	r.Get("/api/v1/tasks/{id}/attachments/{attachmentId}/zip/entry", h.ZipAttachmentEntry)
	r.Get("/api/v1/task-spaces/{id}/chat/attachments/{attachmentId}/raw", h.RawChatAttachment)
	r.Get("/api/v1/task-spaces/{id}/chat/attachments/{attachmentId}/zip", h.ZipChatAttachment)
	r.Get("/api/v1/task-spaces/{id}/chat/attachments/{attachmentId}/zip/entry", h.ZipChatAttachmentEntry)
	// Los de un directo: sólo las dos personas de la conversación (ver
	// DMService.Attachment).
	r.Get("/api/v1/dm/{id}/attachments/{attachmentId}/raw", h.RawDMAttachment)
	r.Get("/api/v1/dm/{id}/attachments/{attachmentId}/zip", h.ZipDMAttachment)
	r.Get("/api/v1/dm/{id}/attachments/{attachmentId}/zip/entry", h.ZipDMAttachmentEntry)

	// El mapa de contexto de un espacio para un agente: árbol, índices de su
	// documentación, decisiones, docs del repo y lo que está en curso, sin
	// cuerpos. Ver domain/context.go.
	// El brief de la mañana (command-and-control-601): su armador corre en
	// cada réplica, y la base deja uno por persona y día.
	briefs := service.NewBriefService(repository.NewBriefRepository(db), service.Journal()).
		WithBeforeTick(basecampCatchup.MorningTick)
	briefs.StartBriefs()
	briefH := handler.NewBriefHandler(briefs)
	r.With(middleware.AuthMiddleware).Get("/api/v1/me/brief", briefH.Get)
	r.With(middleware.AuthMiddleware).Post("/api/v1/me/brief/seen", briefH.Seen)
	ctxH := handler.NewContextHandler(service.NewContextService(db)).WithBriefs(briefs)
	r.With(middleware.AuthMiddleware).Get("/api/v1/context", ctxH.Get)

	// Docs: one markdown overview per space/folder/list, sharing the task
	// module's image-service client and media store.
	docH := handler.NewDocHandler(docSvc, media, store)
	// El registro de lo que mordió: cuelga de un nodo y se encuentra por
	// servidor y por área. Ver domain/incident.go.
	incH := handler.NewIncidentHandler(
		service.NewIncidentService(repository.NewIncidentRepository(db), repository.NewDocRepository(db)),
		docSvc, service.NewServerService(repository.NewServerRepository(db)))
	r.Route("/api/v1/incidents", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Get("/", incH.List)
		r.Get("/{id}", incH.Get)
		r.Post("/{id}/additions", incH.Add)
		r.Patch("/{id}", incH.SetStatus)
	})
	// Compartir una página con quien no tiene cuenta (ver domain/doc_share.go).
	shareH := handler.WithDocShareImages(handler.NewDocShareHandler(
		service.NewDocShareService(repository.NewDocShareRepository(db), repository.NewDocRepository(db)).
			WithEvents(hub, inbox),
		docSvc, store), media)
	r.Route("/api/v1/docs", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Get("/", docH.Index) // ?orgId= — which nodes have a document
		// Una decisión por su id (la búsqueda y el mapa la dan). Antes que
		// `/{kind}/{ownerId}`: chi prefiere el tramo fijo, y «decisions» no es
		// una clase de nodo.
		r.Get("/decisions/{id}", docH.GetDecision)
		// A qué se aplica una decisión: enlazar y quitar (#91), y buscar las
		// secciones que se pueden enlazar.
		r.Post("/decisions/{id}/links", docH.LinkDecision)
		r.Delete("/decisions/{id}/links/{linkId}", docH.UnlinkDecision)
		r.Get("/sections", docH.Sections) // ?orgId=&q=
		r.Get("/pages", docH.Pages)       // ?orgId=&q=&ids=
		r.Get("/{kind}/{ownerId}", docH.Get)
		// El guardado entero se queda: una app de una versión anterior lo sigue
		// usando, y escribe en la pestaña que le corresponde.
		r.Put("/{kind}/{ownerId}", docH.Save)
		r.Put("/{kind}/{ownerId}/tabs/{tab}", docH.SaveTab)
		r.Post("/{kind}/{ownerId}/tabs/{tab}/append", docH.AppendTab)
		r.Patch("/{kind}/{ownerId}", docH.Patch)
		r.Post("/{kind}/{ownerId}/decisions", docH.AddDecision)
		// Apuntar lo que mordió en el nodo (domain.Incident).
		r.Post("/{kind}/{ownerId}/incidents", incH.Record)
		// Pedir que alguien lo revise, sin firmarlo (#92).
		r.Post("/{kind}/{ownerId}/review-request", docH.RequestReview)
		r.Post("/{kind}/{ownerId}/changes-request", docH.RequestChanges)
		r.Get("/{kind}/{ownerId}/versions", docH.Versions)
		r.Post("/{kind}/{ownerId}/versions/{versionId}/restore", docH.Restore)
		// Las páginas que cuelgan de la portada (ver domain/doc_page.go).
		r.Get("/{kind}/{ownerId}/pages", docH.PageTree) // ?trashed=1, la papelera
		r.Post("/{kind}/{ownerId}/pages", docH.CreatePage)
		r.Get("/{kind}/{ownerId}/pages/{pageId}", docH.GetPage)
		r.Get("/{kind}/{ownerId}/pages/{pageId}/coverage", docH.Coverage)
		r.Get("/{kind}/{ownerId}/tabs/{tab}/coverage", docH.Coverage)
		r.Put("/{kind}/{ownerId}/pages/{pageId}", docH.SavePage)
		r.Delete("/{kind}/{ownerId}/pages/{pageId}", docH.TrashPage)
		r.Post("/{kind}/{ownerId}/pages/{pageId}/append", docH.AppendPage)
		r.Post("/{kind}/{ownerId}/pages/{pageId}/move", docH.MovePage)
		r.Post("/{kind}/{ownerId}/pages/{pageId}/restore", docH.RestorePage)
		r.Get("/{kind}/{ownerId}/pages/{pageId}/versions", docH.PageVersions)
		r.Post("/{kind}/{ownerId}/pages/{pageId}/versions/{versionId}/restore", docH.RestorePageVersion)
		mountDocShareMemberRoutes(r, shareH)
		r.Post("/{id}/attachments", docH.UploadAttachment)
		r.Delete("/{id}/attachments/{attachmentId}", docH.DeleteAttachment)
	})
	// Outside the JWT group: an <img> can't send the Authorization header.
	r.Get("/api/v1/docs/{id}/attachments/{attachmentId}/raw", docH.RawAttachment)
	r.Get("/api/v1/docs/{id}/attachments/{attachmentId}/zip", docH.ZipAttachment)
	r.Get("/api/v1/docs/{id}/attachments/{attachmentId}/zip/entry", docH.ZipAttachmentEntry)
	mountDocShareRoutes(r, shareH)
	requestSvc := service.NewRequestService(
		repository.NewRequestRepository(db), taskRepo, repository.NewDocRepository(db), hub, inbox)
	mountRequestRoutes(r, handler.NewRequestHandler(requestSvc))
	mountAuthorityRoutes(r, handler.NewAuthorityHandler(requestSvc))
	startRequestRelay(requestSvc)

	r.Route("/api/v1/task-tags", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Get("/", h.ListTags)
		r.Post("/", h.CreateTag)
		r.Patch("/{id}", h.UpdateTag)
	})

	// Notes: a separate, personally-owned module (see note.go's package doc).
	// Mounted here, not given its own InitRoutes call, so it reuses the
	// image-service client and media store already built above instead of
	// constructing a third copy of both from the same env vars.
	InitNoteRoutes(db, r, media, store)
}
