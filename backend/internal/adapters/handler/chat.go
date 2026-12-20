package handler

import (
	"encoding/json"
	"errors"
	"io"
	"mime/multipart"
	"net/http"
	"strconv"
	"time"

	"github.com/go-chi/chi/v5"
	"github.com/google/uuid"

	"github.com/guz-studio/cac/backend/internal/adapters/imageservice"
	"github.com/guz-studio/cac/backend/internal/adapters/mediastore"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// A space's channel of conversation.
//
// Authorization is the space's own — resolveSpace, which answers 404 rather than
// 403 to a non-member, so an id can't be used to discover that a space exists.
//
// Nothing here is on the personal-access-token allowlist, and that is the
// intended shape rather than an oversight: this is a private conversation
// between people, and an automated token reading or writing it is not a
// capability anybody asked for. If it is ever wanted it should be granted
// deliberately, with its own scope.

// ListChat answers a page of the channel, newest last.
//
// `?q=` narrows it to the lines that contain the text, in this channel only.
// Same guard, same cursor: a search is the channel read through a slit, not a
// different thing with different rules.
func (h *taskHandler) ListChat(w http.ResponseWriter, r *http.Request) {
	sp, ok := h.resolveSpace(w, r, chi.URLParam(r, "id"), false)
	if !ok {
		return
	}
	list := h.chat.List
	if r.URL.Query().Get("withTombstones") == "1" {
		list = h.chat.ListWithTombstones
	}
	msgs, err := list(sp.ID, r.URL.Query().Get("q"), chatBefore(r),
		atoiDefault(r.URL.Query().Get("limit"), 50))
	if err == nil {
		user, _ := currentUser(r)
		err = h.chat.FillReactions(msgs, user.UserID)
	}
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to read the channel", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.ChatMessageResponse]{Success: true, Data: msgs})
}

// PostChat adds a line to the channel.
func (h *taskHandler) PostChat(w http.ResponseWriter, r *http.Request) {
	sp, ok := h.resolveSpace(w, r, chi.URLParam(r, "id"), true)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.ChatMessageRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	user, _ := currentUser(r)
	m, err := h.chat.ReplyAs(domain.ViaFrom(r.Context()), domain.AgentStampFor(user, nil), sp.ID, sp.OrgID, user.UserID, req.Body, req.ReplyToID)
	if errors.Is(err, service.ErrReplyElsewhere) {
		SendErrorResponse(w, http.StatusBadRequest, "The message you reply to is not in this channel", "reply-elsewhere")
		return
	}
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to post", err.Error())
		return
	}
	// Posting is reading: nobody wants their own message counted as unread.
	if err := h.chat.MarkRead(sp.ID, user.UserID); err != nil {
		lg.Warn("chat: could not move the read mark: " + err.Error())
	}
	SendResult(w, http.StatusCreated, domain.APIResponse[*domain.ChatMessage]{Success: true, Data: m})
}

func (h *taskHandler) EditChat(w http.ResponseWriter, r *http.Request) {
	if _, ok := h.resolveSpace(w, r, chi.URLParam(r, "id"), true); !ok {
		return
	}
	req, err := ValidateRequest[domain.ChatMessageRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	user, _ := currentUser(r)
	err = h.chat.EditAs(domain.ChangerFrom(r.Context(), user), chi.URLParam(r, "messageId"), req.Body)
	if mapChatError(w, err) {
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true, Message: "Message updated"})
}

// ReactChat pone o quita un emoji en un mensaje del canal. Pide lo mismo que
// escribir en él: reaccionar es contestar sin palabras.
func (h *taskHandler) ReactChat(w http.ResponseWriter, r *http.Request) {
	sp, ok := h.resolveSpace(w, r, chi.URLParam(r, "id"), true)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.ReactionRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	user, _ := currentUser(r)
	err = h.chat.React(sp.ID, chi.URLParam(r, "messageId"), user.UserID, req.Emoji, req.On)
	if mapChatError(w, err) {
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true})
}

func (h *taskHandler) WithdrawChat(w http.ResponseWriter, r *http.Request) {
	if _, ok := h.resolveSpace(w, r, chi.URLParam(r, "id"), true); !ok {
		return
	}
	user, _ := currentUser(r)
	err := h.chat.WithdrawAs(domain.ChangerFrom(r.Context(), user), chi.URLParam(r, "messageId"))
	if mapChatError(w, err) {
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true, Message: "Message withdrawn"})
}

