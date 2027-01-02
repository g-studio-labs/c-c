package handler

import (
	"errors"
	"io"
	"net/http"
	"strconv"
	"strings"
	"time"

	"github.com/go-chi/chi/v5"
	"github.com/google/uuid"
	"github.com/guz-studio/cac/backend/internal/adapters/mediacore"
	"github.com/guz-studio/cac/backend/internal/adapters/mediastore"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

type DocHandler interface {
	Coverage(http.ResponseWriter, *http.Request)
	Get(w http.ResponseWriter, r *http.Request)
	Save(w http.ResponseWriter, r *http.Request)
	SaveTab(w http.ResponseWriter, r *http.Request)
	Index(w http.ResponseWriter, r *http.Request)
	Patch(w http.ResponseWriter, r *http.Request)
	Versions(w http.ResponseWriter, r *http.Request)
	AddDecision(w http.ResponseWriter, r *http.Request)
	GetDecision(w http.ResponseWriter, r *http.Request)
	LinkDecision(w http.ResponseWriter, r *http.Request)
	UnlinkDecision(w http.ResponseWriter, r *http.Request)
	Sections(w http.ResponseWriter, r *http.Request)
	Pages(w http.ResponseWriter, r *http.Request)
	RequestReview(w http.ResponseWriter, r *http.Request)
	RequestChanges(w http.ResponseWriter, r *http.Request)
	AppendTab(w http.ResponseWriter, r *http.Request)
	Restore(w http.ResponseWriter, r *http.Request)
	UploadAttachment(w http.ResponseWriter, r *http.Request)
	DeleteAttachment(w http.ResponseWriter, r *http.Request)
	RawAttachment(w http.ResponseWriter, r *http.Request)
	ZipAttachment(w http.ResponseWriter, r *http.Request)
	ZipAttachmentEntry(w http.ResponseWriter, r *http.Request)

	// Páginas (ver doc_page.go).
	PageTree(w http.ResponseWriter, r *http.Request)
	CreatePage(w http.ResponseWriter, r *http.Request)
	GetPage(w http.ResponseWriter, r *http.Request)
	SavePage(w http.ResponseWriter, r *http.Request)
	AppendPage(w http.ResponseWriter, r *http.Request)
	MovePage(w http.ResponseWriter, r *http.Request)
	TrashPage(w http.ResponseWriter, r *http.Request)
	RestorePage(w http.ResponseWriter, r *http.Request)
	PageVersions(w http.ResponseWriter, r *http.Request)
	RestorePageVersion(w http.ResponseWriter, r *http.Request)
}

type docHandler struct {
	svc   *service.DocService
	media *mediacore.Client
	store *mediastore.Store
}

func NewDocHandler(svc *service.DocService, media *mediacore.Client, store *mediastore.Store) DocHandler {
	return &docHandler{svc: svc, media: media, store: store}
}

// resolveOwner validates the {kind}/{id} pair in the URL and checks the caller
// belongs to the owning org. Outsiders get 404, never 403 — the same anti-IDOR
// rule the task endpoints follow.
func (h *docHandler) resolveOwner(w http.ResponseWriter, r *http.Request) (domain.DocOwnerKind, string, string, bool) {
	kind := chi.URLParam(r, "kind")
	id := chi.URLParam(r, "ownerId")
	if !domain.ValidDocOwnerKind(kind) {
		SendErrorResponse(w, http.StatusBadRequest, "Unknown document owner", "bad-kind")
		return "", "", "", false
	}
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "no-claims")
		return "", "", "", false
	}
	orgID, err := h.svc.OwnerOrg(domain.DocOwnerKind(kind), id)
	if err != nil {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return "", "", "", false
	}
	if _, member := user.RoleInOrg(orgID); !member && !user.Superadmin {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return "", "", "", false
	}
	return domain.DocOwnerKind(kind), id, orgID, true
}

