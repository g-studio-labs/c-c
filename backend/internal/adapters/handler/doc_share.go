package handler

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
	"log"
	"mime"
	"net/http"
	"strconv"
	"strings"
	"time"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/adapters/imageservice"
	"github.com/guz-studio/cac/backend/internal/adapters/mediastore"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// DocShareHandler: compartir una página con un enlace (command-and-control-496).
//
// Dos mitades, como CallHandler. La de los miembros va detrás del JWT y pide lo
// mismo que leer el documento. La pública no tiene JWT: la abre el token de la
// cabecera `X-Doc-Share` —nunca la URL, que acaba en historiales y registros—,
// lleva su propio límite de peticiones y contesta **el mismo 404** a todo lo
// que no abre.
type DocShareHandler interface {
	Create(http.ResponseWriter, *http.Request)
	List(http.ResponseWriter, *http.Request)
	ListForOrg(http.ResponseWriter, *http.Request)
	Revoke(http.ResponseWriter, *http.Request)
	PublicDoc(http.ResponseWriter, *http.Request)
	PublicAttachment(http.ResponseWriter, *http.Request)
	PublicActivity(http.ResponseWriter, *http.Request)
	PublicRespond(http.ResponseWriter, *http.Request)
	PublicMessageAttachment(http.ResponseWriter, *http.Request)
	Points(http.ResponseWriter, *http.Request)
	WaitPoints(http.ResponseWriter, *http.Request)
	ReplyPoint(http.ResponseWriter, *http.Request)
	SetPoint(http.ResponseWriter, *http.Request)
	MemberMessageAttachment(http.ResponseWriter, *http.Request)
}

// DocShareHeader: la cabecera que lleva el token.
const DocShareHeader = "X-Doc-Share"

// DocResponderHeader: la llave de quien responde, que guarda su navegador.
const DocResponderHeader = "X-Doc-Responder"

type docShareHandler struct {
	svc     *service.DocShareService
	docs    *service.DocService
	store   *mediastore.Store
	bin     fileDeleter
	images  *imageservice.Client
	limiter *ingestLimiter
}

// fileDeleter: lo único que la respuesta rechazada necesita del almacén.
// Aparte de `store` para que una prueba vea que el borrado llega.
type fileDeleter interface {
	Delete(ctx context.Context, keys ...string) error
}

func NewDocShareHandler(svc *service.DocShareService, docs *service.DocService, store *mediastore.Store) DocShareHandler {
	h := &docShareHandler{svc: svc, docs: docs, store: store, limiter: newIngestLimiter()}
	if store != nil {
		h.bin = store
	}
	return h
}

// WithImages: el servicio que sube el adjunto de una respuesta. Sin él, una
// respuesta con fichero contesta 503.
func WithDocShareImages(h DocShareHandler, images *imageservice.Client) DocShareHandler {
	if d, ok := h.(*docShareHandler); ok {
		d.images = images
	}
	return h
}

// Los límites por hora de la puerta pública, en memoria (plan v2, P3 y
// Pedido 4). Por **enlace + quien responde + IP**: una oficina con diez
// personas detrás de la misma IP sondeando cada 20 s son ~1800 peticiones por
// hora, y un tope sólo por IP las frenaría. El de IP queda para el abuso.
// Quien rote su llave esquiva el de (enlace, responder): para eso están el de
// (enlace, IP) y el de enlace. Los de por vida, en la base (ver el servicio).
const (
	// Leer: el árbol, el sondeo y los adjuntos. 180/h es el ritmo de 20 s.
	readPerResponderPerHour = 400
	readPerIPPerHour        = 6000
	// Sin llave (un enlace de leer): por enlace e IP, como antes.
	readPerShareIPPerHour = 600

	answerPerResponderPerHour = 60
	answerPerShareIPPerHour   = 300
	answerPerSharePerHour     = 600

	fileAnswerPerResponderPerHour = 20
	fileAnswerPerShareIPPerHour   = 60
)

// ─── Miembros ────────────────────────────────────────────────────────────────

// readableDoc: el documento de la URL, si quien pregunta puede leerlo. 404 y
// no 403, como `resolveDoc`: a quien no es de la organización no se le
// confirma que existe.
func (h *docShareHandler) readableDoc(w http.ResponseWriter, r *http.Request, orgOf func() (string, bool)) (*domain.ClaimsJWT, bool) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "no-claims")
		return nil, false
	}
	orgID, found := orgOf()
	if !found {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, false
	}
	if _, member := user.RoleInOrg(orgID); !member && !user.Superadmin {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, false
	}
	return user, true
}