// ChatAgents: `GET …/chat/agents`, the token identities seated on the channel.
func (h *taskHandler) ChatAgents(w http.ResponseWriter, r *http.Request) {
	sp, ok := h.resolveSpace(w, r, chi.URLParam(r, "id"), false)
	if !ok {
		return
	}
	agents, err := h.chat.Agents(sp.ID)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to list the channel's agents", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.TaskAgent]{Success: true, Data: agents})
}

// SetChatAgents: `PUT …/chat/agents`, replaces the identities seated on the
// channel. Only the owner of each one added or removed may do it; the errors
// are the ones of agent assignees on a task.
func (h *taskHandler) SetChatAgents(w http.ResponseWriter, r *http.Request) {
	sp, ok := h.resolveSpace(w, r, chi.URLParam(r, "id"), true)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.ChatAgentsRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	user, _ := currentUser(r)
	agents, err := h.chat.SetAgents(sp.ID, sp.OrgID, user.UserID, req.AgentIDs)
	if err != nil {
		if !mapTaskError(w, err) {
			SendErrorResponse(w, http.StatusInternalServerError, "Failed to seat the agents", err.Error())
		}
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.TaskAgent]{Success: true, Data: agents})
}

func (h *taskHandler) MarkChatRead(w http.ResponseWriter, r *http.Request) {
	sp, ok := h.resolveSpace(w, r, chi.URLParam(r, "id"), false)
	if !ok {
		return
	}
	user, _ := currentUser(r)
	if err := h.chat.MarkRead(sp.ID, user.UserID); err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to mark read", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true, Message: "Marked read"})
}

// FollowChannel / UnfollowChannel: decir que este canal te importa, para que lo
// corriente que se hable aquí también te avise. `resolveSpace` es lo que impide
// seguir el canal de otra organización.
func (h *taskHandler) FollowChannel(w http.ResponseWriter, r *http.Request) {
	sp, ok := h.resolveSpace(w, r, chi.URLParam(r, "id"), false)
	if !ok {
		return
	}
	user, _ := currentUser(r)
	if err := h.chat.Follow(sp.ID, user.UserID); err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to follow", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true, Message: "Following"})
}

func (h *taskHandler) UnfollowChannel(w http.ResponseWriter, r *http.Request) {
	sp, ok := h.resolveSpace(w, r, chi.URLParam(r, "id"), false)
	if !ok {
		return
	}
	user, _ := currentUser(r)
	if err := h.chat.Unfollow(sp.ID, user.UserID); err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to unfollow", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true, Message: "Unfollowed"})
}

// FollowedChannels: todos de una vez, por la misma razón que los no leídos —
// la pantalla los necesita para pintar el botón y una consulta por canal sería
// una consulta por canal.
func (h *taskHandler) FollowedChannels(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "unauthorized")
		return
	}
	out, err := h.chat.Following(user.UserID)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to list", err.Error())
		return
	}
	if out == nil {
		out = []string{}
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]string]{Success: true, Data: out})
}

// ChatUnread answers every channel the caller has unread lines in, in one call —
// the navigator asks on every load and a request per space would be a request
// per space.
func (h *taskHandler) ChatUnread(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "unauthorized")
		return
	}
	out, err := h.chat.Unread(user.UserID, user.OrgIDs(), user.Superadmin)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to count", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.ChatUnread]{Success: true, Data: out})
}

// ChatLatest: la última línea de cada canal, para la lista de canales. El mismo
// alcance que los no leídos: las orgs de quien pregunta.
func (h *taskHandler) ChatLatest(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "unauthorized")
		return
	}
	out, err := h.chat.Latest(user.OrgIDs(), user.Superadmin)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to read", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.ChatLatest]{Success: true, Data: out})
}