// resolveOwnerToWrite: resolveOwner, y además que quien llama pueda cambiar
// documentación en esa org. Ver refuseReader.
func (h *docHandler) resolveOwnerToWrite(w http.ResponseWriter, r *http.Request) (domain.DocOwnerKind, string, string, bool) {
	kind, id, orgID, ok := h.resolveOwner(w, r)
	if !ok {
		return "", "", "", false
	}
	if user, _ := currentUser(r); refuseReader(w, user, orgID) {
		return "", "", "", false
	}
	return kind, id, orgID, true
}

// refuseReader contesta 403 a un lector que intenta cambiar documentación, y
// dice que lo es. Va **después** de la pertenencia: a quien no es de la org se
// le sigue contestando 404, sin confirmarle que el nodo existe.
//
// El rol sale de los claims, que para un token personal se leen de la base en
// cada petición (`TokenService.Authenticate`): el token de un lector es un
// lector aunque lleve `docs:write`. Hasta el 25-nov-2026 sólo se miraba la
// pertenencia, y un lector escribía con un token o con la app de Tauri, que no
// le esconde los botones (command-and-control-392).
// → Guardián: `http.TestAReaderCannotChangeDocumentation`, que recorre las rutas.
func refuseReader(w http.ResponseWriter, user *domain.ClaimsJWT, orgID string) bool {
	if user == nil {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "no-claims")
		return true
	}
	if user.Superadmin {
		return false
	}
	if role, _ := user.RoleInOrg(orgID); role.CanWrite() {
		return false
	}
	SendErrorResponse(w, http.StatusForbidden,
		"A reader can read this documentation but not change it", "viewer-read-only")
	return true
}

// writableDoc: lo mismo para las rutas por id de documento, que sólo escriben
// (los adjuntos; leer uno va por RawAttachment).
func (h *docHandler) writableDoc(w http.ResponseWriter, r *http.Request) (*domain.Doc, bool) {
	d, ok := h.resolveDoc(w, r)
	if !ok {
		return nil, false
	}
	if user, _ := currentUser(r); refuseReader(w, user, d.OrgID) {
		return nil, false
	}
	return d, true
}

// resolveDoc is the same check for routes addressed by document id.
func (h *docHandler) resolveDoc(w http.ResponseWriter, r *http.Request) (*domain.Doc, bool) {
	d, err := h.svc.FindByID(chi.URLParam(r, "id"))
	if err != nil {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, false
	}
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "no-claims")
		return nil, false
	}
	if _, member := user.RoleInOrg(d.OrgID); !member && !user.Superadmin {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, false
	}
	return d, true
}

type docResponse struct {
	Doc *domain.Doc `json:"doc"`
	// La organización del nodo, **aunque todavía no tenga documento** —y
	// entonces `Doc` es nil y no hay otro sitio de donde sacarla—. La app la
	// necesita para no pintar el documento de una org dentro de otra, y para
	// cambiar a la suya cuando se llega por un enlace.
	OrgID string `json:"orgId,omitempty"`
	// Siempre las cuatro, también las vacías: la pantalla las pinta todas y una
	// que faltara la obligaría a inventarla.
	Tabs []domain.DocTab `json:"tabs"`
	// El registro va con el documento y no en su propia petición: es una de las
	// cuatro pestañas, y quien abre el documento va a verla igual que las otras.
	Decisions   []domain.Decision      `json:"decisions"`
	Attachments []domain.DocAttachment `json:"attachments"`
	// Recorded: al apuntar una decisión, cuál quedó. Si ya estaba apuntada
	// desde esa misma fuente de fuera (`Decision.SourceURL`), es la que había
	// —que puede vivir en otro documento— y lo dice.
	Recorded *domain.Decision `json:"recorded,omitempty"`
}

// nuevaRespuesta: listas vacías y no `null`, para que el cliente no las invente.
func nuevaRespuesta(d *domain.Doc) docResponse {
	return docResponse{
		Doc: d, Tabs: []domain.DocTab{},
		Decisions: []domain.Decision{}, Attachments: []domain.DocAttachment{},
	}
}

