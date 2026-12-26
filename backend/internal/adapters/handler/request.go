package handler

import (
	"errors"
	"net/http"
	"strconv"
	"strings"
	"time"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// RequestHandler: los pedidos de los agentes a una persona («Por atender»,
// command-and-control-500/504). Todo pide ser de la organización del pedido;
// quien no lo es recibe 404, como en las tareas. Escribir pide poder escribir
// en ella, y contestar, además, ser la persona a quien se le pidió.
type RequestHandler struct {
	svc *service.RequestService
	pcs *service.LinkedPCService
}

// WithLinkedPC lets the card ask questions.
func (h *RequestHandler) WithLinkedPC(pcs *service.LinkedPCService) *RequestHandler {
	h.pcs = pcs
	return h
}

// Reopen: POST /api/v1/requests/{id}/reopen. Only the person it was asked of.
func (h *RequestHandler) Reopen(w http.ResponseWriter, r *http.Request) {
	q, user, ok := h.request(w, r, false)
	if !ok {
		return
	}
	v, err := h.svc.Reopen(q, user.UserID)
	if err != nil {
		agentRequestError(w, err)
		return
	}
	sendRequest(w, http.StatusOK, v)
}

// Keep: POST /api/v1/requests/{id}/keep, «it is still needed».
func (h *RequestHandler) Keep(w http.ResponseWriter, r *http.Request) {
	q, user, ok := h.request(w, r, false)
	if !ok {
		return
	}
	v, err := h.svc.Keep(q, user.UserID)
	if err != nil {
		agentRequestError(w, err)
		return
	}
	sendRequest(w, http.StatusOK, v)
}

// SourceCheck: POST /api/v1/requests/{id}/source-check {verdict, what, session}.
func (h *RequestHandler) SourceCheck(w http.ResponseWriter, r *http.Request) {
	q, user, ok := h.request(w, r, true)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.SourceCheckRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	v, err := h.svc.CheckSources(q, user.UserID, req)
	if err != nil {
		agentRequestError(w, err)
		return
	}
	sendRequest(w, http.StatusOK, v)
}

// Ask: POST /api/v1/requests/{id}/questions {text}. From the person's app only:
// a session does not ask itself.
func (h *RequestHandler) Ask(w http.ResponseWriter, r *http.Request) {
	q, user, ok := h.request(w, r, false)
	if !ok {
		return
	}
	if fromSession(r, user) || h.pcs == nil {
		SendErrorResponse(w, http.StatusForbidden, "Questions are asked from the app.", "request-ask-person")
		return
	}
	req, err := ValidateRequest[domain.AskRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	v, err := h.svc.Ask(h.pcs, q, user.UserID, req.Text)
	if err != nil {
		agentRequestError(w, err)
		return
	}
	sendRequest(w, http.StatusOK, v)
}

func NewRequestHandler(svc *service.RequestService) *RequestHandler {
	return &RequestHandler{svc: svc}
}

func agentRequestError(w http.ResponseWriter, err error) {
	var colleague *service.ErrNoSuchColleague
	switch {
	case errors.Is(err, repository.ErrRequestNotFound), errors.Is(err, service.ErrRequestTask):
		SendErrorResponse(w, http.StatusNotFound, "Not found", "not-found")
	case errors.Is(err, domain.ErrNotRetired):
		SendErrorResponse(w, http.StatusConflict, "Only what cac withdrew on its own can be reopened.", "request-not-retired")
	case errors.Is(err, domain.ErrSourcesMissing):
		SendErrorResponse(w, http.StatusBadRequest,
			"A question to a client says where you looked first: sources [{kind: thread|hub|cerebro|cac, name, url, date, found}].", "request-sources-missing")
	case errors.Is(err, domain.ErrSourceInvalid):
		SendErrorResponse(w, http.StatusBadRequest,
			"Each source has a kind (thread, hub, cerebro, cac) and a name; a check has verdict PASA or FALLA, what and session.", "request-source-invalid")
	case errors.Is(err, domain.ErrSourceCheckOwn):
		SendErrorResponse(w, http.StatusConflict, "The session that wrote the request does not check its own sources.", "source-check-own")
	case errors.Is(err, domain.ErrSealStale):
		SendErrorResponse(w, http.StatusConflict,
			"Something arrived after the sources were checked: read it, update the request if needed and have it checked again.", "source-check-stale")
	case errors.Is(err, service.ErrNoLinkedPC):
		SendErrorResponse(w, http.StatusConflict, "No computer is linked in «Mi PC».", "no-linked-pc")
	case errors.Is(err, domain.ErrRequestDuplicate):
		SendErrorResponse(w, http.StatusConflict, err.Error(), "request-duplicate")
	case errors.Is(err, domain.ErrRequestNotRead):
		SendErrorResponse(w, http.StatusBadRequest,
			"context.checked says what you read before asking: the destination thread or page and the task.", "request-destination-not-read")
	case errors.Is(err, domain.ErrRequestActionMissing):
		SendErrorResponse(w, http.StatusBadRequest,
			"action is required: what you will do if the answer is yes (get_authority_map lists them).", "request-action-missing")
	case errors.Is(err, domain.ErrWithdrawReason):
		SendErrorResponse(w, http.StatusBadRequest,
			"reason is agent_resolved, already_done, plan_changed, replaced, badly_made or other", "request-withdraw-reason")
	case errors.Is(err, domain.ErrWithdrawAnswerChat):
		SendErrorResponse(w, http.StatusConflict,
			"If the person told you in the chat, that is their answer: record it with answer_request instead of withdrawing.", "request-answer-instead")
	case errors.Is(err, service.ErrRequestKind):
		SendErrorResponse(w, http.StatusBadRequest, "kind is approve_message, test, decide, run or obtain", "request-kind")
	case errors.Is(err, domain.ErrRequestBody), errors.Is(err, domain.ErrRequestAnswer):
		SendErrorResponse(w, http.StatusBadRequest, err.Error(), "request-invalid")
	case errors.As(err, &colleague):
		SendErrorResponse(w, http.StatusBadRequest, err.Error(), "no-such-colleague")
	case errors.Is(err, service.ErrRequestNotYours):
		SendErrorResponse(w, http.StatusForbidden,
			"This request was made to someone else: only they answer it (or open it in their app).", "request-not-yours")
	case errors.Is(err, repository.ErrRequestNotOpen):
		SendErrorResponse(w, http.StatusConflict,
			"The request is no longer open: it was answered, withdrawn or re-issued meanwhile. Read it again.", "request-not-open")
	case errors.Is(err, service.ErrRequestNotNeeded):
		SendErrorResponse(w, http.StatusUnprocessableEntity,
			"The authority map makes this class 1 or 2: it needs no person. Do it and log it with record_action.", "request-not-needed")
	case errors.Is(err, service.ErrRequestContextMissing):
		SendErrorResponse(w, http.StatusBadRequest,
			"A class 4 request carries context.why, context.ifYes and context.ifNo, so it can be answered without asking back.", "request-context-missing")
	case errors.Is(err, service.ErrAnswerInPerson):
		SendErrorResponse(w, http.StatusForbidden,
			"A class 4 request towards TCG or a client is answered in person, with the button in the app or the web, not from a session.", "answer-in-person")
	case errors.Is(err, domain.ErrActionForbidden):
		SendErrorResponse(w, http.StatusUnprocessableEntity, err.Error(), "action-forbidden")
	case errors.Is(err, service.ErrMisroutedReason):
		SendErrorResponse(w, http.StatusBadRequest,
			"reason is ours_to_decide, already_answered, out_of_scope, lower_class or wrong_person", "misrouted-reason")
	case errors.Is(err, service.ErrRequestNotPublishable):
		SendErrorResponse(w, http.StatusConflict, "Only an approved message is published.", "request-not-publishable")
	default:
		SendErrorResponse(w, http.StatusInternalServerError, "Request failed", err.Error())
	}
}

// request: el pedido de la ruta (`req-…` o uuid), si quien llama es de su org.
func (h *RequestHandler) request(w http.ResponseWriter, r *http.Request, needWrite bool) (*domain.Request, *domain.ClaimsJWT, bool) {
	q, err := h.svc.Find(chi.URLParam(r, "id"))
	if err != nil {
		agentRequestError(w, err)
		return nil, nil, false
	}
	user, ok := authorizeOrg(w, r, q.OrgID, needWrite)
	if !ok {
		return nil, nil, false
	}
	return q, user, true
}

// fromSession: la escritura llega de una sesión de agente (el MCP, o un token
// personal), no de un botón de la app.
func fromSession(r *http.Request, user *domain.ClaimsJWT) bool {
	return domain.ViaFrom(r.Context()) == domain.ViaMCP || user.ViaToken
}

func requestVia(r *http.Request, user *domain.ClaimsJWT) string {
	if fromSession(r, user) {
		return domain.ViaMCP
	}
	return domain.ViaApp
}

func sendRequest(w http.ResponseWriter, status int, v *domain.RequestView) {
	SendResult(w, status, domain.APIResponse[*domain.RequestView]{Success: true, Data: v})
}

// Create: POST /api/v1/requests.
func (h *RequestHandler) Create(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "no-claims")
		return
	}
	req, err := ValidateRequest[domain.CreateRequestRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	task, err := h.svc.ResolveTask(MemberOrgs(user), req.TaskID)
	if err != nil {
		agentRequestError(w, err)
		return
	}
	if _, ok := authorizeOrg(w, r, task.OrgID, true); !ok {
		return
	}
	v, err := h.svc.Create(task, user.UserID, requestVia(r, user), req)
	if err != nil {
		agentRequestError(w, err)
		return
	}
	sendRequest(w, http.StatusCreated, v)
}

// List: GET /api/v1/requests?scope=mine|team&status=open|answered|withdrawn|closed|all&taskId=&orgId=&kind=&q=&cursor=
//
// Por defecto lo pedido a quien mira y abierto, en todas sus organizaciones.
// `closed` junta contestados y retirados, que es «Resueltos» en la bandeja.
// `kind` (uno o varios, con comas) y `q` (código, resumen, título o ref de la
// tarea) filtran.
//
// Con `cursor` (vacío para la primera) contesta por páginas, `{requests,
// next}`, con un tope de MaxRequestPage. Sin él, la lista de siempre: la web y
// el MCP no lo mandan.
func (h *RequestHandler) List(w http.ResponseWriter, r *http.Request) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "no-claims")
		return
	}
	q := r.URL.Query()
	f := repository.RequestFilter{OrgIDs: MemberOrgs(user)}
	if org := strings.TrimSpace(q.Get("orgId")); org != "" {
		if _, ok := authorizeOrg(w, r, org, false); !ok {
			return
		}
		f.OrgIDs = []string{org}
	}
	switch q.Get("scope") {
	case "", "mine":
		f.RequestedOf = user.UserID
	case "team":
	default:
		SendErrorResponse(w, http.StatusBadRequest, "scope is mine or team", "request-scope")
		return
	}
	switch q.Get("status") {
	case "", "open":
		f.Statuses = []domain.RequestStatus{domain.RequestOpen}
	case "answered":
		f.Statuses = []domain.RequestStatus{domain.RequestAnswered}
	case "withdrawn":
		f.Statuses = []domain.RequestStatus{domain.RequestWithdrawn}
	case "closed":
		f.Statuses = []domain.RequestStatus{domain.RequestAnswered, domain.RequestWithdrawn}
	case "all":
	default:
		SendErrorResponse(w, http.StatusBadRequest, "status is open, answered, withdrawn, closed or all", "request-status")
		return
	}
	if t := strings.TrimSpace(q.Get("taskId")); t != "" {
		task, err := h.svc.ResolveTask(f.OrgIDs, t)
		if err != nil {
			agentRequestError(w, err)
			return
		}
		if _, ok := authorizeOrg(w, r, task.OrgID, false); !ok {
			return
		}
		f.TaskID = task.ID
		f.OrgIDs = []string{task.OrgID}
	}
	if raw := strings.TrimSpace(q.Get("kind")); raw != "" {
		for _, k := range strings.Split(raw, ",") {
			kind := domain.RequestKind(strings.TrimSpace(k))
			if !domain.ValidRequestKind(kind) {
				SendErrorResponse(w, http.StatusBadRequest, "kind is approve_message, test, decide, run or obtain", "request-kind")
				return
			}
			f.Kinds = append(f.Kinds, kind)
		}
	}
	f.Text = strings.TrimSpace(q.Get("q"))
	if n, err := strconv.Atoi(q.Get("limit")); err == nil {
		f.Limit = n
	}
	if q.Has("cursor") {
		page, err := h.svc.Page(f, q.Get("cursor"), user.UserID)
		if errors.Is(err, repository.ErrBadCursor) {
			SendErrorResponse(w, http.StatusBadRequest, "Invalid cursor", "bad-cursor")
			return
		}
		if err != nil {
			agentRequestError(w, err)
			return
		}
		SendResult(w, http.StatusOK, domain.APIResponse[domain.RequestPage]{Success: true, Data: page})
		return
	}
	out, err := h.svc.List(f, user.UserID)
	if err != nil {
		agentRequestError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.RequestView]{Success: true, Data: out})
}