// ChatMedia y ChatLinks: las pestañas del canal.
//
// El mismo guard que el hilo —`resolveSpace`, 404 a quien no pertenece— porque
// es el mismo contenido mirado por otra rendija: lo que se lista aquí ya estaba
// en los mensajes que ese mismo guard deja leer.
//
// El cursor es el mismo `before` del historial, y la respuesta trae el suyo
// dentro: una página aquí es una ventana de canal, no de resultados, así que
// puede volver corta sin que se haya acabado. Ver `domain.ChatMediaPage`.
func (h *taskHandler) ChatMedia(w http.ResponseWriter, r *http.Request) {
	sp, ok := h.resolveSpace(w, r, chi.URLParam(r, "id"), false)
	if !ok {
		return
	}
	page, err := h.chat.Media(sp.ID, r.URL.Query().Get("q"), chatBefore(r),
		atoiDefault(r.URL.Query().Get("limit"), 50))
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to read the channel", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.ChatMediaPage]{Success: true, Data: page})
}

func (h *taskHandler) ChatLinks(w http.ResponseWriter, r *http.Request) {
	sp, ok := h.resolveSpace(w, r, chi.URLParam(r, "id"), false)
	if !ok {
		return
	}
	page, err := h.chat.Links(sp.ID, r.URL.Query().Get("q"), chatBefore(r),
		atoiDefault(r.URL.Query().Get("limit"), 50))
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to read the channel", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.ChatLinkPage]{Success: true, Data: page})
}

// chatBefore lee el cursor de la consulta. Lo que no se entienda es «desde el
// final», que es la primera página — no un error que dejaría la pestaña en
// blanco por una marca mal escrita.
func chatBefore(r *http.Request) time.Time {
	if raw := r.URL.Query().Get("before"); raw != "" {
		if t, err := time.Parse(time.RFC3339Nano, raw); err == nil {
			return t
		}
	}
	return time.Time{}
}

// ─── Attachments ──────────────────────────────────────────────────────────────

// UploadChatAttachment proxies an image through image-service, exactly like a
// task attachment: the API key and the bucket never reach the desktop app.
func (h *taskHandler) UploadChatAttachment(w http.ResponseWriter, r *http.Request) {
	sp, ok := h.resolveSpace(w, r, chi.URLParam(r, "id"), true)
	if !ok {
		return
	}
	data, header, ok := h.readUpload(w, r)
	if !ok {
		return
	}

	user, _ := currentUser(r)
	res, err := storeAttachment(r.Context(), h.images, attachmentUpload{Name: header.Filename, Data: data, Folder: "chat/" + sp.ID})
	if err != nil {
		// image-service owns the allowlist; pass its reason through so the person
		// learns which types are accepted.
		SendErrorResponse(w, http.StatusBadRequest, "Upload rejected", err.Error())
		return
	}

	// The id is minted here because the stored URL embeds it — the same reason
	// task attachments do it, after rows once pointed at ids that didn't exist.
	att := &domain.ChatAttachment{
		SpaceID:     sp.ID,
		Path:        res.Key,
		FileName:    res.FileName,
		ContentType: res.ContentType,
		Bytes:       res.Bytes,
		UploadedBy:  user.UserID,
	}
	att.ID = uuid.NewString()
	att.URL = domain.ChatAttachmentRef(sp.ID, att.ID)
	if err := h.chat.AddAttachment(att); err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to record attachment", err.Error())
		return
	}
	SendResult(w, http.StatusCreated, domain.APIResponse[*domain.ChatAttachment]{Success: true, Data: att})
}

func (h *taskHandler) resolveChatAttachment(w http.ResponseWriter, r *http.Request) (*domain.ChatAttachment, bool) {
	att, err := h.chat.FindAttachment(chi.URLParam(r, "attachmentId"))
	if err != nil || att.SpaceID != chi.URLParam(r, "id") {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, false
	}
	sp, err := h.svc.FindSpace(att.SpaceID)
	if err != nil {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, false
	}
	// Authorization before anything else, so a caller who shouldn't see this
	// learns nothing about how it is stored.
	if !attachmentViewer(r, sp.OrgID) {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, false
	}
	return att, true
}

// RawChatAttachment streams the bytes back.
//
// Outside the JWT group because an <img> in a webview cannot set an
// Authorization header — same as task and doc attachments, and it accepts the
// same ?token= through attachmentViewer.
func (h *taskHandler) RawChatAttachment(w http.ResponseWriter, r *http.Request) {
	att, ok := h.resolveChatAttachment(w, r)
	if !ok {
		return
	}
	h.streamStored(w, r, att.Path, att.ContentType, att.FileName)
}