// completa rellena el documento entero. Un fallo al leer una parte no tumba la
// respuesta: se devuelve lo que sí se pudo leer.
func (h *docHandler) completa(doc *domain.Doc) docResponse {
	out := nuevaRespuesta(doc)
	if doc == nil {
		return out
	}
	if tabs, err := h.svc.Tabs(doc.ID); err == nil {
		out.Tabs = tabs
	}
	if ds, err := h.svc.Decisions(doc.ID); err == nil {
		out.Decisions = ds
	}
	if atts, err := h.svc.Attachments(doc.ID); err == nil {
		out.Attachments = atts
	}
	return out
}

func (h *docHandler) Get(w http.ResponseWriter, r *http.Request) {
	kind, id, orgID, ok := h.resolveOwner(w, r)
	if !ok {
		return
	}
	d, err := h.svc.Get(kind, id)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to load the document", err.Error())
		return
	}
	// A node without a document is normal: answer with an empty one so the client
	// renders the same editor instead of special-casing "not created yet".
	out := h.completa(d)
	out.OrgID = orgID
	SendResult(w, http.StatusOK, domain.APIResponse[docResponse]{Success: true, Data: out})
}

// SaveTab guarda una sola sección.
func (h *docHandler) SaveTab(w http.ResponseWriter, r *http.Request) {
	kind, id, orgID, ok := h.resolveOwnerToWrite(w, r)
	if !ok {
		return
	}
	key := chi.URLParam(r, "tab")
	if !domain.IsDocTabKey(key) {
		SendErrorResponse(w, http.StatusBadRequest, "Unknown section", "bad-doc-tab")
		return
	}
	req, err := ValidateRequest[domain.SaveDocRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	user, _ := currentUser(r)
	doc, err := h.svc.SaveTabRenaming(orgID, kind, id, domain.DocTabKey(key), req.Body, user.UserID, req.BaseHash, req.SectionRenames)
	if errors.Is(err, service.ErrDocBodyTooLong) {
		SendErrorResponse(w, http.StatusRequestEntityTooLarge, "This text is too long", "body-too-large")
		return
	}
	if errors.Is(err, service.ErrDocConflict) {
		// 409 con el documento entero dentro: quien llama necesita el cuerpo
		// actual y su hash para fundir, y hacerle pedirlo aparte es un viaje más
		// en el que puede volver a cambiar.
		d, _ := h.svc.Get(kind, id)
		SendResult(w, http.StatusConflict, domain.APIResponse[docResponse]{
			Success: false, Error: "doc-conflict", Data: h.completa(d),
		})
		return
	}
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to save the document", err.Error())
		return
	}
	out := h.completa(doc)
	SendResult(w, http.StatusOK, domain.APIResponse[docResponse]{Success: true, Data: out})
}