// doc: el documento del nodo de la URL, con la misma valla que `GetPage`: el
// nodo existe, quien pregunta es de su organización, y el nodo tiene documento.
func (h *docShareHandler) doc(w http.ResponseWriter, r *http.Request) (*domain.Doc, *domain.ClaimsJWT, bool) {
	kind := chi.URLParam(r, "kind")
	if !domain.ValidDocOwnerKind(kind) {
		SendErrorResponse(w, http.StatusBadRequest, "Unknown document owner", "bad-kind")
		return nil, nil, false
	}
	ownerID := chi.URLParam(r, "ownerId")
	user, ok := h.readableDoc(w, r, func() (string, bool) {
		orgID, err := h.docs.OwnerOrg(domain.DocOwnerKind(kind), ownerID)
		return orgID, err == nil
	})
	if !ok {
		return nil, nil, false
	}
	d, err := h.docs.Get(domain.DocOwnerKind(kind), ownerID)
	if err != nil || d == nil {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, nil, false
	}
	return d, user, true
}

func shareError(w http.ResponseWriter, err error) {
	switch {
	case errors.Is(err, service.ErrDocShareTTL):
		SendErrorResponse(w, http.StatusBadRequest, "A link lasts 24, 168 or 720 hours", "bad-ttl")
	case isPointError(err):
		writePointError(w, err)
	case errors.Is(err, repository.ErrDocPageNotFound), errors.Is(err, repository.ErrDocShareNotFound):
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
	default:
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to share the page", err.Error())
	}
}

func (h *docShareHandler) Create(w http.ResponseWriter, r *http.Request) {
	d, user, ok := h.doc(w, r)
	if !ok {
		return
	}
	// Compartir es publicar fuera de la org: no lo hace un lector. Revocar sí
	// (ver Revoke).
	if refuseReader(w, user, d.OrgID) {
		return
	}
	req, err := ValidateRequest[domain.CreateDocShareRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	out, err := h.svc.CreateWith(d, chi.URLParam(r, "pageId"), user.UserID, req)
	if err != nil {
		shareError(w, err)
		return
	}
	SendResult(w, http.StatusCreated, domain.APIResponse[*domain.DocShareResponse]{Success: true, Data: out})
}

func (h *docShareHandler) List(w http.ResponseWriter, r *http.Request) {
	d, _, ok := h.doc(w, r)
	if !ok {
		return
	}
	out, err := h.svc.List(d, chi.URLParam(r, "pageId"))
	if err != nil {
		shareError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.DocShareResponse]{Success: true, Data: out})
}

// ListForOrg: los enlaces vivos de toda la organización (?space= para uno).
// Cualquier miembro, como leer los documentos de la org; quien no es miembro
// recibe 404 y no 403. Es un GET: un token personal lo hace sin permiso aparte,
// igual que la lista por página.
func (h *docShareHandler) ListForOrg(w http.ResponseWriter, r *http.Request) {
	orgID := chi.URLParam(r, "orgId")
	if _, ok := h.readableDoc(w, r, func() (string, bool) { return orgID, true }); !ok {
		return
	}
	out, err := h.svc.ListForOrg(orgID, r.URL.Query().Get("space"))
	if err != nil {
		shareError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.OrgDocShareResponse]{Success: true, Data: out})
}