func (h *taskHandler) ZipChatAttachment(w http.ResponseWriter, r *http.Request) {
	att, ok := h.resolveChatAttachment(w, r)
	if !ok {
		return
	}
	serveZipListing(w, r, h.store, att.Path, att.FileName, defaultZipLimits)
}

func (h *taskHandler) ZipChatAttachmentEntry(w http.ResponseWriter, r *http.Request) {
	att, ok := h.resolveChatAttachment(w, r)
	if !ok {
		return
	}
	serveZipEntry(w, r, h.store, att.Path, defaultZipLimits)
}

// readUpload lee el fichero de una subida (`file`, multipart) con el tope de
// 30 MB. Lo comparten los adjuntos de canal y de directos. Si algo falla ya ha
// contestado, y devuelve false.
func (h *taskHandler) readUpload(w http.ResponseWriter, r *http.Request) ([]byte, *multipart.FileHeader, bool) {
	return readUploadWith(h.images, w, r)
}

// readUploadWith: readUpload sin el handler de tareas, para quien sube por su
// cuenta (el muro).
func readUploadWith(images *imageservice.Client, w http.ResponseWriter, r *http.Request) ([]byte, *multipart.FileHeader, bool) {
	if images == nil || !images.Enabled() {
		SendErrorResponse(w, http.StatusServiceUnavailable, "Attachments unavailable", "image-service-not-configured")
		return nil, nil, false
	}
	// The server-wide ReadTimeout is tuned for small JSON and would cut a large
	// body off before it lands.
	if err := http.NewResponseController(w).SetReadDeadline(time.Now().Add(attachmentReadWindow)); err != nil {
		lg.Warn("upload: could not extend read deadline: " + err.Error())
	}
	r.Body = http.MaxBytesReader(w, r.Body, maxAttachmentBytes)
	if err := r.ParseMultipartForm(maxAttachmentBytes); err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "File too large or invalid", err.Error())
		return nil, nil, false
	}
	file, header, err := r.FormFile("file")
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Missing file", err.Error())
		return nil, nil, false
	}
	defer file.Close()
	data, err := io.ReadAll(io.LimitReader(file, maxAttachmentBytes+1))
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Could not read file", err.Error())
		return nil, nil, false
	}
	if int64(len(data)) > maxAttachmentBytes {
		SendErrorResponse(w, http.StatusRequestEntityTooLarge, "File exceeds 30 MB", "too-large")
		return nil, nil, false
	}
	return data, header, true
}

// streamStored manda los bytes de un adjunto guardado. Quien llama ya decidió
// que puede verlo.
func (h *taskHandler) streamStored(w http.ResponseWriter, r *http.Request, path, contentType, fileName string) {
	streamStoredWith(h.store, w, r, path, contentType, fileName)
}

// streamStoredWith: streamStored sin el handler de tareas.
func streamStoredWith(store *mediastore.Store, w http.ResponseWriter, r *http.Request, path, contentType, fileName string) {
	if store == nil || !store.Enabled() {
		SendErrorResponse(w, http.StatusServiceUnavailable, "Attachment storage unavailable", "store-disabled")
		return
	}
	obj, err := store.Get(r.Context(), path)
	if err != nil {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return
	}
	defer obj.Body.Close()

	ct := obj.ContentType
	if ct == "" {
		ct = contentType
	}
	if ct == "" {
		ct = "application/octet-stream"
	}
	w.Header().Set("Cache-Control", "private, no-store")
	// inline: images render in place; a browser still offers to save the rest.
	// Tipo, disposición y nosniff, en un solo sitio: ver setFileHeaders.
	setFileHeaders(w, ct, fileName)
	if obj.Size > 0 {
		w.Header().Set("Content-Length", strconv.FormatInt(obj.Size, 10))
	}
	w.WriteHeader(http.StatusOK)
	io.Copy(w, obj.Body)
}

// tokenWithdrawRefusal: el porqué, igual en canal y en directo, para que el
// agente se lo diga a la persona (command-and-control-547).
const tokenWithdrawRefusal = "A token can only withdraw messages an agent wrote; this one was typed by its author in the app, so only they can withdraw it there."