// AppendTab añade al final de una sección, sin pisar a quien la esté editando.
func (h *docHandler) AppendTab(w http.ResponseWriter, r *http.Request) {
	kind, id, orgID, ok := h.resolveOwnerToWrite(w, r)
	if !ok {
		return
	}
	key := chi.URLParam(r, "tab")
	if !domain.IsDocTabKey(key) {
		SendErrorResponse(w, http.StatusBadRequest, "Unknown section", "bad-doc-tab")
		return
	}
	req, err := ValidateRequest[domain.SaveDocRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	user, _ := currentUser(r)
	doc, err := h.svc.AppendTab(orgID, kind, id, domain.DocTabKey(key), req.Section, req.Body, user.UserID)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to save the document", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[docResponse]{Success: true, Data: h.completa(doc)})
}

// RequestReview deja pedida la revisión de un documento y avisa a quien puede
// firmarla (#92). Pedir no es firmar: esto lo puede hacer un token.
func (h *docHandler) RequestReview(w http.ResponseWriter, r *http.Request) {
	kind, id, orgID, ok := h.resolveOwnerToWrite(w, r)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.ReviewRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	user, _ := currentUser(r)
	d, err := h.svc.RequestReview(orgID, kind, id, user.UserID, domain.ViaFrom(r.Context()), req)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to request a review", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.Doc]{Success: true, Data: d})
}

// RequestChanges: el otro veredicto de una revisión, «corrige esto», con nota
// obligatoria (command-and-control-616). Lo da una persona en su sesión, como
// la firma: ver DocChangesRequester. Un token llega hasta aquí (la ruta está
// en la tabla de scopes con docs:manage) para oír el motivo.
func (h *docHandler) RequestChanges(w http.ResponseWriter, r *http.Request) {
	kind, id, orgID, ok := h.resolveOwnerToWrite(w, r)
	if !ok {
		return
	}
	user, _ := currentUser(r)
	switch err := domain.DocChangesRequester(user); {
	case errors.Is(err, domain.ErrChangesNeedAPerson):
		SendErrorResponse(w, http.StatusForbidden,
			"Changes are requested by a person in the app, not by a token", "changes-needs-a-person")
		return
	case err != nil:
		SendErrorResponse(w, http.StatusForbidden,
			"Only a superadmin can request changes on a document", "changes-needs-superadmin")
		return
	}
	req, err := ValidateRequest[domain.ChangesRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Say what to change", "changes-need-a-note")
		return
	}
	d, err := h.svc.RequestChanges(orgID, kind, id, user.UserID, req)
	if errors.Is(err, service.ErrChangesNeedANote) {
		SendErrorResponse(w, http.StatusBadRequest, "Say what to change", "changes-need-a-note")
		return
	}
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to request changes", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.Doc]{Success: true, Data: d})
}

// AddDecision apunta una decisión en el registro de un documento.
// decisionResponse: una entrada del registro y el nodo del que es, para que
// quien la lee por su id sepa de qué documento sale.
type decisionResponse struct {
	Decision  *domain.Decision    `json:"decision"`
	OwnerKind domain.DocOwnerKind `json:"ownerKind"`
	OwnerID   string              `json:"ownerId"`
	OrgID     string              `json:"orgId"`
}

// GetDecision: una decisión suelta, con su cuerpo. Hasta el 22-oct-2026 no
// había forma de leer una: el MCP recortaba el registro a títulos y la
// búsqueda no las indexaba, así que lo que `record_decision` escribía «para
// leerse dentro de un año» no lo leía nadie. Quien no es de su organización
// recibe 404, como con el documento.
func (h *docHandler) GetDecision(w http.ResponseWriter, r *http.Request) {
	d, doc, ok := h.decisionHere(w, r)
	if !ok {
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[decisionResponse]{Success: true, Data: decisionResponse{
		Decision: d, OwnerKind: doc.OwnerKind, OwnerID: doc.OwnerID, OrgID: doc.OrgID,
	}})
}

// decisionHere: la decisión de la ruta, si quien llama es de su org. Si no,
// 404, como con el documento.
func (h *docHandler) decisionHere(w http.ResponseWriter, r *http.Request) (*domain.Decision, *domain.Doc, bool) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "no-claims")
		return nil, nil, false
	}
	d, err := h.svc.Decision(chi.URLParam(r, "id"))
	if err != nil || d == nil {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, nil, false
	}
	doc, err := h.svc.FindByID(d.DocID)
	if err != nil || doc == nil {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, nil, false
	}
	if _, member := user.RoleInOrg(doc.OrgID); !member && !user.Superadmin {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, nil, false
	}
	return d, doc, true
}