// Revoke: cualquiera que pueda leer el documento, no sólo quien lo compartió.
// Un enlace que se filtró lo tiene que poder cerrar quien se entere primero.
// También un lector, a propósito: cerrar no cambia la documentación, y es la
// excepción que nombra `TestAReaderCannotChangeDocumentation`.
func (h *docShareHandler) Revoke(w http.ResponseWriter, r *http.Request) {
	var sh *domain.DocShare
	_, ok := h.readableDoc(w, r, func() (string, bool) {
		var err error
		sh, err = h.svc.Find(chi.URLParam(r, "id"))
		if err != nil {
			return "", false
		}
		return sh.OrgID, true
	})
	if !ok {
		return
	}
	if err := h.svc.Revoke(sh.ID); err != nil {
		shareError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

// ─── Público ─────────────────────────────────────────────────────────────────

// limitRead: el tope de lectura de la puerta pública. Con llave, por (enlace,
// quien responde) y por IP; sin ella, por (enlace, IP) y por IP.
func (h *docShareHandler) limitRead(shareID, keyHash, ip string) bool {
	if !h.limiter.allow("read-ip:"+ip, readPerIPPerHour) {
		return false
	}
	if shareID == "" {
		return true
	}
	if keyHash != "" {
		return h.limiter.allow("read-resp:"+shareID+":"+keyHash, readPerResponderPerHour)
	}
	return h.limiter.allow("read-share-ip:"+shareID+":"+ip, readPerShareIPPerHour)
}

// limitAnswer: el tope de escribir. Se cuenta antes de mirar nada más: una
// ráfaga contra un enlace caducado también gasta.
func (h *docShareHandler) limitAnswer(shareID, keyHash, ip string, withFile bool) bool {
	if withFile {
		if !h.limiter.allow("file-resp:"+shareID+":"+keyHash, fileAnswerPerResponderPerHour) ||
			!h.limiter.allow("file-share-ip:"+shareID+":"+ip, fileAnswerPerShareIPPerHour) {
			return false
		}
	}
	return h.limiter.allow("answer-resp:"+shareID+":"+keyHash, answerPerResponderPerHour) &&
		h.limiter.allow("answer-share-ip:"+shareID+":"+ip, answerPerShareIPPerHour) &&
		h.limiter.allow("answer-share:"+shareID, answerPerSharePerHour)
}

func shareIDOf(token string) string {
	id, _ := repository.VerifyDocShareLink(token)
	return id
}

func rateLimited(w http.ResponseWriter) {
	SendErrorResponse(w, http.StatusTooManyRequests, "Too many requests from here; wait a few minutes", "rate-limited")
}

// allow: el límite de lectura para una petición.
func (h *docShareHandler) allow(w http.ResponseWriter, r *http.Request, token string) bool {
	if !h.limitRead(shareIDOf(token), service.ResponderKeyHash(r.Header.Get(DocResponderHeader)), clientIP(r)) {
		rateLimited(w)
		return false
	}
	return true
}

func isPointError(err error) bool {
	_, ok := domain.AsPointError(err)
	return ok
}

// writePointError: un «no» con su motivo. El código para el cliente, la frase
// para quien mira.
func writePointError(w http.ResponseWriter, err error) {
	pe, _ := domain.AsPointError(err)
	status := http.StatusBadRequest
	switch pe.Code {
	case domain.PointErrUnknown, domain.PointErrFieldNotAllowed:
		status = http.StatusUnprocessableEntity
	case domain.PointErrTooLong:
		status = http.StatusRequestEntityTooLarge
	}
	SendErrorResponse(w, status, pe.Reason, pe.Code)
}

func publicShareError(w http.ResponseWriter, err error) {
	switch {
	case errors.Is(err, service.ErrDocShareInvalid):
		SendErrorResponse(w, http.StatusNotFound, "This link does not open anything", "share-invalid")
	case errors.Is(err, service.ErrDocShareReadOnly):
		SendErrorResponse(w, http.StatusForbidden, "This link is for reading; it does not take answers", "share-read-only")
	case errors.Is(err, service.ErrDocShareFull):
		SendErrorResponse(w, http.StatusTooManyRequests, "This link has taken all the answers it can; ask for a new one", "share-full")
	case isPointError(err):
		writePointError(w, err)
	default:
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to open the link", "share-failed")
	}
}

func (h *docShareHandler) PublicDoc(w http.ResponseWriter, r *http.Request) {
	token := r.Header.Get(DocShareHeader)
	if !h.allow(w, r, token) {
		return
	}
	out, err := h.svc.Public(token, r.Header.Get(DocResponderHeader))
	if err != nil {
		publicShareError(w, err)
		return
	}
	w.Header().Set("Cache-Control", "private, no-store")
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.PublicSharedDoc]{Success: true, Data: out})
}

// PublicActivity: el sondeo cada 20 s de quien tiene la página abierta.
func (h *docShareHandler) PublicActivity(w http.ResponseWriter, r *http.Request) {
	token := r.Header.Get(DocShareHeader)
	if !h.allow(w, r, token) {
		return
	}
	since, _ := strconv.ParseInt(r.URL.Query().Get("since"), 10, 64)
	if since < 0 {
		since = 0
	}
	out, err := h.svc.Activity(token, r.Header.Get(DocResponderHeader), since)
	if err != nil {
		publicShareError(w, err)
		return
	}
	w.Header().Set("Cache-Control", "private, no-store")
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.PublicActivity]{Success: true, Data: out})
}

// maxAnswerJSON: una respuesta sin fichero cabe de sobra en 16 KB (4000 + 2000
// caracteres de texto, el nombre y los ids).
const maxAnswerJSON = domain.MaxSharedAnswerKB << 10