// Get: GET /api/v1/requests/{id}, con historial y el handoff de la tarea.
func (h *RequestHandler) Get(w http.ResponseWriter, r *http.Request) {
	q, user, ok := h.request(w, r, false)
	if !ok {
		return
	}
	v := h.svc.View(q, user.UserID, true)
	sendRequest(w, http.StatusOK, &v)
}

// Update: PATCH /api/v1/requests/{id}. Rehace un pedido abierto.
func (h *RequestHandler) Update(w http.ResponseWriter, r *http.Request) {
	q, user, ok := h.request(w, r, true)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.UpdateRequestRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	v, err := h.svc.Update(q, user.UserID, requestVia(r, user), req)
	if err != nil {
		agentRequestError(w, err)
		return
	}
	sendRequest(w, http.StatusOK, v)
}

// Answer: POST /api/v1/requests/{id}/answer.
func (h *RequestHandler) Answer(w http.ResponseWriter, r *http.Request) {
	q, user, ok := h.request(w, r, true)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.RequestAnswer](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	v, err := h.svc.Answer(q, user.UserID, fromSession(r, user), req)
	if err != nil {
		agentRequestError(w, err)
		return
	}
	sendRequest(w, http.StatusOK, v)
}

// Decline: POST /api/v1/requests/{id}/decline, «I will not run it». Its own
// route so that a server without it answers 404 and stores nothing.
func (h *RequestHandler) Decline(w http.ResponseWriter, r *http.Request) {
	q, user, ok := h.request(w, r, true)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.DeclineRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	if q.Kind != domain.RequestRun {
		SendErrorResponse(w, http.StatusBadRequest, "Only a run request can be declined.", "request-answer-invalid")
		return
	}
	v, err := h.svc.Answer(q, user.UserID, fromSession(r, user),
		domain.RequestAnswer{Declined: true, Reason: req.Reason, Session: req.Session})
	if err != nil {
		agentRequestError(w, err)
		return
	}
	sendRequest(w, http.StatusOK, v)
}