// LinkDecision enlaza una decisión que ya existe a tareas o secciones de su
// org (command-and-control-91). Contesta con la decisión, ya con sus enlaces.
func (h *docHandler) LinkDecision(w http.ResponseWriter, r *http.Request) {
	d, doc, ok := h.decisionHere(w, r)
	if !ok {
		return
	}
	if user, _ := currentUser(r); refuseReader(w, user, doc.OrgID) {
		return
	}
	req, err := ValidateRequest[domain.DecisionLinksRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	user, _ := currentUser(r)
	if err := h.svc.LinkDecision(d.ID, doc.OrgID, user.UserID, domain.ViaFrom(r.Context()), req); err != nil {
		if errors.Is(err, service.ErrDecisionLinkNotHere) {
			SendErrorResponse(w, http.StatusBadRequest,
				"A task or section to link is not in this organization", "decision-link-not-here")
			return
		}
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to link the decision", err.Error())
		return
	}
	h.sendDecision(w, d.ID, doc)
}

// UnlinkDecision quita un enlace. No lo borra: lo marca (ver DecisionLink).
func (h *docHandler) UnlinkDecision(w http.ResponseWriter, r *http.Request) {
	d, doc, ok := h.decisionHere(w, r)
	if !ok {
		return
	}
	if user, _ := currentUser(r); refuseReader(w, user, doc.OrgID) {
		return
	}
	user, _ := currentUser(r)
	if err := h.svc.UnlinkDecision(d.ID, chi.URLParam(r, "linkId"), user.UserID); err != nil {
		if errors.Is(err, repository.ErrDecisionLinkNotFound) {
			SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
			return
		}
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to unlink the decision", err.Error())
		return
	}
	h.sendDecision(w, d.ID, doc)
}

func (h *docHandler) sendDecision(w http.ResponseWriter, id string, doc *domain.Doc) {
	d, err := h.svc.Decision(id)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to read the decision", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[decisionResponse]{Success: true, Data: decisionResponse{
		Decision: d, OwnerKind: doc.OwnerKind, OwnerID: doc.OwnerID, OrgID: doc.OrgID,
	}})
}

// Sections busca secciones de una org por su título, para enlazarlas a una
// decisión (`?orgId=&q=`).
func (h *docHandler) Sections(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "no-claims")
		return
	}
	orgID := r.URL.Query().Get("orgId")
	if orgID == "" {
		SendErrorResponse(w, http.StatusBadRequest, "orgId is required", "no-org")
		return
	}
	// Not even a superadmin: a personal token copies Superadmin, and nobody
	// reads an org they do not belong to (command-and-control-698).
	if _, member := user.RoleInOrg(orgID); !member {
		SendResult(w, http.StatusOK, domain.APIResponse[[]domain.DocSectionHit]{Success: true, Data: []domain.DocSectionHit{}})
		return
	}
	hits, err := h.svc.SearchSections(orgID, r.URL.Query().Get("q"))
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to search sections", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.DocSectionHit]{Success: true, Data: hits})
}

// Pages searches or resolves non-deleted documentation pages in one organization
// (?orgId=&q=&ids=&limit=). Non-members always receive an empty slice.
func (h *docHandler) Pages(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "no-claims")
		return
	}
	orgID := r.URL.Query().Get("orgId")
	if orgID == "" {
		SendErrorResponse(w, http.StatusBadRequest, "orgId is required", "no-org")
		return
	}
	if _, member := user.RoleInOrg(orgID); !member {
		SendResult(w, http.StatusOK, domain.APIResponse[[]domain.DocPageHit]{Success: true, Data: []domain.DocPageHit{}})
		return
	}
	var ids []string
	for _, raw := range strings.Split(r.URL.Query().Get("ids"), ",") {
		if id := strings.TrimSpace(raw); id != "" {
			ids = append(ids, id)
		}
	}
	if id := strings.TrimSpace(r.URL.Query().Get("id")); id != "" {
		ids = append(ids, id)
	}
	limit, _ := strconv.Atoi(r.URL.Query().Get("limit"))
	hits, err := h.svc.SearchPages(orgID, r.URL.Query().Get("q"), ids, limit)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to search pages", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.DocPageHit]{Success: true, Data: hits})
}

