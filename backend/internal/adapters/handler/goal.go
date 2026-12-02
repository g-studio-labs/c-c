package handler

import (
	"encoding/json"
	"errors"
	"net/http"

	"github.com/go-chi/chi/v5"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// GoalHandler: las metas (command-and-control-606). Cada ruta se autoriza por
// la organización de la meta, con el mismo 404 a quien no es miembro.
type GoalHandler struct {
	goals *service.GoalService
	tasks *taskHandler
}

func NewGoalHandler(goals *service.GoalService, tasks TaskHandler) *GoalHandler {
	return &GoalHandler{goals: goals, tasks: tasks.(*taskHandler)}
}

func mapGoalError(w http.ResponseWriter, err error) bool {
	var notReady *domain.GoalNotReadyError
	var piecesOpen *domain.GoalPiecesOpenError
	var overlap *domain.PiecesOverlapError
	var nothing *domain.NothingReadyError
	var budget *domain.BudgetSpentError
	var capacity *domain.ReviewerAtCapacityError
	switch {
	case errors.Is(err, repository.ErrGoalNotFound):
		SendErrorResponse(w, http.StatusNotFound, "Not found", "goal-not-found")
	case errors.Is(err, domain.ErrGoalOwnerInPerson):
		SendErrorResponse(w, http.StatusForbidden, err.Error(), "goal-owner-in-person")
	case errors.Is(err, domain.ErrGoalBadTransition):
		SendErrorResponse(w, http.StatusConflict,
			"That goal state change is not allowed: draft → specified → active → done or abandoned, and done and abandoned are final.",
			"goal-bad-transition")
	case errors.As(err, &notReady):
		SendResult(w, http.StatusConflict, domain.APIResponse[any]{
			Success: false, Message: err.Error(), Error: "goal-not-ready",
			Data: map[string]any{"missing": notReady.Missing}})
	case errors.As(err, &piecesOpen):
		SendResult(w, http.StatusConflict, domain.APIResponse[any]{
			Success: false, Message: err.Error(), Error: "goal-pieces-open",
			Data: map[string]any{"open": piecesOpen.Open}})
	case errors.As(err, &overlap):
		SendResult(w, http.StatusConflict, domain.APIResponse[any]{
			Success: false, Message: err.Error(), Error: "pieces-overlap",
			Data: map[string]any{"pairs": overlap.Pairs}})
	case errors.As(err, &nothing):
		// 409 con el motivo y la cuenta: el agente necesita saber si espera,
		// avisa a una persona o se va.
		SendResult(w, http.StatusConflict, domain.APIResponse[any]{
			Success: false, Message: err.Error(), Error: "nothing-ready", Data: nothing})
	// Las dos puertas de la fase 3, con su cuenta. 409: lo que impide dar una
	// pieza es el estado de la meta, no la petición.
	case errors.As(err, &budget):
		SendResult(w, http.StatusConflict, domain.APIResponse[any]{
			Success: false, Message: err.Error(), Error: "budget-spent", Data: budget})
	case errors.As(err, &capacity):
		SendResult(w, http.StatusConflict, domain.APIResponse[any]{
			Success: false, Message: err.Error(), Error: "reviewer-at-capacity", Data: capacity})
	case errors.Is(err, domain.ErrAcceptanceTestFrozen):
		SendErrorResponse(w, http.StatusForbidden, err.Error(), "acceptance-test-frozen")
	case errors.Is(err, domain.ErrAcceptanceTestRequired):
		SendErrorResponse(w, http.StatusBadRequest, err.Error(), "acceptance-test-required")
	case errors.Is(err, domain.ErrTouchInvalid):
		SendErrorResponse(w, http.StatusBadRequest, err.Error(), "touch-invalid")
	case errors.Is(err, domain.ErrPieceAutonomyInvalid):
		SendErrorResponse(w, http.StatusBadRequest, err.Error(), "piece-autonomy-invalid")
	case errors.Is(err, domain.ErrPieceAutonomyNotHere):
		SendErrorResponse(w, http.StatusBadRequest, err.Error(), "piece-autonomy-on-activate")
	case errors.Is(err, domain.ErrVerdictInvalid):
		SendErrorResponse(w, http.StatusBadRequest, err.Error(), "verdict-invalid")
	case errors.Is(err, service.ErrGoalStatusChanged):
		SendErrorResponse(w, http.StatusConflict, err.Error(), "goal-status-changed")
	case errors.Is(err, service.ErrGoalClosed):
		SendErrorResponse(w, http.StatusConflict, err.Error(), "goal-closed")
	case errors.Is(err, service.ErrPieceNotInGoal):
		SendErrorResponse(w, http.StatusBadRequest, err.Error(), "piece-not-in-goal")
	case errors.Is(err, service.ErrPieceBadAfter):
		SendErrorResponse(w, http.StatusBadRequest, err.Error(), "piece-bad-after")
	case errors.Is(err, service.ErrGoalPersonNotMember):
		SendErrorResponse(w, http.StatusBadRequest, err.Error(), "goal-person-not-member")
	case errors.Is(err, service.ErrGoalListOtherOrg):
		SendErrorResponse(w, http.StatusBadRequest, err.Error(), "goal-list-other-org")
	default:
		return mapTaskError(w, err)
	}
	return true
}

func sendGoalError(w http.ResponseWriter, err error, msg string) {
	if !mapGoalError(w, err) {
		SendErrorResponse(w, http.StatusInternalServerError, msg, err.Error())
	}
}

// resolveGoal: por id o por ref (`cac-g3`), y autorizado por su organización.
func (h *GoalHandler) resolveGoal(w http.ResponseWriter, r *http.Request, needWrite bool) (*domain.Goal, *domain.ClaimsJWT, bool) {
	user, ok := currentUser(r)
	if !ok {
		SendErrorResponse(w, http.StatusUnauthorized, "Unauthorized", "no-claims")
		return nil, nil, false
	}
	g, err := h.goals.FindGoalByIDOrRef(MemberOrgs(user), chi.URLParam(r, "id"))
	if err != nil {
		sendGoalError(w, err, "Failed to load goal")
		return nil, nil, false
	}
	c, ok := authorizeOrg(w, r, g.OrgID, needWrite)
	return g, c, ok
}

func (h *GoalHandler) List(w http.ResponseWriter, r *http.Request) {
	sp, ok := h.tasks.resolveSpace(w, r, r.URL.Query().Get("space"), false)
	if !ok {
		return
	}
	out, err := h.goals.List(sp.ID)
	if err != nil {
		sendGoalError(w, err, "Failed to list goals")
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.GoalSummary]{Success: true, Data: out})
}