// Withdraw: POST /api/v1/requests/{id}/withdraw.
func (h *RequestHandler) Withdraw(w http.ResponseWriter, r *http.Request) {
	q, user, ok := h.request(w, r, true)
	if !ok {
		return
	}
	// An older client posts `{}` or nothing.
	var why domain.WithdrawRequest
	if r.ContentLength != 0 {
		req, err := ValidateRequest[domain.WithdrawRequest](r)
		if err != nil {
			SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
			return
		}
		why = req
	}
	v, err := h.svc.Withdraw(q, user.UserID, why)
	if err != nil {
		agentRequestError(w, err)
		return
	}
	sendRequest(w, http.StatusOK, v)
}

// Misrouted: POST /api/v1/requests/{id}/misrouted {reason, note}. Sólo
// la persona a quien se le pidió.
func (h *RequestHandler) Misrouted(w http.ResponseWriter, r *http.Request) {
	q, user, ok := h.request(w, r, false)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.MarkMisroutedRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	v, err := h.svc.MarkMisrouted(q, user.UserID, req)
	if err != nil {
		agentRequestError(w, err)
		return
	}
	sendRequest(w, http.StatusOK, v)
}

// Published: POST /api/v1/requests/{id}/published {url} or {sentUrl}.
func (h *RequestHandler) Published(w http.ResponseWriter, r *http.Request) {
	q, user, ok := h.request(w, r, true)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.PublishedRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	rawURL := req.URL
	if strings.TrimSpace(rawURL) == "" {
		rawURL = req.SentURL
	}
	v, err := h.svc.Publish(q, user.UserID, rawURL)
	if err != nil {
		agentRequestError(w, err)
		return
	}
	sendRequest(w, http.StatusOK, v)
}

