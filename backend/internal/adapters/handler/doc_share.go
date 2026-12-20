package handler

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
	"log"
	"mime"
	"mime/multipart"
	"net/http"
	"strconv"
	"strings"
	"time"

	"github.com/go-chi/chi/v5"
	"github.com/google/uuid"

	"github.com/guz-studio/cac/backend/internal/adapters/mediacore"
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
	UpdateRoster(http.ResponseWriter, *http.Request)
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
	src     fileGetter
	putter  ObjectPutter
	media   *mediacore.Client
	limiter *ingestLimiter
}

// fileGetter: lo que servir un fichero necesita del almacén. Aparte de
// `store` para que una prueba vea las cabeceras sin un S3.
type fileGetter interface {
	Get(ctx context.Context, key string) (*mediastore.Object, error)
}

// fileDeleter: lo único que la respuesta rechazada necesita del almacén.
// Aparte de `store` para que una prueba vea que el borrado llega.
type fileDeleter interface {
	Delete(ctx context.Context, keys ...string) error
}

func NewDocShareHandler(svc *service.DocShareService, docs *service.DocService, store *mediastore.Store) DocShareHandler {
	h := &docShareHandler{svc: svc, docs: docs, store: store, limiter: newIngestLimiter()}
	if store != nil && store.Enabled() {
		h.bin, h.src, h.putter = store, store, store
	} else if store != nil {
		h.bin = store
	}
	return h
}