func mapChatError(w http.ResponseWriter, err error) bool {
	switch {
	case err == nil:
		return false
	case errors.Is(err, service.ErrNotAUserMessage):
		// Su propio código, distinto de `not-the-author`: la app esconde el
		// menú entero en una línea del sistema, en vez de ofrecer uno que
		// siempre falla. Un 403 genérico no le permitiría distinguirlo.
		SendErrorResponse(w, http.StatusForbidden,
			"This line was written by cac, not by a person.", "not-a-user-message")
	case errors.Is(err, service.ErrNotTheAuthor):
		SendErrorResponse(w, http.StatusForbidden,
			"Only the person who wrote this can change it.", "not-the-author")
	case errors.Is(err, service.ErrTokenWithdrawsOnlyAgentWords):
		SendErrorResponse(w, http.StatusForbidden, tokenWithdrawRefusal, "agent-messages-only")
	case errors.Is(err, service.ErrBadReaction):
		SendErrorResponse(w, http.StatusBadRequest,
			"That reaction is not one of the accepted emoji.", "bad-reaction")
	case errors.Is(err, repository.ErrMessageNotFound):
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
	default:
		SendErrorResponse(w, http.StatusInternalServerError, "Failed", err.Error())
	}
	return true
}

func atoiDefault(s string, def int) int {
	n := 0
	for _, c := range s {
		if c < '0' || c > '9' {
			return def
		}
		n = n*10 + int(c-'0')
	}
	if n == 0 {
		return def
	}
	return n
}

// VoiceToken entrega la entrada a la sala de voz de un espacio.
//
// El guard es el mismo que el del chat de ese espacio —`resolveSpace`, que
// devuelve 404 a quien no pertenece a la organización— porque hablar y escribir
// en un canal son el mismo permiso. La sala no se acepta del cliente: se deriva
// del espacio que este handler ya resolvió y autorizó.
func (h *taskHandler) VoiceToken(w http.ResponseWriter, r *http.Request) {
	sp, ok := h.resolveSpace(w, r, chi.URLParam(r, "id"), false)
	if !ok {
		return
	}
	if !h.voice.Configured() {
		// 501 y no 500: no está roto, es que esta instalación no tiene voz. La
		// pantalla puede decirlo con esas palabras.
		SendErrorResponse(w, http.StatusNotImplemented,
			"Voice is not configured on this server", "voice-unconfigured")
		return
	}
	user, _ := currentUser(r)
	// El nombre que ven los demás es el visible, no el de acceso: en una
	// reunión con invitados lo ve gente de fuera, y «rvolkov» no es cómo se
	// llama nadie. El usuario sólo si no hay nombre.
	name := h.repo.DisplayName(user.UserID)
	if name == "" {
		name = user.Username
	}
	token, err := h.voice.Token(sp.ID, user.UserID, name)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to mint a voice token", err.Error())
		return
	}
	h.svc.EnteredRoom(sp, user.UserID)
	moved := h.voice.MovedCall(sp.ID)
	// Quien va a la reunión porque la llamada se mudó no abre la del canal.
	session := ""
	if moved == nil {
		spaceID := sp.ID
		session = h.voice.OpenSession(sp.OrgID, &spaceID, service.RoomFor(sp.ID), nil, user.UserID)
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.VoiceTokenResponse]{
		Success: true,
		Data: &domain.VoiceTokenResponse{
			URL: h.voice.URL(), Token: token, Room: service.RoomFor(sp.ID),
			OrgID: sp.OrgID, SpaceName: sp.Name,
			MovedTo:   moved,
			SessionID: session,
		},
	})
}

