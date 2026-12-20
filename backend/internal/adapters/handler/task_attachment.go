package handler

import (
	"io"
	"net/http"
	"strconv"
	"strings"
	"time"

	"github.com/go-chi/chi/v5"
	"github.com/google/uuid"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

const (
	// image-service caps /upload/file at 30 MB; mirror it so we reject early
	// instead of buffering a body that will be refused downstream.
	maxAttachmentBytes = 30 << 20
	// Uploading 30 MB over a slow uplink takes far longer than the server's
	// global 15s ReadTimeout, which would kill the request mid-body.
	attachmentReadWindow = 5 * time.Minute
)

// UploadAttachment — POST /api/v1/tasks/{id}/attachments (multipart, field
// "file"). The bytes are proxied to image-service so its API key and the bucket
// stay server-side; the task only stores the resulting URL.
//
// Optional form field `commentId` attaches the file to a comment instead of the
// task itself.
func (h *taskHandler) UploadAttachment(w http.ResponseWriter, r *http.Request) {
	t, ok := h.resolveTask(w, r, chi.URLParam(r, "id"), true)
	if !ok {
		return
	}
	if h.images == nil || !h.images.Enabled() {
		SendErrorResponse(w, http.StatusServiceUnavailable, "Attachments unavailable", "image-service-not-configured")
		return
	}

	// Give the upload a real window: the server-wide ReadTimeout is tuned for
	// small JSON calls and would abort a large body long before it lands.
	if err := http.NewResponseController(w).SetReadDeadline(time.Now().Add(attachmentReadWindow)); err != nil {
		lg.Warn("attachment upload: could not extend read deadline: " + err.Error())
	}

	r.Body = http.MaxBytesReader(w, r.Body, maxAttachmentBytes)
	if err := r.ParseMultipartForm(maxAttachmentBytes); err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "File too large or invalid", err.Error())
		return
	}

	file, header, err := r.FormFile("file")
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Missing file", err.Error())
		return
	}
	defer file.Close()

	data, err := io.ReadAll(io.LimitReader(file, maxAttachmentBytes+1))
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Could not read file", err.Error())
		return
	}
	if int64(len(data)) > maxAttachmentBytes {
		SendErrorResponse(w, http.StatusRequestEntityTooLarge, "File exceeds 30 MB", "too-large")
		return
	}

	user, _ := currentUser(r)
	res, err := storeAttachment(r.Context(), h.images, attachmentUpload{Name: header.Filename, Data: data, Folder: "tasks/" + t.ID})
	if err != nil {
		// image-service owns the allowlist; pass its reason through so the user
		// learns *which* types are accepted instead of a generic failure.
		SendErrorResponse(w, http.StatusBadRequest, "Upload rejected", err.Error())
		return
	}

	// The stored URL is our proxy, not image-service's bucket URL: the bucket
	// denies anonymous reads, so a bucket URL inside a markdown <img> silently
	// renders nothing. The id is minted here so the URL can name it.
	att := &domain.TaskAttachment{
		ItemID:      t.ID,
		Path:        res.Key,
		FileName:    res.FileName,
		ContentType: res.ContentType,
		Bytes:       res.Bytes,
		UploadedBy:  user.UserID,
	}
	att.ID = uuid.NewString()
	att.URL = domain.AttachmentRef(t.ID, att.ID)
	if cid := r.FormValue("commentId"); cid != "" {
		att.CommentID = &cid
	}
	if err := h.svc.AddAttachment(att); err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to record attachment", err.Error())
		return
	}
	SendResult(w, http.StatusCreated, domain.APIResponse[*domain.TaskAttachment]{Success: true, Data: att})
}

// DeleteAttachment removes the record. The blob stays in the bucket, **for
// good**: deleting it here would break any markdown still referencing it from
// an edit history (DocVersion, NoteRevision).
//
// Antes decía que el fichero quedaba «al ciclo de vida de image-service». Ese
// ciclo no existe: image-service no borra nada, y la única regla del bucket
// (`infra/terraform/reports-media/s3.tf`) limpia subidas multiparte a medias.
// Lo que se deja aquí se queda para siempre. Ver la tarjeta #4.
func (h *taskHandler) DeleteAttachment(w http.ResponseWriter, r *http.Request) {
	t, ok := h.resolveTask(w, r, chi.URLParam(r, "id"), true)
	if !ok {
		return
	}
	att, err := h.svc.FindAttachment(chi.URLParam(r, "attachmentId"))
	if err != nil || att.ItemID != t.ID {
		SendErrorResponse(w, http.StatusNotFound, "Attachment not found", "not-found")
		return
	}
	if err := h.svc.DeleteAttachment(att.ID); err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to delete attachment", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true, Message: "Attachment deleted"})
}

