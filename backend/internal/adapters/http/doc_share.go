package http

import (
	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/adapters/handler"
	"github.com/guz-studio/cac/backend/internal/adapters/middleware"
)

// mountDocShareMemberRoutes: las de miembro, dentro del grupo de
// `/api/v1/docs` (con su JWT), junto a las páginas.
func mountDocShareMemberRoutes(r chi.Router, h handler.DocShareHandler) {
	r.Post("/{kind}/{ownerId}/pages/{pageId}/shares", h.Create)
	r.Get("/{kind}/{ownerId}/pages/{pageId}/shares", h.List)
	// Lo que contestan a una página compartida (command-and-control-577, P4).
	r.Get("/{kind}/{ownerId}/pages/{pageId}/points", h.Points)
	r.Get("/{kind}/{ownerId}/pages/{pageId}/points/wait", h.WaitPoints)
	r.Post("/{kind}/{ownerId}/pages/{pageId}/points/{pointId}/messages", h.ReplyPoint)
	r.Patch("/{kind}/{ownerId}/pages/{pageId}/points/{pointId}", h.SetPoint)
}

// mountDocShareRoutes: revocar y la puerta pública. Aparte para que la prueba
// de las puertas recorra **este** enrutado y no una copia.
func mountDocShareRoutes(r chi.Router, h handler.DocShareHandler) {
	r.With(middleware.AuthMiddleware).Delete("/api/v1/doc-shares/{id}", h.Revoke)
	// Cambiar sus nombres sin cambiar el enlace (command-and-control-619).
	r.With(middleware.AuthMiddleware).Patch("/api/v1/doc-shares/{id}", h.UpdateRoster)
	// Todos los enlaces vivos de la organización (command-and-control-577).
	r.With(middleware.AuthMiddleware).Get("/api/v1/organizations/{orgId}/doc-shares", h.ListForOrg)
	// El fichero de un mensaje de un punto, para los miembros.
	r.With(middleware.AuthMiddleware).Get("/api/v1/doc-point-messages/{id}/attachment", h.MemberMessageAttachment)
	r.With(middleware.AuthMiddleware).Get("/api/v1/doc-point-messages/{id}/attachments/{n}", h.MemberMessageAttachment)

	// La puerta de quien no tiene cuenta. **Sin JWT, a propósito, y sólo estas
	// seis**: las abre el token de `X-Doc-Share`. Leer el árbol, sus adjuntos
	// y el sondeo; y, con un enlace de responder, contestar y bajar el fichero
	// de una respuesta (command-and-control-577).
	r.Get("/api/v1/shared-docs", h.PublicDoc)
	r.Get("/api/v1/shared-docs/attachments/{attachmentId}", h.PublicAttachment)
	r.Get("/api/v1/shared-docs/activity", h.PublicActivity)
	r.Post("/api/v1/shared-docs/messages", h.PublicRespond)
	r.Get("/api/v1/shared-docs/messages/{id}/attachment", h.PublicMessageAttachment)
	r.Get("/api/v1/shared-docs/messages/{id}/attachments/{n}", h.PublicMessageAttachment)
}
