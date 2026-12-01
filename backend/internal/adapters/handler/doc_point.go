package handler

import (
	"bytes"
	"encoding/json"
	"errors"
	"io"
	"mime"
	"net/http"
	"strconv"
	"strings"
	"time"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// Los puntos de una página para los miembros y su agente
// (command-and-control-577, plan v2 P4). Leer pide poder leer el documento;
// contestar y marcar, además, no ser lector.

func memberPointError(w http.ResponseWriter, err error) {
	switch {
	case isPointError(err):
		writePointError(w, err)
	case errors.Is(err, repository.ErrDocPageNotFound), errors.Is(err, service.ErrDocPointNotFound):
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
	default:
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to read the answers", "points-failed")
	}
}

// decodeStrict: un JSON de ≤16 KB sin campos que no sean los suyos. Un campo de
// más se dice por su nombre: un agente que mande `verdict` se entera de que el
// equipo no vota.
func decodeStrict(w http.ResponseWriter, r *http.Request, into any) bool {
	raw, err := io.ReadAll(io.LimitReader(r.Body, maxAnswerJSON+1))
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "The request could not be read", "bad-request")
		return false
	}
	if len(raw) > maxAnswerJSON {
		SendErrorResponse(w, http.StatusRequestEntityTooLarge, "The request is larger than 16 KB", "too-large")
		return false
	}
	dec := json.NewDecoder(bytes.NewReader(raw))
	dec.DisallowUnknownFields()
	if err := dec.Decode(into); err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Not what this endpoint takes: "+strings.TrimPrefix(err.Error(), "json: "), "bad-request")
		return false
	}
	return true
}

// Points: GET …/pages/{pageId}/points?since=&pending=1&share=
func (h *docShareHandler) Points(w http.ResponseWriter, r *http.Request) {
	d, _, ok := h.doc(w, r)
	if !ok {
		return
	}
	q := r.URL.Query()
	since, _ := strconv.ParseInt(q.Get("since"), 10, 64)
	pending := q.Get("pending") == "1" || q.Get("pending") == "true"
	out, err := h.svc.MemberPoints(d, chi.URLParam(r, "pageId"), max(since, 0), pending, q.Get("share"))
	if err != nil {
		memberPointError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.MemberPoints]{Success: true, Data: out})
}

// WaitPoints: GET …/pages/{pageId}/points/wait?since=&timeout=<segundos>.
// Espera larga hasta que llegue algo nuevo a la página, o el plazo.
func (h *docShareHandler) WaitPoints(w http.ResponseWriter, r *http.Request) {
	d, user, ok := h.doc(w, r)
	if !ok {
		return
	}
	q := r.URL.Query()
	since, _ := strconv.ParseInt(q.Get("since"), 10, 64)
	secs, _ := strconv.Atoi(q.Get("timeout"))
	out, err := h.svc.WaitPoints(r.Context(), d, chi.URLParam(r, "pageId"), user.UserID, max(since, 0), time.Duration(secs)*time.Second)
	if err != nil {
		memberPointError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.PointWait]{Success: true, Data: out})
}

// ReplyPoint: POST …/pages/{pageId}/points/{pointId}/messages, `{body}` o un
// formulario con `file` (y `body`). `pointId` `_` es la página entera.
func (h *docShareHandler) ReplyPoint(w http.ResponseWriter, r *http.Request) {
	d, user, ok := h.doc(w, r)
	if !ok || refuseReader(w, user, d.OrgID) {
		return
	}
	pointID := chi.URLParam(r, "pointId")
	if pointID == generalPoint {
		pointID = ""
	}
	var (
		body    string
		uploads []service.Uploader
	)
	if ct, _, _ := mime.ParseMediaType(r.Header.Get("Content-Type")); ct == "multipart/form-data" {
		if !h.readForm(w, r) {
			return
		}
		body = r.FormValue("body")
		if uploads, _, ok = h.formFiles(w, r); !ok {
			return
		}
	} else {
		var req domain.MemberReply
		if !decodeStrict(w, r, &req) {
			return
		}
		body = req.Body
	}
	out, err := h.svc.Reply(d, chi.URLParam(r, "pageId"), pointID,
		service.MemberAuthor{UserID: user.UserID, ViaAgent: user.ViaToken}, body, uploads...)
	if err != nil {
		memberPointError(w, err)
		return
	}
	SendResult(w, http.StatusCreated, domain.APIResponse[*domain.MemberPointMessage]{Success: true, Data: out})
}

// generalPoint: cómo se nombra en la URL el hilo de la página entera.
const generalPoint = "_"

// SetPoint: PATCH …/pages/{pageId}/points/{pointId} con `{status?, note?,
// sha?, target?}`.
func (h *docShareHandler) SetPoint(w http.ResponseWriter, r *http.Request) {
	d, user, ok := h.doc(w, r)
	if !ok || refuseReader(w, user, d.OrgID) {
		return
	}
	var req domain.SetPointRequest
	if !decodeStrict(w, r, &req) {
		return
	}
	out, err := h.svc.SetPoint(d, chi.URLParam(r, "pageId"), chi.URLParam(r, "pointId"),
		service.MemberAuthor{UserID: user.UserID, ViaAgent: user.ViaToken}, req)
	if err != nil {
		memberPointError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.MemberPoint]{Success: true, Data: out})
}

// MemberMessageAttachment: GET /api/v1/doc-point-messages/{id}/attachments/{n}
// (y `…/attachment`, el primero). Un fichero de un mensaje, para quien es de su organización; 404 para los
// demás. Va como lo de fuera (descarga, sin olfatear, en caja de arena): lo
// pudo subir alguien sin cuenta.
func (h *docShareHandler) MemberMessageAttachment(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "no-claims")
		return
	}
	m, f, err := h.svc.MemberMessageAttachment(chi.URLParam(r, "id"), fileIndex(r))
	if err != nil {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return
	}
	if _, member := user.RoleInOrg(m.OrgID); !member && !user.Superadmin {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return
	}
	h.serveStored(w, r, f.Path, f.ContentType, f.FileName, true)
}
