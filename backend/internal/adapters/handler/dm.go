package handler

import (
	"errors"
	"net/http"
	"time"

	"github.com/go-chi/chi/v5"
	"github.com/google/uuid"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// Direct messages.
//
// Authorization lives in the service, which refuses a conversation you are not
// part of with not-found rather than forbidden — "that thread exists but isn't
// yours" is itself a fact about who talks to whom.
//
// As with the space channels, **nothing here is on the personal-access-token
// allowlist**, and that is deliberate rather than forgotten: this is two people
// talking, and an automated token reading it is not a capability anybody asked
// for.

// OpenDM starts — or finds — the conversation with somebody.
//
// There is no "create": naming the person is the whole operation, and both
// directions land on the same row.
func (h *taskHandler) OpenDM(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "unauthorized")
		return
	}
	req, err := ValidateRequest[domain.OpenDMRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	// The organization is asked for explicitly rather than guessed from the
	// pair: two people can share more than one, and picking for them would put
	// the conversation in a context they didn't choose.
	if _, member := user.RoleInOrg(req.OrgID); !member && !user.Superadmin {
		SendErrorResponse(w, http.StatusForbidden, "You don't belong to that organization", "not-a-member")
		return
	}
	c, err := h.dms.OpenWith(req.OrgID, user.UserID, req.UserID)
	if mapDMError(w, err) {
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.DMConversation]{Success: true, Data: c})
}

// ListDMConversations answers every thread the caller has, with unread counts.
func (h *taskHandler) ListDMConversations(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "unauthorized")
		return
	}
	list := h.dms.Conversations
	if wantsGroups(r) {
		list = h.dms.ConversationsWithGroups
	}
	out, err := list(user.UserID, user.OrgIDs())
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to list conversations", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.DMSummary]{Success: true, Data: out})
}

// ListDMMessages reads a page of a conversation. The system lines of a private
// group have no body, so only who says groups=1 gets them: an installed app
// that opens a group from its bell would draw them blank.
func (h *taskHandler) ListDMMessages(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "unauthorized")
		return
	}
	var before time.Time
	if raw := r.URL.Query().Get("before"); raw != "" {
		if t, err := time.Parse(time.RFC3339Nano, raw); err == nil {
			before = t
		}
	}
	msgs, err := h.dms.Page(chi.URLParam(r, "id"), user.UserID, domain.DMPage{
		Before: before, Limit: atoiDefault(r.URL.Query().Get("limit"), 50),
		Tombstones:    r.URL.Query().Get("withTombstones") == "1",
		NoSystemLines: !wantsGroups(r),
	})
	if mapDMError(w, err) {
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.DMMessageResponse]{Success: true, Data: msgs})
}

func (h *taskHandler) PostDM(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "unauthorized")
		return
	}
	req, err := ValidateRequest[domain.DMMessageRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	id := chi.URLParam(r, "id")
	m, err := h.dms.ReplyAs(domain.ViaFrom(r.Context()), domain.AgentStampFor(user, nil), id, user.UserID, req.Body, req.ReplyToID)
	if mapDMError(w, err) {
		return
	}
	// Writing is reading: nobody wants their own line counted as unread.
	if err := h.dms.MarkRead(id, user.UserID); err != nil {
		lg.Warn("dm: could not move the read mark: " + err.Error())
	}
	SendResult(w, http.StatusCreated, domain.APIResponse[*domain.DMMessage]{Success: true, Data: m})
}

func (h *taskHandler) EditDM(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "unauthorized")
		return
	}
	req, err := ValidateRequest[domain.DMMessageRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	err = h.dms.EditAs(domain.ChangerFrom(r.Context(), user),
		chi.URLParam(r, "id"), chi.URLParam(r, "messageId"), req.Body)
	if mapDMError(w, err) {
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true, Message: "Message updated"})
}

// ReactDM pone o quita un emoji en un mensaje de la conversación.
func (h *taskHandler) ReactDM(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "unauthorized")
		return
	}
	req, err := ValidateRequest[domain.ReactionRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	err = h.dms.React(chi.URLParam(r, "id"), chi.URLParam(r, "messageId"), user.UserID, req.Emoji, req.On)
	if mapDMError(w, err) {
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true})
}

func (h *taskHandler) WithdrawDM(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "unauthorized")
		return
	}
	err := h.dms.WithdrawAs(domain.ChangerFrom(r.Context(), user),
		chi.URLParam(r, "id"), chi.URLParam(r, "messageId"))
	if mapDMError(w, err) {
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true, Message: "Message withdrawn"})
}

func (h *taskHandler) MarkDMRead(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "unauthorized")
		return
	}
	if err := h.dms.MarkRead(chi.URLParam(r, "id"), user.UserID); err != nil {
		if mapDMError(w, err) {
			return
		}
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true, Message: "Marked read"})
}