func (h *docHandler) AddDecision(w http.ResponseWriter, r *http.Request) {
	kind, id, orgID, ok := h.resolveOwnerToWrite(w, r)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.DecisionRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	user, _ := currentUser(r)
	// `via` viene de la cabecera que pone el MCP, así que la entrada queda
	// marcada como transcrita por un agente. Ver `Decision.Via`.
	recorded, err := h.svc.AddDecision(orgID, kind, id, user.UserID, "", domain.ViaFrom(r.Context()), req)
	if err != nil {
		if errors.Is(err, service.ErrDecisionUnaddressed) {
			SendErrorResponse(w, http.StatusBadRequest, "A decision needs somewhere to come back to", "decision-no-origin")
			return
		}
		if errors.Is(err, service.ErrDecisionOriginNotHere) {
			SendErrorResponse(w, http.StatusBadRequest,
				"That task does not exist in this organization", "decision-origin-not-here")
			return
		}
		if errors.Is(err, service.ErrDecisionLinkNotHere) {
			SendErrorResponse(w, http.StatusBadRequest,
				"A task or section to link is not in this organization", "decision-link-not-here")
			return
		}
		if errors.Is(err, service.ErrDecisionSupersedesNotHere) {
			SendErrorResponse(w, http.StatusBadRequest,
				"The decision to supersede is not in this organization", "decision-supersedes-not-here")
			return
		}
		if errors.Is(err, service.ErrDecisionAlreadySuperseded) {
			SendErrorResponse(w, http.StatusBadRequest,
				"That decision was already superseded; name the one that replaced it", "decision-already-superseded")
			return
		}
		var noEsta *service.ErrNoSuchColleague
		if errors.As(err, &noEsta) {
			// El mensaje trae la lista de a quién sí se puede nombrar: sin ella,
			// quien llama se queda probando variantes del mismo nombre.
			SendErrorResponse(w, http.StatusBadRequest, noEsta.Error(), "no-such-colleague")
			return
		}
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to record the decision", err.Error())
		return
	}
	d, _ := h.svc.Get(kind, id)
	out := h.completa(d)
	out.Recorded = recorded
	SendResult(w, http.StatusCreated, domain.APIResponse[docResponse]{Success: true, Data: out})
}

// Versions lista el historial de una sección.
func (h *docHandler) Versions(w http.ResponseWriter, r *http.Request) {
	kind, id, _, ok := h.resolveOwner(w, r)
	if !ok {
		return
	}
	key := r.URL.Query().Get("tab")
	if !domain.IsDocTabKey(key) {
		SendErrorResponse(w, http.StatusBadRequest, "Unknown section", "bad-doc-tab")
		return
	}
	d, err := h.svc.Get(kind, id)
	// Un nodo sin documento no es un error: todavía no se ha escrito nada, así
	// que el historial está vacío y ésa es la respuesta correcta.
	if err != nil || d == nil {
		SendResult(w, http.StatusOK, domain.APIResponse[[]domain.DocVersion]{Success: true, Data: []domain.DocVersion{}})
		return
	}
	vs, err := h.svc.Versions(d.ID, domain.DocTabKey(key))
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to load the history", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.DocVersion]{Success: true, Data: vs})
}

// Restore devuelve una sección a un estado anterior.
func (h *docHandler) Restore(w http.ResponseWriter, r *http.Request) {
	kind, id, orgID, ok := h.resolveOwnerToWrite(w, r)
	if !ok {
		return
	}
	d, err := h.svc.Get(kind, id)
	if err != nil || d == nil {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return
	}
	user, _ := currentUser(r)
	doc, err := h.svc.Restore(orgID, kind, id, d.ID, chi.URLParam(r, "versionId"), user.UserID)
	if err != nil {
		SendErrorResponse(w, http.StatusNotFound, "That version is not part of this document", "bad-doc-version")
		return
	}
	out := h.completa(doc)
	SendResult(w, http.StatusOK, domain.APIResponse[docResponse]{Success: true, Data: out})
}