// PublicRespond: contestar a un punto. JSON (≤16 KB, sin campos que no sean
// los suyos) o multipart con `file`.
func (h *docShareHandler) PublicRespond(w http.ResponseWriter, r *http.Request) {
	token := r.Header.Get(DocShareHeader)
	key := r.Header.Get(DocResponderHeader)
	keyHash := service.ResponderKeyHash(key)
	shareID := shareIDOf(token)
	ct, _, _ := mime.ParseMediaType(r.Header.Get("Content-Type"))
	withFile := ct == "multipart/form-data"
	if !h.limiter.allow("read-ip:"+clientIP(r), readPerIPPerHour) ||
		(shareID != "" && !h.limitAnswer(shareID, keyHash, clientIP(r), withFile)) {
		rateLimited(w)
		return
	}
	var (
		ans    domain.PointAnswer
		upload service.Uploader
		size   int64
		ok     bool
	)
	if withFile {
		// Antes de leer hasta 30 MB: un enlace malo o de leer no gasta la subida.
		if err := h.svc.CanAnswer(token); err != nil {
			publicShareError(w, err)
			return
		}
		if !h.readForm(w, r) {
			return
		}
		ans = domain.PointAnswer{
			PageID: r.FormValue("pageId"), Point: r.FormValue("point"), BaseHash: r.FormValue("baseHash"),
			Name: r.FormValue("name"), Body: optionalForm(r, "body"),
		}
		if upload, size, ok = h.formFile(w, r); !ok {
			return
		}
	} else {
		raw, err := io.ReadAll(io.LimitReader(r.Body, maxAnswerJSON+1))
		if err != nil {
			SendErrorResponse(w, http.StatusBadRequest, "The answer could not be read", "bad-request")
			return
		}
		if len(raw) > maxAnswerJSON {
			SendErrorResponse(w, http.StatusRequestEntityTooLarge, "The answer is larger than 16 KB", "too-large")
			return
		}
		dec := json.NewDecoder(bytes.NewReader(raw))
		dec.DisallowUnknownFields()
		if err := dec.Decode(&ans); err != nil {
			SendErrorResponse(w, http.StatusBadRequest, "The answer is not what this door takes: "+strings.TrimPrefix(err.Error(), "json: "), "bad-request")
			return
		}
	}
	out, err := h.svc.Respond(token, key, ans, size, upload)
	if err != nil {
		publicShareError(w, err)
		return
	}
	w.Header().Set("Cache-Control", "private, no-store")
	SendResult(w, http.StatusCreated, domain.APIResponse[*domain.PublicPointMessage]{Success: true, Data: out})
}

// readForm lee un formulario con fichero, con el tope de un adjunto.
func (h *docShareHandler) readForm(w http.ResponseWriter, r *http.Request) bool {
	_ = http.NewResponseController(w).SetReadDeadline(time.Now().Add(attachmentReadWindow))
	r.Body = http.MaxBytesReader(w, r.Body, maxAttachmentBytes+maxAnswerJSON)
	if err := r.ParseMultipartForm(maxAttachmentBytes); err != nil {
		SendErrorResponse(w, http.StatusRequestEntityTooLarge, "The file is larger than 30 MB or the form is broken", "too-large")
		return false
	}
	return true
}

// formFile: el `file` del formulario, listo para subir a
// `docs/<docID>/responses/` cuando el servicio haya dicho que sí.
func (h *docShareHandler) formFile(w http.ResponseWriter, r *http.Request) (service.Uploader, int64, bool) {
	file, header, err := r.FormFile("file")
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "The form has no file", "missing-file")
		return nil, 0, false
	}
	defer file.Close()
	data, err := io.ReadAll(io.LimitReader(file, maxAttachmentBytes+1))
	if err != nil || int64(len(data)) > maxAttachmentBytes {
		SendErrorResponse(w, http.StatusRequestEntityTooLarge, "The file is larger than 30 MB", "too-large")
		return nil, 0, false
	}
	if h.images == nil || !h.images.Enabled() {
		SendErrorResponse(w, http.StatusServiceUnavailable, "Files cannot be received right now", "image-service-not-configured")
		return nil, 0, false
	}
	upload := func(docID string) (*service.StoredFile, error) {
		// Sin cancelar con la petición: si quien sube corta cuando
		// image-service ya guardó, nos quedaríamos sin `Key` que borrar.
		res, err := h.images.UploadFile(context.WithoutCancel(r.Context()), header.Filename, header.Header.Get("Content-Type"), data, "docs/"+docID+"/responses")
		if err != nil {
			return nil, &domain.PointError{Code: "file-rejected", Reason: "that file type is not accepted"}
		}
		key := res.Key
		return &service.StoredFile{
			Path: key, FileName: header.Filename, ContentType: res.ContentType, Bytes: res.Bytes,
			// Sin el contexto de la petición: quien subió puede haberse ido
			// ya, y el borrado tiene que llegar igual.
			Discard: func() {
				// Sin almacén no hay forma de borrar: que se vea, no que calle.
				if h.bin == nil {
					log.Printf("doc share: a refused answer left its file in the store (no store to delete from): %s", key)
					return
				}
				// Sólo la llave: el error del SDK puede llevar el host del bucket.
				if err := h.bin.Delete(context.Background(), key); err != nil {
					log.Printf("doc share: a refused answer left its file in the store: %s", key)
				}
			},
		}, nil
	}
	return upload, int64(len(data)), true
}