func mapDMError(w http.ResponseWriter, err error) bool {
	switch {
	case err == nil:
		return false
	case errors.Is(err, repository.ErrNotColleagues):
		SendErrorResponse(w, http.StatusForbidden,
			"You don't share an organization with that person", "not-colleagues")
	case errors.Is(err, service.ErrNotTheAuthor):
		SendErrorResponse(w, http.StatusForbidden,
			"Only the person who wrote this can change it.", "not-the-author")
	case errors.Is(err, service.ErrTokenWithdrawsOnlyAgentWords):
		SendErrorResponse(w, http.StatusForbidden, tokenWithdrawRefusal, "agent-messages-only")
	case errors.Is(err, service.ErrReplyElsewhere):
		SendErrorResponse(w, http.StatusBadRequest,
			"The message you reply to is not in this conversation", "reply-elsewhere")
	case errors.Is(err, service.ErrBadReaction):
		SendErrorResponse(w, http.StatusBadRequest,
			"That reaction is not one of the accepted emoji.", "bad-reaction")
	case errors.Is(err, service.ErrNotAUserMessage):
		SendErrorResponse(w, http.StatusForbidden,
			"This line was written by cac, not by a person.", "not-a-user-message")
	case errors.Is(err, repository.ErrNotAGroup):
		SendErrorResponse(w, http.StatusBadRequest,
			"This is a conversation between two people, not a group", "not-a-group")
	case errors.Is(err, repository.ErrGroupNeedsPeople):
		SendErrorResponse(w, http.StatusBadRequest,
			"A group needs at least one other person", "group-needs-people")
	case errors.Is(err, service.ErrGroupNameEmpty):
		SendErrorResponse(w, http.StatusBadRequest, "A group needs a name", "group-needs-a-name")
	case errors.Is(err, repository.ErrNotGroupOwner):
		SendErrorResponse(w, http.StatusForbidden,
			"Only the owner of the group can remove somebody else", "not-the-group-owner")
	case errors.Is(err, repository.ErrGroupMemberNotFound):
		SendErrorResponse(w, http.StatusNotFound, "That person is not in the group", "member-not-found")
	case errors.Is(err, repository.ErrConversationNotFound),
		errors.Is(err, repository.ErrDMMessageNotFound):
		// Not-found for a thread that is somebody else's, on purpose: see the
		// service. The two cases are folded together so the answer doesn't
		// distinguish "no such conversation" from "not yours".
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
	default:
		SendErrorResponse(w, http.StatusInternalServerError, "Failed", err.Error())
	}
	return true
}

// UploadDMAttachment sube un fichero a una conversación directa: una captura
// pegada, un PDF. Antes los directos no tenían adjuntos y una imagen pegada se
// perdía al enviar (6-oct-2026).
func (h *taskHandler) UploadDMAttachment(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "unauthorized")
		return
	}
	id := chi.URLParam(r, "id")
	// Antes de leer nada: quien no es de la conversación no sube 30 MB para
	// enterarse después.
	if err := h.dms.Member(id, user.UserID); err != nil {
		if !mapDMError(w, err) {
			SendErrorResponse(w, http.StatusInternalServerError, "Failed to load conversation", err.Error())
		}
		return
	}
	data, header, ok := h.readUpload(w, r)
	if !ok {
		return
	}
	res, err := storeAttachment(r.Context(), h.media, h.store, attachmentUpload{Name: header.Filename, Data: data, Folder: "dm/" + id})
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Upload rejected", err.Error())
		return
	}
	att := &domain.DMAttachment{
		Path: res.Key, FileName: res.FileName, ContentType: res.ContentType, Bytes: res.Bytes,
	}
	att.ID = uuid.NewString()
	att.URL = domain.DMAttachmentRef(id, att.ID)
	if err := h.dms.AddAttachment(id, user.UserID, att); err != nil {
		if mapDMError(w, err) {
			return
		}
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to record attachment", err.Error())
		return
	}
	SendResult(w, http.StatusCreated, domain.APIResponse[*domain.DMAttachment]{Success: true, Data: att})
}

func (h *taskHandler) resolveDMAttachment(w http.ResponseWriter, r *http.Request) (*domain.DMAttachment, bool) {
	claims, err := claimsFromHeaderOrTicket(r, repository.URLScopeMedia)
	if err != nil {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, false
	}
	att, err := h.dms.Attachment(chi.URLParam(r, "id"), chi.URLParam(r, "attachmentId"), claims.UserID)
	if err != nil {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, false
	}
	return att, true
}

// RawDMAttachment manda los bytes. Fuera del grupo con JWT, como los demás
// adjuntos: un `<img>` no manda cabeceras, así que acepta también el pase de
// URL (`?token=`). Sólo para las dos personas de la conversación: a cualquier
// otra, 404, como si no existiera.
func (h *taskHandler) RawDMAttachment(w http.ResponseWriter, r *http.Request) {
	att, ok := h.resolveDMAttachment(w, r)
	if !ok {
		return
	}
	h.streamStored(w, r, att.Path, att.ContentType, att.FileName)
}

func (h *taskHandler) ZipDMAttachment(w http.ResponseWriter, r *http.Request) {
	att, ok := h.resolveDMAttachment(w, r)
	if !ok {
		return
	}
	serveZipListing(w, r, h.store, att.Path, att.FileName, defaultZipLimits)
}

func (h *taskHandler) ZipDMAttachmentEntry(w http.ResponseWriter, r *http.Request) {
	att, ok := h.resolveDMAttachment(w, r)
	if !ok {
		return
	}
	serveZipEntry(w, r, h.store, att.Path, defaultZipLimits)
}