// Patch cambia lo que rodea al documento: responsable, revisión y línea fijada.
//
// Aparte del guardado del texto a propósito. Marcar revisado es un gesto de un
// clic sobre algo que no se ha tocado, y meterlo en la misma llamada que el
// cuerpo obligaría a mandar el markdown entero para decir «sigue siendo verdad».
func (h *docHandler) Patch(w http.ResponseWriter, r *http.Request) {
	kind, id, orgID, ok := h.resolveOwnerToWrite(w, r)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.PatchDocRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	user, _ := currentUser(r)
	// Firmar una revisión no es editar.
	//
	// El chip de frescura vale porque hay **una persona** detrás diciendo «lo he
	// mirado y sigue funcionando». Si lo pudiera firmar cualquiera que pase por
	// aquí —incluido un agente con el token de su dueño— el campo pasaría a decir
	// «alguien tocó esto», que ya lo dice la fecha de modificación.
	//
	// Superadmin mientras no haya rol de admin de organización, que es el dueño
	// natural de esta firma. Los demás campos del PATCH no cambian.
	//
	// Y una persona **en su sesión**, no un token: ver DocReviewSigner.
	if domain.DocPatchSignsAReview(req) {
		switch err := domain.DocReviewSigner(user); {
		case errors.Is(err, domain.ErrReviewNeedsAPerson):
			SendErrorResponse(w, http.StatusForbidden,
				"A review is signed by a person in the app, not by a token", "reviewed-needs-a-person")
			return
		case err != nil:
			SendErrorResponse(w, http.StatusForbidden,
				"Only a superadmin can mark a document reviewed", "reviewed-needs-superadmin")
			return
		}
	}
	d, err := h.svc.Patch(orgID, kind, id, user.UserID, req)
	var noEsta *service.ErrNoSuchColleague
	if errors.As(err, &noEsta) {
		SendErrorResponse(w, http.StatusBadRequest, noEsta.Error(), "no-such-colleague")
		return
	}
	if errors.Is(err, service.ErrNotAColleague) {
		SendErrorResponse(w, http.StatusBadRequest, "That person is not in this organization", "not-a-colleague")
		return
	}
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to save the document", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.Doc]{Success: true, Data: d})
}

func (h *docHandler) Save(w http.ResponseWriter, r *http.Request) {
	kind, id, orgID, ok := h.resolveOwnerToWrite(w, r)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.SaveDocRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	user, _ := currentUser(r)
	d, err := h.svc.Save(orgID, kind, id, req.Body, user.UserID)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to save the document", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.Doc]{Success: true, Data: d})
}

// Index lists which nodes of an org carry a document, so the navigator can mark
// them without loading every body.
func (h *docHandler) Index(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "no-claims")
		return
	}
	orgID := r.URL.Query().Get("orgId")
	if orgID == "" {
		SendErrorResponse(w, http.StatusBadRequest, "orgId is required", "no-org")
		return
	}
	if _, member := user.RoleInOrg(orgID); !member && !user.Superadmin {
		SendResult(w, http.StatusOK, domain.APIResponse[map[string]domain.DocMark]{Success: true, Data: map[string]domain.DocMark{}})
		return
	}
	have, err := h.svc.HasDoc(orgID)
	if err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to list documents", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[map[string]domain.DocMark]{Success: true, Data: have})
}