func (h *taskHandler) resolveTaskAttachment(w http.ResponseWriter, r *http.Request) (*domain.TaskAttachment, string, bool) {
	att, err := h.svc.FindAttachment(chi.URLParam(r, "attachmentId"))
	if err != nil || att.ItemID != chi.URLParam(r, "id") {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, "", false
	}

	orgID, err := h.svc.OrgIDForTask(att.ItemID)
	if err != nil {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, "", false
	}
	if !attachmentViewer(r, orgID) {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, "", false
	}

	// Rows written before the proxy existed hold the bucket URL instead of a
	// key; recover the key from it so old attachments keep working.
	key := att.Path
	if key == "" {
		key = keyFromBucketURL(att.URL)
	}
	return att, key, true
}

// RawAttachment streams the bytes from the private bucket.
//
// Lives outside the JWT-authenticated group because a webview's <img>/<a>
// cannot set an Authorization header — it accepts `?token=` too, exactly like
// the report image proxy. Non-members get 404, never 403 (anti-IDOR).
func (h *taskHandler) RawAttachment(w http.ResponseWriter, r *http.Request) {
	att, key, ok := h.resolveTaskAttachment(w, r)
	if !ok {
		return
	}

	// Authorization comes first so a caller who shouldn't see this attachment
	// learns nothing about our storage configuration.
	if h.store == nil || !h.store.Enabled() {
		SendErrorResponse(w, http.StatusServiceUnavailable, "Attachment storage unavailable", "store-disabled")
		return
	}
	if key == "" {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "no-key")
		return
	}

	obj, err := h.store.Get(r.Context(), key)
	if err != nil {
		SendErrorResponse(w, http.StatusBadGateway, "Failed to fetch attachment", err.Error())
		return
	}
	defer obj.Body.Close()

	ct := obj.ContentType
	if ct == "" {
		ct = att.ContentType
	}
	if ct == "" {
		ct = "application/octet-stream"
	}
	w.Header().Set("Cache-Control", "private, no-store")
	// inline: images render in place; a browser still offers to save others.
	// Tipo, disposición y nosniff, en un solo sitio: ver setFileHeaders.
	setFileHeaders(w, ct, att.FileName)
	if obj.Size > 0 {
		w.Header().Set("Content-Length", strconv.FormatInt(obj.Size, 10))
	}
	w.WriteHeader(http.StatusOK)
	io.Copy(w, obj.Body)
}

func (h *taskHandler) ZipAttachment(w http.ResponseWriter, r *http.Request) {
	att, key, ok := h.resolveTaskAttachment(w, r)
	if !ok {
		return
	}
	serveZipListing(w, r, h.store, key, att.FileName, defaultZipLimits)
}

func (h *taskHandler) ZipAttachmentEntry(w http.ResponseWriter, r *http.Request) {
	_, key, ok := h.resolveTaskAttachment(w, r)
	if !ok {
		return
	}
	serveZipEntry(w, r, h.store, key, defaultZipLimits)
}

// attachmentViewer reports whether the request carries a valid access token
// (header) or media URL ticket (?token=) whose bearer belongs to the
// attachment's org.
func attachmentViewer(r *http.Request, orgID string) bool {
	claims, err := claimsFromHeaderOrTicket(r, repository.URLScopeMedia)
	if err != nil {
		return false
	}
	if claims.Superadmin {
		return true
	}
	_, member := claims.RoleInOrg(orgID)
	return member
}

// keyFromBucketURL extracts the object key from an image-service bucket URL
// (https://<bucket>.s3.<region>.amazonaws.com/<key>).
func keyFromBucketURL(raw string) string {
	i := strings.Index(raw, "amazonaws.com/")
	if i < 0 {
		return ""
	}
	return strings.TrimPrefix(raw[i+len("amazonaws.com/"):], "/")
}