func (h *GoalHandler) Create(w http.ResponseWriter, r *http.Request) {
	req, err := ValidateRequest[domain.CreateGoalRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	sp, ok := h.tasks.resolveSpace(w, r, req.SpaceID, true)
	if !ok {
		return
	}
	c, _ := currentUser(r)
	g, err := h.goals.Create(agentWriting(r, req.Agent), c, sp, req)
	if err != nil {
		sendGoalError(w, err, "Failed to create goal")
		return
	}
	h.sendDetail(w, http.StatusCreated, g)
}

func (h *GoalHandler) sendDetail(w http.ResponseWriter, code int, g *domain.Goal) {
	fresh, err := h.goals.FindGoal(g.ID)
	if err != nil {
		sendGoalError(w, err, "Failed to reload goal")
		return
	}
	d, err := h.goals.Detail(fresh)
	if err != nil {
		sendGoalError(w, err, "Failed to load goal")
		return
	}
	SendResult(w, code, domain.APIResponse[*domain.GoalDetail]{Success: true, Data: d})
}

func (h *GoalHandler) Get(w http.ResponseWriter, r *http.Request) {
	g, _, ok := h.resolveGoal(w, r, false)
	if !ok {
		return
	}
	h.sendDetail(w, http.StatusOK, g)
}

func (h *GoalHandler) Update(w http.ResponseWriter, r *http.Request) {
	g, c, ok := h.resolveGoal(w, r, true)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.UpdateGoalRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	if err := h.goals.Update(agentWriting(r, req.Agent), c, g, req); err != nil {
		sendGoalError(w, err, "Failed to update goal")
		return
	}
	h.sendDetail(w, http.StatusOK, g)
}

func (h *GoalHandler) SetStatus(w http.ResponseWriter, r *http.Request) {
	g, c, ok := h.resolveGoal(w, r, true)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.GoalStatusRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	if err := h.goals.SetStatus(agentWriting(r, req.Agent), c, g, req); err != nil {
		sendGoalError(w, err, "Failed to change the goal's state")
		return
	}
	h.sendDetail(w, http.StatusOK, g)
}

func (h *GoalHandler) AddPieces(w http.ResponseWriter, r *http.Request) {
	g, c, ok := h.resolveGoal(w, r, true)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.AddPiecesRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	out, err := h.goals.AddPieces(agentWriting(r, req.Agent), c, g, req)
	if err != nil {
		sendGoalError(w, err, "Failed to add pieces")
		return
	}
	res := domain.APIResponse[*domain.AddPiecesResponse]{Success: true, Data: out}
	if len(out.AutonomyLowered) > 0 {
		res.Message = "Some pieces got less autonomy than they asked for: with a token a piece inherits the goal's ceiling only while the goal is active, inside its touch scope and with an acceptance test. autonomyLoweredWhy says why for each; activating the goal in person raises the ones held back only because it was not active yet."
	}
	SendResult(w, http.StatusCreated, res)
}

// SetAcceptanceTest: PATCH /goals/{id}/pieces/{piece}, la prueba de
// aceptación de una pieza (congelada en el primer reclamo para un token).
func (h *GoalHandler) SetAcceptanceTest(w http.ResponseWriter, r *http.Request) {
	g, c, ok := h.resolveGoal(w, r, true)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.SetAcceptanceTestRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	if err := h.goals.SetAcceptanceTest(agentWriting(r, req.Agent), c, g, chi.URLParam(r, "piece"), req); err != nil {
		sendGoalError(w, err, "Failed to set the acceptance test")
		return
	}
	h.sendDetail(w, http.StatusOK, g)
}

func (h *GoalHandler) AddEntry(w http.ResponseWriter, r *http.Request) {
	g, c, ok := h.resolveGoal(w, r, true)
	if !ok {
		return
	}
	req, err := ValidateRequest[domain.AddGoalEntryRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	e, err := h.goals.AddEntry(agentWriting(r, req.Agent), c, g, req)
	if err != nil {
		sendGoalError(w, err, "Failed to add the entry")
		return
	}
	SendResult(w, http.StatusCreated, domain.APIResponse[*domain.GoalEntry]{Success: true, Data: e})
}

func claimNextBody(r *http.Request) (domain.ClaimNextRequest, error) {
	var req domain.ClaimNextRequest
	_ = json.NewDecoder(r.Body).Decode(&req)
	return req, validate.Struct(req)
}

// ClaimNext: la siguiente pieza lista de esta meta, reclamada.
func (h *GoalHandler) ClaimNext(w http.ResponseWriter, r *http.Request) {
	g, c, ok := h.resolveGoal(w, r, true)
	if !ok {
		return
	}
	h.claimNext(w, r, c, repository.ClaimScope{GoalID: g.ID})
}

// ClaimNextInSpace: la siguiente pieza lista de cualquier meta activa del
// espacio.
func (h *GoalHandler) ClaimNextInSpace(w http.ResponseWriter, r *http.Request) {
	sp, ok := h.tasks.resolveSpace(w, r, chi.URLParam(r, "id"), true)
	if !ok {
		return
	}
	c, _ := currentUser(r)
	h.claimNext(w, r, c, repository.ClaimScope{SpaceID: sp.ID})
}

func (h *GoalHandler) claimNext(w http.ResponseWriter, r *http.Request, c *domain.ClaimsJWT, scope repository.ClaimScope) {
	req, err := claimNextBody(r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
		return
	}
	out, err := h.goals.ClaimNext(agentWriting(r, req.Agent), c.UserID, scope)
	if err != nil {
		sendGoalError(w, err, "Failed to claim the next piece")
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.ClaimNextResponse]{Success: true, Data: out})
}