// Open: POST /api/v1/requests/{id}/open. Le pide a la app abierta de la
// persona que lo enseñe; contesta si alguna dijo que lo abrió.
func (h *RequestHandler) Open(w http.ResponseWriter, r *http.Request) {
	q, user, ok := h.request(w, r, false)
	if !ok {
		return
	}
	out, err := h.svc.Open(r.Context(), q, user.UserID)
	if err != nil {
		agentRequestError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[domain.RequestOpened]{Success: true, Data: out})
}

// Opened: POST /api/v1/requests/{id}/opened {nonce}. La app dice que lo enseñó.
func (h *RequestHandler) Opened(w http.ResponseWriter, r *http.Request) {
	q, user, ok := h.request(w, r, false)
	if !ok {
		return
	}
	req, err := ValidateRequest[struct {
		Nonce string `json:"nonce" validate:"required,max=64"`
	}](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	h.svc.Opened(user.UserID, q.OrgID, req.Nonce)
	w.WriteHeader(http.StatusNoContent)
}

// Wait: GET /api/v1/requests/{id}/wait?timeout=<segundos>. Espera larga hasta
// que se conteste o se retire, como mucho unos segundos por petición: quien
// espera más (el MCP) encadena varias.
func (h *RequestHandler) Wait(w http.ResponseWriter, r *http.Request) {
	q, user, ok := h.request(w, r, false)
	if !ok {
		return
	}
	secs, _ := strconv.Atoi(r.URL.Query().Get("timeout"))
	out, err := h.svc.Wait(r.Context(), q, user.UserID, time.Duration(secs)*time.Second)
	if err != nil {
		agentRequestError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[domain.RequestWait]{Success: true, Data: out})
}