func optionalForm(r *http.Request, name string) *string {
	if _, ok := r.MultipartForm.Value[name]; !ok {
		return nil
	}
	v := r.FormValue(name)
	return &v
}

func (h *docShareHandler) PublicAttachment(w http.ResponseWriter, r *http.Request) {
	token := r.Header.Get(DocShareHeader)
	if !h.allow(w, r, token) {
		return
	}
	att, err := h.svc.PublicAttachment(token, chi.URLParam(r, "attachmentId"))
	if err != nil {
		publicShareError(w, err)
		return
	}
	h.serveStored(w, r, att.Path, att.ContentType, att.FileName, false)
}

// PublicMessageAttachment: el fichero de una respuesta, sólo donde su mensaje
// se ve. Siempre como descarga, sin olfatear y en caja de arena: lo subió
// alguien sin cuenta.
func (h *docShareHandler) PublicMessageAttachment(w http.ResponseWriter, r *http.Request) {
	token := r.Header.Get(DocShareHeader)
	if !h.allow(w, r, token) {
		return
	}
	m, err := h.svc.PublicMessageAttachment(token, chi.URLParam(r, "id"))
	if err != nil {
		publicShareError(w, err)
		return
	}
	h.serveStored(w, r, *m.AttachmentPath, deref(m.AttachmentContentType), deref(m.AttachmentName), true)
}

func deref(p *string) string {
	if p == nil {
		return ""
	}
	return *p
}

// serveStored copia un fichero del almacén. `untrusted`: un adjunto de una
// respuesta de fuera va siempre con `attachment`, `nosniff` y CSP `sandbox`,
// sea del tipo que sea; la página lo baja como blob y lo pinta en un <img>.
func (h *docShareHandler) serveStored(w http.ResponseWriter, r *http.Request, path, contentType, fileName string, untrusted bool) {
	if h.store == nil || !h.store.Enabled() {
		SendErrorResponse(w, http.StatusServiceUnavailable, "Attachment storage unavailable", "store-disabled")
		return
	}
	obj, err := h.store.Get(r.Context(), path)
	if err != nil {
		SendErrorResponse(w, http.StatusBadGateway, "Failed to fetch attachment", "store-failed")
		return
	}
	defer obj.Body.Close()
	ct := obj.ContentType
	if ct == "" {
		ct = contentType
	}
	w.Header().Set("Cache-Control", "private, no-store")
	if untrusted {
		setUntrustedFileHeaders(w, ct, fileName)
	} else {
		setFileHeaders(w, ct, fileName)
	}
	if obj.Size > 0 {
		w.Header().Set("Content-Length", strconv.FormatInt(obj.Size, 10))
	}
	w.WriteHeader(http.StatusOK)
	io.Copy(w, obj.Body)
}

// setUntrustedFileHeaders: las cabeceras de un fichero que subió alguien sin
// cuenta. Una imagen conserva su tipo (la página la pinta desde un blob); todo
// lo demás va como bytes opacos.
func setUntrustedFileHeaders(w http.ResponseWriter, contentType, fileName string) {
	ct, _, _ := mime.ParseMediaType(strings.TrimSpace(contentType))
	if !strings.HasPrefix(ct, "image/") || ct == "image/svg+xml" {
		ct = "application/octet-stream"
	}
	name := strings.NewReplacer("\"", "", "\r", "", "\n", "").Replace(fileName)
	w.Header().Set("Content-Type", ct)
	w.Header().Set("X-Content-Type-Options", "nosniff")
	w.Header().Set("Content-Disposition", "attachment; filename=\""+name+"\"")
	w.Header().Set("Content-Security-Policy", "default-src 'none'; sandbox")
}