// WithDocShareImages configures the media-core client (and optional putter)
// for uploads on shared doc responses.
func WithDocShareImages(h DocShareHandler, media *mediacore.Client, putter ...ObjectPutter) DocShareHandler {
	if d, ok := h.(*docShareHandler); ok {
		d.media = media
		if len(putter) > 0 && putter[0] != nil {
			d.putter = putter[0]
		}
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
	case errors.Is(err, service.ErrDocShareClosed):
		SendErrorResponse(w, http.StatusConflict, "This link was revoked or has expired; create a new one", "share-closed")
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

// UpdateRoster: cambiar los nombres que se ofrecen a quien responde, sin
// tocar el enlace (command-and-control-619). Quien lo abrió o un admin de la
// organización (domain.CanEditDocShareRoster); otro miembro, 403; quien no es
// de la organización, 404 como al revocar.
func (h *docShareHandler) UpdateRoster(w http.ResponseWriter, r *http.Request) {
	var sh *domain.DocShare
	user, ok := h.readableDoc(w, r, func() (string, bool) {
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
	if refuseReader(w, user, sh.OrgID) {
		return
	}
	role, _ := user.RoleInOrg(sh.OrgID)
	if !domain.CanEditDocShareRoster(*sh, user.UserID, role, user.Superadmin) {
		SendErrorResponse(w, http.StatusForbidden,
			"Only whoever created this link or an admin of the organization changes its names", "share-not-yours")
		return
	}
	req, err := ValidateRequest[domain.UpdateDocShareRosterRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	// Sin el campo (o con null) no hay lista que poner: vaciarla en silencio
	// borraría los nombres de un enlace ya enviado. Vacía y explícita, sí vale.
	if req.Roster == nil {
		SendErrorResponse(w, http.StatusBadRequest, "The roster field is required; send [] to empty it", "roster-required")
		return
	}
	out, err := h.svc.UpdateRoster(sh.ID, req.Roster)
	if err != nil {
		shareError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.DocShareResponse]{Success: true, Data: out})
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
	case domain.PointErrTooLong, errTooManyFiles:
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
	case errors.Is(err, service.ErrDocShareUploadRate):
		SendErrorResponse(w, http.StatusTooManyRequests, "Too many files from this link in the last hour; wait a while", "upload-rate")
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
// los suyos) o multipart con uno o varios `file` (hasta 8).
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
		ans     domain.PointAnswer
		uploads []service.Uploader
		size    int64
		ok      bool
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
			Verdict: optionalForm(r, "verdict"), Choice: optionalForm(r, "choice"), AmendedText: optionalForm(r, "amendedText"),
		}
		if uploads, size, ok = h.formFiles(w, r); !ok {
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
	ans.ClientIP = clientIP(r)
	out, err := h.svc.Respond(token, key, ans, size, uploads...)
	if err != nil {
		publicShareError(w, err)
		return
	}
	w.Header().Set("Cache-Control", "private, no-store")
	SendResult(w, http.StatusCreated, domain.APIResponse[*domain.PublicPointMessage]{Success: true, Data: out})
}

// errTooManyFiles: el código de una respuesta con más ficheros de los que caben.
const errTooManyFiles = "too-many-files"

// maxFormMemory: lo que un formulario guarda en memoria al leerlo; el resto va
// a ficheros temporales.
const maxFormMemory = 8 << 20

// readForm lee un formulario con ficheros, con el tope de todos juntos. Lo
// que pasa del tope no se lee: MaxBytesReader corta antes.
func (h *docShareHandler) readForm(w http.ResponseWriter, r *http.Request) bool {
	_ = http.NewResponseController(w).SetReadDeadline(time.Now().Add(attachmentReadWindow))
	r.Body = http.MaxBytesReader(w, r.Body, domain.MaxAnswerFilesBytes+maxAnswerJSON)
	if err := r.ParseMultipartForm(maxFormMemory); err != nil {
		SendErrorResponse(w, http.StatusRequestEntityTooLarge, "The files are larger than 50 MB together or the form is broken", "too-large")
		return false
	}
	return true
}

// formFiles: los `file` del formulario, cada uno comprobado por sus bytes y
// listo para subir a `docs/<docID>/responses/` cuando el servicio haya dicho
// que sí. Todo o nada: un fichero malo tumba la respuesta antes de subir
// ninguno.
func (h *docShareHandler) formFiles(w http.ResponseWriter, r *http.Request) ([]service.Uploader, int64, bool) {
	headers := r.MultipartForm.File["file"]
	switch {
	case len(headers) == 0:
		SendErrorResponse(w, http.StatusBadRequest, "The form has no file", "missing-file")
		return nil, 0, false
	case len(headers) > domain.MaxAnswerFiles:
		SendErrorResponse(w, http.StatusRequestEntityTooLarge, "An answer takes up to 8 files", errTooManyFiles)
		return nil, 0, false
	}
	type checked struct {
		name, contentType string
		data              []byte
	}
	files := make([]checked, 0, len(headers))
	var total int64
	for _, header := range headers {
		data, err := readPart(header)
		if err != nil || int64(len(data)) > domain.MaxAnswerFileBytes {
			SendErrorResponse(w, http.StatusRequestEntityTooLarge, "A file is larger than 30 MB", "too-large")
			return nil, 0, false
		}
		total += int64(len(data))
		if total > domain.MaxAnswerFilesBytes {
			SendErrorResponse(w, http.StatusRequestEntityTooLarge, "The files are larger than 50 MB together", "too-large")
			return nil, 0, false
		}
		ct := domain.SniffAnswerFile(data)
		if ct == "" {
			SendErrorResponse(w, http.StatusUnsupportedMediaType, "Only photos (PNG, JPEG, WebP, HEIC) and PDF are accepted", "file-type")
			return nil, 0, false
		}
		files = append(files, checked{name: domain.CleanAnswerFileName(header.Filename, ct), contentType: ct, data: data})
	}
	if h.putter == nil || !h.putter.Enabled() {
		SendErrorResponse(w, http.StatusServiceUnavailable, "Files cannot be received right now", "store-disabled")
		return nil, 0, false
	}
	uploads := make([]service.Uploader, 0, len(files))
	for _, f := range files {
		uploads = append(uploads, h.storeUpload(r, f.name, f.contentType, f.data))
	}
	return uploads, total, true
}

func readPart(header *multipart.FileHeader) ([]byte, error) {
	if header.Size > domain.MaxAnswerFileBytes {
		return nil, errors.New("too large")
	}
	file, err := header.Open()
	if err != nil {
		return nil, err
	}
	defer file.Close()
	return io.ReadAll(io.LimitReader(file, domain.MaxAnswerFileBytes+1))
}

// storeUpload: la subida de un fichero ya comprobado. Al almacén va con un
// nombre aleatorio; el nombre limpio sólo se guarda para enseñarlo. Una foto
// se guarda recodificada a WebP, sin metadatos (command-and-control-629), y
// el nombre y el tipo que quedan son los de lo guardado.
func (h *docShareHandler) storeUpload(r *http.Request, name, contentType string, data []byte) service.Uploader {
	return func(docID string) (*service.StoredFile, error) {
		// Sin cancelar con la petición: si quien sube corta cuando
		// image-service ya guardó, nos quedaríamos sin `Key` que borrar.
		res, err := storeAttachment(context.WithoutCancel(r.Context()), h.media, h.putter, attachmentUpload{
			Name: uuid.NewString() + domain.AnswerFileExt(contentType), Data: data,
			Folder: "docs/" + docID + "/responses", Untrusted: true,
		})
		if err != nil {
			return nil, &domain.PointError{Code: "file-rejected", Reason: "that file type is not accepted"}
		}
		key := res.Key
		// El tipo es siempre el nuestro, nunca el que conteste image-service:
		// el de los bytes, o, para una foto, el que decidió storeAttachment
		// (WebP; el PNG ya enderezado si no se pudo comprimir; un HEIC, tal
		// cual).
		stored := contentType
		if domain.SniffImage(data) != "" {
			stored = res.ContentType
		}
		return &service.StoredFile{
			Path: key, FileName: domain.CleanAnswerFileName(name, stored), ContentType: stored, Bytes: res.Bytes,
			// Sin el contexto de la petición: quien subió puede haberse ido
			// ya, y el borrado tiene que llegar igual.
			Discard: func() { h.discard(key) },
		}, nil
	}
}

// discard borra del almacén el fichero de una respuesta rechazada.
func (h *docShareHandler) discard(key string) {
	// Sin almacén no hay forma de borrar: que se vea, no que calle.
	if h.bin == nil {
		log.Printf("doc share: a refused answer left its file in the store (no store to delete from): %s", key)
		return
	}
	// Sólo la llave: el error del SDK puede llevar el host del bucket.
	if err := h.bin.Delete(context.Background(), key); err != nil {
		log.Printf("doc share: a refused answer left its file in the store: %s", key)
	}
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
	f, err := h.svc.PublicMessageAttachment(token, chi.URLParam(r, "id"), fileIndex(r))
	if err != nil {
		publicShareError(w, err)
		return
	}
	h.serveStored(w, r, f.Path, f.ContentType, f.FileName, true)
}

// fileIndex: el `{n}` de la ruta, o 0 en la ruta de antes (`…/attachment`),
// que sigue sirviendo el primero. Algo que no es un número no abre nada.
func fileIndex(r *http.Request) int {
	raw := chi.URLParam(r, "n")
	if raw == "" {
		return 0
	}
	n, err := strconv.Atoi(raw)
	if err != nil || raw != strconv.Itoa(n) {
		return -1
	}
	return n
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
	if h.src == nil {
		SendErrorResponse(w, http.StatusServiceUnavailable, "Attachment storage unavailable", "store-disabled")
		return
	}
	obj, err := h.src.Get(r.Context(), path)
	if err != nil {
		SendErrorResponse(w, http.StatusBadGateway, "Failed to fetch attachment", "store-failed")
		return
	}
	defer obj.Body.Close()
	// Uno de fuera va con el tipo que dijeron sus bytes al subir, nunca con
	// el que guarde el almacén.
	ct := obj.ContentType
	if untrusted || ct == "" {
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
// cuenta. Una imagen o un PDF conservan su tipo (verificado por sus bytes al
// subir; la página pinta la imagen desde un blob); todo lo demás va como
// bytes opacos.
func setUntrustedFileHeaders(w http.ResponseWriter, contentType, fileName string) {
	ct, _, _ := mime.ParseMediaType(strings.TrimSpace(contentType))
	if (!strings.HasPrefix(ct, "image/") || ct == "image/svg+xml") && ct != "application/pdf" {
		ct = "application/octet-stream"
	}
	name := strings.NewReplacer("\"", "", "\r", "", "\n", "").Replace(fileName)
	w.Header().Set("Content-Type", ct)
	w.Header().Set("X-Content-Type-Options", "nosniff")
	w.Header().Set("Content-Disposition", "attachment; filename=\""+name+"\"")
	w.Header().Set("Content-Security-Policy", "default-src 'none'; sandbox")
}