func (h *docHandler) UploadAttachment(w http.ResponseWriter, r *http.Request) {
	d, ok := h.writableDoc(w, r)
	if !ok {
		return
	}
	if h.store == nil || !h.store.Enabled() {
		SendErrorResponse(w, http.StatusServiceUnavailable, "Attachments unavailable", "store-disabled")
		return
	}
	if err := http.NewResponseController(w).SetReadDeadline(time.Now().Add(attachmentReadWindow)); err != nil {
		lg.Warn("doc attachment upload: could not extend read deadline: " + err.Error())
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
	res, err := storeAttachment(r.Context(), h.media, h.store, attachmentUpload{Name: header.Filename, Data: data, Folder: "docs/" + d.ID})
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Upload rejected", err.Error())
		return
	}

	att := &domain.DocAttachment{
		DocID:       d.ID,
		Path:        res.Key,
		FileName:    res.FileName,
		ContentType: res.ContentType,
		Bytes:       res.Bytes,
		UploadedBy:  user.UserID,
	}
	// Mint the id first: the stored URL embeds it, and letting anything else
	// assign it later would point the URL at a row that doesn't exist.
	att.ID = uuid.NewString()
	att.URL = domain.DocAttachmentRef(d.ID, att.ID)
	if err := h.svc.AddAttachment(att); err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to record attachment", err.Error())
		return
	}
	SendResult(w, http.StatusCreated, domain.APIResponse[*domain.DocAttachment]{Success: true, Data: att})
}

func (h *docHandler) DeleteAttachment(w http.ResponseWriter, r *http.Request) {
	d, ok := h.writableDoc(w, r)
	if !ok {
		return
	}
	att, err := h.svc.FindAttachment(chi.URLParam(r, "attachmentId"))
	if err != nil || att.DocID != d.ID {
		SendErrorResponse(w, http.StatusNotFound, "Attachment not found", "not-found")
		return
	}
	if err := h.svc.DeleteAttachment(att.ID); err != nil {
		SendErrorResponse(w, http.StatusInternalServerError, "Failed to delete attachment", err.Error())
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[any]{Success: true, Message: "Attachment deleted"})
}

func (h *docHandler) resolveAuthorizedAttachment(w http.ResponseWriter, r *http.Request) (*domain.DocAttachment, bool) {
	att, err := h.svc.FindAttachment(chi.URLParam(r, "attachmentId"))
	if err != nil || att.DocID != chi.URLParam(r, "id") {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, false
	}
	d, err := h.svc.FindByID(att.DocID)
	if err != nil {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, false
	}
	if !attachmentViewer(r, d.OrgID) {
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
		return nil, false
	}
	return att, true
}

// RawAttachment streams the bytes. Lives outside the JWT group for the same
// reason the task one does: an <img> can't set an Authorization header, so the
// token is accepted from the query string too.
func (h *docHandler) RawAttachment(w http.ResponseWriter, r *http.Request) {
	att, ok := h.resolveAuthorizedAttachment(w, r)
	if !ok {
		return
	}
	if h.store == nil || !h.store.Enabled() {
		SendErrorResponse(w, http.StatusServiceUnavailable, "Attachment storage unavailable", "store-disabled")
		return
	}

	obj, err := h.store.Get(r.Context(), att.Path)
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
	// Tipo, disposición y nosniff, en un solo sitio: ver setFileHeaders.
	setFileHeaders(w, ct, att.FileName)
	if obj.Size > 0 {
		w.Header().Set("Content-Length", strconv.FormatInt(obj.Size, 10))
	}
	w.WriteHeader(http.StatusOK)
	io.Copy(w, obj.Body)
}

func (h *docHandler) ZipAttachment(w http.ResponseWriter, r *http.Request) {
	att, ok := h.resolveAuthorizedAttachment(w, r)
	if !ok {
		return
	}
	serveZipListing(w, r, h.store, att.Path, att.FileName, defaultZipLimits)
}

func (h *docHandler) ZipAttachmentEntry(w http.ResponseWriter, r *http.Request) {
	att, ok := h.resolveAuthorizedAttachment(w, r)
	if !ok {
		return
	}
	serveZipEntry(w, r, h.store, att.Path, defaultZipLimits)
}