// VoiceRing hace sonar el teléfono de un compañero para que entre a esta sala.
//
// Existe porque un canal de voz al que hay que mirar para enterarte de que
// alguien te espera no es una llamada: es un sitio. El timbre es lo que
// convierte «estoy en el canal» en «te estoy llamando».
//
// El guard es el mismo que el del token —`resolveSpace`— más el de a quién se
// puede llamar, que está en el servicio. Sin el segundo, esto sería un pulsador
// para hacer sonar el escritorio de cualquiera cuyo id se conozca.
func (h *taskHandler) VoiceRing(w http.ResponseWriter, r *http.Request) {
	sp, ok := h.resolveSpace(w, r, chi.URLParam(r, "id"), false)
	if !ok {
		return
	}
	user, _ := currentUser(r)
	var req struct {
		UserID string `json:"userId"`
	}
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid body", "invalid-body")
		return
	}

	// Quien llama, por su nombre visible: es lo que sale en la tarjeta del
	// timbre y en el teléfono.
	nombre := h.repo.DisplayName(user.UserID)
	if nombre == "" {
		nombre = user.Username
	}
	timbre, err := h.svc.Timbrar(sp, domain.VoiceCaller{ID: user.UserID, Name: nombre}, req.UserID)
	if err != nil {
		if errors.Is(err, service.ErrRingOutsider) {
			// 403 y no 404: quien llama eligió a esa persona de una lista, y
			// «no encontrado» de alguien que está viendo delante no explica
			// nada. Aquí lo que pasa es que no se le puede llamar.
			SendErrorResponse(w, http.StatusForbidden,
				"You can only call people in this organization", "ring-outsider")
			return
		}
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to ring", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.VoiceRing]{Success: true, Data: timbre})
}

// VoiceRingCancel retira un timbre que todavía no ha contestado nadie.
//
// La persona va en la ruta y no el `ringId` que devolvió el POST. Es a
// propósito: el timbre no se guarda en ninguna parte —ver `domain.VoiceRing`—
// así que un id opaco no diría a quién hay que avisar. «Deja de llamar a esta
// persona» es además idempotente, que es lo que uno quiere de un botón de
// colgar.
func (h *taskHandler) VoiceRingCancel(w http.ResponseWriter, r *http.Request) {
	sp, ok := h.resolveSpace(w, r, chi.URLParam(r, "id"), false)
	if !ok {
		return
	}
	user, _ := currentUser(r)
	if err := h.svc.CancelarTimbre(sp, user.UserID, chi.URLParam(r, "userId")); err != nil {
		if errors.Is(err, service.ErrRingOutsider) {
			SendErrorResponse(w, http.StatusForbidden,
				"You can only call people in this organization", "ring-outsider")
			return
		}
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to cancel the ring", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true})
}

// VoiceRingDecline: quien suena dice que no. A diferencia de cancelar, calla
// también sus otros dispositivos (`voice.ring.declined`).
func (h *taskHandler) VoiceRingDecline(w http.ResponseWriter, r *http.Request) {
	sp, ok := h.resolveSpace(w, r, chi.URLParam(r, "id"), false)
	if !ok {
		return
	}
	user, _ := currentUser(r)
	if err := h.svc.RechazarTimbre(sp, user.UserID, chi.URLParam(r, "userId")); err != nil {
		if errors.Is(err, service.ErrRingOutsider) {
			SendErrorResponse(w, http.StatusForbidden,
				"You can only call people in this organization", "ring-outsider")
			return
		}
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to decline the ring", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true})
}

// VoicePresence dice quién está en cada canal de voz, sin tener que entrar.
//
// Es lo que rompe el círculo de un canal de voz vacío: si no ves que hay
// alguien dentro no entras, y si nadie entra nunca hay nadie a quien ver. Va en
// una sola llamada para todos los espacios porque la lista de canales los pinta
// todos a la vez — una petición por canal sería una petición por canal.
//
// Los espacios salen del árbol que el propio caller puede ver, así que la
// pertenencia decide aquí igual que en todo lo demás: no se puede preguntar por
// la ocupación de una sala de otra organización porque su id nunca entra en la
// consulta.
func (h *taskHandler) VoicePresence(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "unauthorized")
		return
	}
	if !h.voice.Configured() {
		// Vacío y 200, no un error: una instalación sin voz no tiene a nadie
		// dentro de ninguna sala, y eso es una respuesta correcta.
		SendResult(w, http.StatusOK, domain.APIResponse[*service.Ocupacion]{
			Success: true, Data: &service.Ocupacion{},
		})
		return
	}

	arbol, err := h.svc.Tree(user.OrgIDs(), user.Superadmin, r.URL.Query().Get("orgId"))
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to load spaces", err.Error())
		return
	}
	ids := make([]string, 0, len(arbol))
	for _, sp := range arbol {
		ids = append(ids, sp.ID)
	}

	dentro, err := h.voice.Ocupacion(r.Context(), ids)
	if err != nil {
		SendErrorResponse(w, http.StatusBadGateway, "Failed to ask the voice server", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*service.Ocupacion]{Success: true, Data: &dentro})
}
