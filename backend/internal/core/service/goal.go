package service

import (
	"context"
	"errors"
	"fmt"
	"strings"

	"github.com/google/uuid"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

var (
	ErrGoalStatusChanged   = errors.New("the goal changed state meanwhile; read it again")
	ErrGoalClosed          = errors.New("the goal is done or abandoned: it takes no new pieces")
	ErrPieceNotInGoal      = errors.New("that task is not a piece of this goal")
	ErrPieceBadAfter       = errors.New("a piece can only wait for another piece of the same batch, by its position")
	ErrGoalPersonNotMember = errors.New("the goal's owner and a piece's reviewer must be members of its organization")
	ErrGoalListOtherOrg    = errors.New("that list belongs to another organization than the goal")
)

// VerdictInvalidError: el 400 `verdict-invalid`, con qué le falta.
type VerdictInvalidError struct{ Msg string }

func (e *VerdictInvalidError) Error() string        { return "invalid verdict: " + e.Msg }
func (e *VerdictInvalidError) Is(target error) bool { return target == domain.ErrVerdictInvalid }

// GoalService: las metas (command-and-control-606, fase 1). Las piezas son
// tareas normales, así que crear y reclamar pasa por TaskService: la misma
// numeración, la misma línea en el hilo, el mismo reclamo de la fase 0.
type GoalService struct {
	goals *repository.GoalRepository
	tasks *TaskService
	// inbox: la campana del dueño (presupuesto gastado). Opcional.
	inbox Notifier
}

func (s *GoalService) WithNotifier(inbox Notifier) *GoalService {
	s.inbox = inbox
	return s
}

func NewGoalService(goals *repository.GoalRepository, tasks *TaskService) *GoalService {
	return &GoalService{goals: goals, tasks: tasks}
}

func (s *GoalService) FindGoal(id string) (*domain.Goal, error) { return s.goals.FindGoal(id) }

// FindGoalByIDOrRef: por su id o por su ref (`cac-g3`).
func (s *GoalService) FindGoalByIDOrRef(orgIDs []string, key string) (*domain.Goal, error) {
	if space, seq, ok := domain.ParseGoalRef(key); ok {
		return s.goals.FindGoalByRef(orgIDs, space, seq)
	}
	return s.goals.FindGoal(key)
}

func (s *GoalService) member(orgID, userID string) bool {
	_, err := s.tasks.orgs.GetMembership(orgID, userID)
	return err == nil
}

// signed: quién y por dónde escribe, para la meta y su registro.
func signed(ctx context.Context) (string, domain.AgentStamp) {
	if a := domain.AgentFrom(ctx); a != nil {
		return domain.ViaMCP, *a
	}
	return domain.ViaApp, domain.AgentStamp{}
}

// Create: una meta nueva, en borrador. Con un token el dueño es la persona del
// token salvo que diga otra; el presupuesto sólo lo pone el dueño en persona.
func (s *GoalService) Create(ctx context.Context, c *domain.ClaimsJWT, space *domain.TaskSpace, req domain.CreateGoalRequest) (*domain.Goal, error) {
	owner := strings.TrimSpace(req.OwnerUserID)
	if owner == "" {
		owner = c.UserID
	}
	if !s.member(space.OrgID, owner) {
		return nil, ErrGoalPersonNotMember
	}
	via, agent := signed(ctx)
	g := &domain.Goal{
		OrgID: space.OrgID, SpaceID: space.ID, Title: strings.TrimSpace(req.Title),
		Objective: req.Objective, SourceKind: req.SourceKind, SourceURL: req.SourceURL,
		DoneCriterion: req.DoneCriterion, OwnerUserID: owner, SpecPageID: req.SpecPageID,
		Status: domain.GoalDraft, WipPerReviewer: 5,
		CreatedByID: c.UserID, CreatedVia: via, Agent: agent,
	}
	if g.SourceKind == "" {
		g.SourceKind = domain.GoalSourceManual
	}
	if req.WipPerReviewer != nil {
		g.WipPerReviewer = *req.WipPerReviewer
	}
	if req.BudgetUSD != nil && *req.BudgetUSD > 0 {
		if err := domain.GoalOwnerInPerson(c, g); err != nil {
			return nil, err
		}
		g.BudgetUSD = *req.BudgetUSD
	}
	if err := s.goals.CreateGoal(g); err != nil {
		return nil, err
	}
	return g, nil
}

// Update: cambia lo que se dice de la meta. El presupuesto y el dueño, sólo
// su dueño en persona; el techo y el alcance, como dicen GoalCeilingAllowed y
// GoalScopeAllowed. Una meta cerrada no se edita. Cada cambio de autoridad
// deja una línea `authority` con el antes y el después, en la misma
// transacción (decisión 519bee45).
func (s *GoalService) Update(ctx context.Context, c *domain.ClaimsJWT, g *domain.Goal, req domain.UpdateGoalRequest) error {
	if g.Status == domain.GoalDone || g.Status == domain.GoalAbandoned {
		return ErrGoalClosed
	}
	fields := map[string]any{}
	if req.BudgetUSD != nil || req.OwnerUserID != nil {
		if err := domain.GoalOwnerInPerson(c, g); err != nil {
			return err
		}
	}
	var scope domain.StringList
	if req.TouchScope != nil {
		if err := domain.ValidTouches(*req.TouchScope); err != nil {
			return err
		}
		scope = domain.NormalizeScope(*req.TouchScope)
		if err := domain.GoalScopeAllowed(c, g, scope); err != nil {
			return err
		}
	}
	if req.PieceAutonomy != nil {
		if !req.PieceAutonomy.IsValid() {
			return domain.ErrPieceAutonomyInvalid
		}
		if err := domain.GoalCeilingAllowed(c, g, *req.PieceAutonomy); err != nil {
			return err
		}
	}
	var changes []string
	if req.OwnerUserID != nil {
		owner := strings.TrimSpace(*req.OwnerUserID)
		if !s.member(g.OrgID, owner) {
			return ErrGoalPersonNotMember
		}
		fields["owner_user_id"] = owner
		if owner != g.OwnerUserID {
			changes = append(changes, fmt.Sprintf("owner: %s → %s",
				s.tasks.repo.DisplayName(g.OwnerUserID), s.tasks.repo.DisplayName(owner)))
		}
	}
	if req.BudgetUSD != nil {
		fields["budget_usd"] = *req.BudgetUSD
		// Con presupuesto nuevo, si se vuelve a gastar se vuelve a avisar.
		fields["budget_notified_at"] = nil
		if *req.BudgetUSD != g.BudgetUSD {
			changes = append(changes, fmt.Sprintf("budgetUsd: %.2f → %.2f", g.BudgetUSD, *req.BudgetUSD))
		}
	}
	if req.PieceAutonomy != nil {
		fields["piece_autonomy"] = *req.PieceAutonomy
		if *req.PieceAutonomy != g.PieceAutonomy {
			changes = append(changes, fmt.Sprintf("pieceAutonomy: %s → %s", g.PieceAutonomy, *req.PieceAutonomy))
		}
	}
	if req.TouchScope != nil {
		fields["touch_scope"] = scope
		if before, after := scopeText(g.TouchScope), scopeText(scope); before != after {
			changes = append(changes, fmt.Sprintf("touchScope: %s → %s", before, after))
		}
	}
	if req.Title != nil {
		fields["title"] = strings.TrimSpace(*req.Title)
	}
	if req.Objective != nil {
		fields["objective"] = *req.Objective
	}
	if req.SourceKind != nil {
		fields["source_kind"] = *req.SourceKind
	}
	if req.SourceURL != nil {
		fields["source_url"] = *req.SourceURL
	}
	if req.DoneCriterion != nil {
		fields["done_criterion"] = *req.DoneCriterion
	}
	if req.SpecPageID != nil {
		fields["spec_page_id"] = strings.TrimSpace(*req.SpecPageID)
	}
	if req.WipPerReviewer != nil {
		fields["wip_per_reviewer"] = *req.WipPerReviewer
	}
	var entries []*domain.GoalEntry
	if len(changes) > 0 {
		via, agent := signed(ctx)
		entries = append(entries, &domain.GoalEntry{GoalID: g.ID, Kind: domain.GoalEntryAuthority,
			Body: strings.Join(changes, "\n"), AuthorID: c.UserID, Via: via, Agent: agent})
	}
	return s.goals.UpdateGoalLogged(g.ID, fields, entries)
}

// scopeText: el alcance como se escribe en el registro.
func scopeText(scope []string) string {
	if len(scope) == 0 {
		return "(none)"
	}
	parts := make([]string, len(scope))
	for i, p := range scope {
		if p == "" {
			p = "."
		}
		parts[i] = p
	}
	return "[" + strings.Join(parts, ", ") + "]"
}

// piecesOf: las piezas abiertas de la meta con sus dependencias directas,
// como las pide la regla de `touches`.
func (s *GoalService) piecesOf(goalID string) ([]domain.PieceTouches, error) {
	open, err := s.goals.OpenPieces(goalID)
	if err != nil {
		return nil, err
	}
	ids := make([]string, len(open))
	for i, p := range open {
		ids[i] = p.ID
	}
	blocks, err := s.goals.BlocksAmong(ids)
	if err != nil {
		return nil, err
	}
	out := make([]domain.PieceTouches, len(open))
	for i, p := range open {
		out[i] = domain.PieceTouches{ID: p.ID, Title: p.Title, Touches: p.Touches, WaitsFor: blocks[p.ID]}
	}
	return out, nil
}

// SetStatus: la máquina de la meta (domain.GoalTransitionCheck), y al activar
// también que las piezas abiertas sean independientes. Al activar el dueño
// puede fijar el techo (`pieceAutonomy`), y las piezas abiertas que el
// servidor bajó suben a lo que heredan (domain.RaisedAtActivation), en la
// misma transacción y con su línea en el registro.
func (s *GoalService) SetStatus(ctx context.Context, c *domain.ClaimsJWT, g *domain.Goal, req domain.GoalStatusRequest) error {
	if req.PieceAutonomy != "" && req.Status != domain.GoalActive {
		return domain.ErrPieceAutonomyNotHere
	}
	pieces, err := s.piecesOf(g.ID)
	if err != nil {
		return err
	}
	if err := domain.GoalTransitionCheck(c, g, req.Status, int64(len(pieces))); err != nil {
		return err
	}
	now := s.tasks.clock()
	fields := map[string]any{"updated_at": now}
	var raise []repository.PieceRaise
	activated := *g
	if req.Status == domain.GoalActive {
		if pairs := domain.OverlappingPieces(pieces); len(pairs) > 0 {
			return &domain.PiecesOverlapError{Pairs: pairs}
		}
		activated.Status = domain.GoalActive
		if req.PieceAutonomy != "" {
			activated.PieceAutonomy = req.PieceAutonomy
			fields["piece_autonomy"] = req.PieceAutonomy
		}
		open, err := s.goals.OpenPieces(g.ID)
		if err != nil {
			return err
		}
		for _, p := range open {
			if to, ok := domain.RaisedAtActivation(&activated, p.Autonomy, p.AutonomyRequested, p.Touches, p.AcceptanceTest); ok {
				raise = append(raise, repository.PieceRaise{ID: p.ID, Title: p.Title, To: to})
			}
		}
	}
	switch req.Status {
	case domain.GoalActive:
		fields["activated_at"] = now
	case domain.GoalDone, domain.GoalAbandoned:
		fields["closed_at"] = now
	}
	via, agent := signed(ctx)
	body := fmt.Sprintf("%s → %s", g.Status, req.Status)
	if note := strings.TrimSpace(req.Note); note != "" {
		body += "\n\n" + note
	}
	entries := func(raised []repository.PieceRaise) []*domain.GoalEntry {
		text := body
		if len(raised) > 0 {
			lines := make([]string, 0, len(raised))
			for _, p := range raised {
				lines = append(lines, fmt.Sprintf("- «%s» → %s", p.Title, p.To))
			}
			text += "\n\nRaised at activation:\n" + strings.Join(lines, "\n")
		}
		out := []*domain.GoalEntry{{GoalID: g.ID, Kind: domain.GoalEntryStatus, Body: text,
			AuthorID: c.UserID, Via: via, Agent: agent}}
		if activated.PieceAutonomy != g.PieceAutonomy {
			out = append(out, &domain.GoalEntry{GoalID: g.ID, Kind: domain.GoalEntryAuthority,
				Body:     fmt.Sprintf("pieceAutonomy: %s → %s", g.PieceAutonomy, activated.PieceAutonomy),
				AuthorID: c.UserID, Via: via, Agent: agent})
		}
		return out
	}
	changed, err := s.goals.SetGoalStatus(g.ID, g.Status, req.Status, fields, raise, entries)
	if err != nil {
		return err
	}
	if !changed {
		return ErrGoalStatusChanged
	}
	return nil
}

// AddPieces: parte la meta en piezas, en lote. Antes de crear nada comprueba
// que las nuevas y las abiertas que ya había no se solapen sin esperar unas a
// otras (`pieces-overlap`); si no, no crea ninguna. Las piezas nacen
// internas, aunque la lista sea de un cliente: un agente que parte una meta no
// gasta folios ni publica en el tablero de nadie. Piezas, bloqueos y la línea
// del registro van en una transacción (GoalRepository.CreatePieces).
//
// Con un token una pieza hereda el techo de la meta sólo si está activa, cae
// en su alcance y trae prueba de aceptación; si no, nace `manual`, y la
// respuesta dice cuáles quedaron por debajo y por qué (domain.PieceAutonomyFor).
func (s *GoalService) AddPieces(ctx context.Context, c *domain.ClaimsJWT, g *domain.Goal, req domain.AddPiecesRequest) (*domain.AddPiecesResponse, error) {
	if g.Status == domain.GoalDone || g.Status == domain.GoalAbandoned {
		return nil, ErrGoalClosed
	}
	type place struct {
		list  *domain.TaskList
		space *domain.TaskSpace
	}
	places := map[string]place{}
	placeOf := func(id string) (place, error) {
		if p, ok := places[id]; ok {
			return p, nil
		}
		l, err := s.tasks.FindList(id)
		if err != nil {
			return place{}, err
		}
		sp, err := s.tasks.FindSpace(l.SpaceID)
		if err != nil {
			return place{}, err
		}
		if sp.OrgID != g.OrgID {
			return place{}, ErrGoalListOtherOrg
		}
		places[id] = place{l, sp}
		return places[id], nil
	}
	anchor := &domain.Task{OrgID: g.OrgID}
	existing, err := s.piecesOf(g.ID)
	if err != nil {
		return nil, err
	}
	all := append([]domain.PieceTouches{}, existing...)
	rows := make([]repository.NewPieceRow, len(req.Pieces))
	keys := make([]string, len(req.Pieces))
	out := &domain.AddPiecesResponse{Pieces: []*domain.TaskDetail{}, AutonomyLowered: []int{},
		AutonomyLoweredWhy: []domain.LoweredPiece{}}
	for i, p := range req.Pieces {
		listID := req.ListID
		if p.ListID != "" {
			listID = p.ListID
		}
		at, err := placeOf(listID)
		if err != nil {
			return nil, err
		}
		if p.ReviewerUserID != "" && !s.member(g.OrgID, p.ReviewerUserID) {
			return nil, ErrGoalPersonNotMember
		}
		ids, err := s.tasks.resolveBlockers(anchor, p.BlockedBy)
		if err != nil {
			return nil, err
		}
		waits := append([]string{}, ids...)
		for _, a := range p.After {
			if a < 0 || a >= len(req.Pieces) || a == i {
				return nil, ErrPieceBadAfter
			}
			waits = append(waits, fmt.Sprintf("new:%d", a))
		}
		if err := domain.ValidTouches(p.Touches); err != nil {
			return nil, err
		}
		all = append(all, domain.PieceTouches{ID: fmt.Sprintf("new:%d", i), Title: p.Title,
			Touches: p.Touches, WaitsFor: waits})

		touches := make([]string, 0, len(p.Touches))
		for _, t := range p.Touches {
			touches = append(touches, domain.NormalizeTouch(t))
		}
		autonomy, requested, why := domain.PieceAutonomyFor(c, g, p.Autonomy, touches, p.AcceptanceTest)
		if why != "" {
			out.AutonomyLowered = append(out.AutonomyLowered, i)
			asked := requested
			if asked == domain.AutonomyGoal {
				asked = g.PieceAutonomy
			}
			out.AutonomyLoweredWhy = append(out.AutonomyLoweredWhy,
				domain.LoweredPiece{Position: i, Asked: asked, Given: autonomy, Reason: why})
		}
		goalID := g.ID
		t := &domain.Task{
			ListID: at.list.ID, Visibility: domain.VisibilityInternal, Status: domain.ReportPending,
			Origin: "internal", OrgID: g.OrgID, Title: strings.TrimSpace(p.Title), Description: p.Brief,
			Priority: domain.ItemPriorityNone, CreatedByID: c.UserID, Autonomy: autonomy,
			AutonomyRequested: &requested, AcceptanceTest: strings.TrimSpace(p.AcceptanceTest),
			GoalID: &goalID, Touches: touches,
		}
		if p.ReviewerUserID != "" {
			reviewer := p.ReviewerUserID
			t.ReviewerUserID = &reviewer
		}
		t.ID = uuid.NewString()
		keys[i] = at.space.Key
		rows[i] = repository.NewPieceRow{Task: t, SpaceID: at.space.ID, Blockers: ids, After: p.After}
	}
	if pairs := domain.OverlappingPieces(all); len(pairs) > 0 {
		return nil, &domain.PiecesOverlapError{Pairs: pairs}
	}

	via, agent := signed(ctx)
	err = s.goals.CreatePieces(rows, func(created []*domain.Task) *domain.GoalEntry {
		lines := make([]string, 0, len(created))
		for i, t := range created {
			lines = append(lines, fmt.Sprintf("- %s «%s»", domain.SpaceTaskRef(keys[i], t.Seq), t.Title))
		}
		body := strings.TrimSpace(req.Note)
		if body != "" {
			body += "\n\n"
		}
		body += strings.Join(lines, "\n")
		return &domain.GoalEntry{GoalID: g.ID, Kind: domain.GoalEntrySplit, Body: body,
			AuthorID: c.UserID, Via: via, Agent: agent}
	})
	if err != nil {
		return nil, err
	}
	for _, r := range rows {
		if s.tasks.links != nil && r.Task.Description != "" {
			s.tasks.links.LinkFromDescription(r.Task)
		}
		s.tasks.publish("task:new", g.OrgID, r.Task.ListID, r.Task.ID)
		d, err := s.tasks.Detail(r.Task.ID)
		if err != nil {
			return out, err
		}
		out.Pieces = append(out.Pieces, d)
	}
	return out, nil
}

// SetAcceptanceTest: cambia la prueba de aceptación de una pieza de la meta,
// con una línea `contract` que dice el antes y el después. Con un token, sólo
// mientras nadie la haya reclamado (domain.AcceptanceTestEditable); el UPDATE
// lo vuelve a mirar, por si un reclamo entra en medio.
func (s *GoalService) SetAcceptanceTest(ctx context.Context, c *domain.ClaimsJWT, g *domain.Goal, pieceKey string, req domain.SetAcceptanceTestRequest) error {
	if g.Status == domain.GoalDone || g.Status == domain.GoalAbandoned {
		return ErrGoalClosed
	}
	ids, err := s.tasks.resolveBlockers(&domain.Task{OrgID: g.OrgID}, []string{pieceKey})
	if err != nil || len(ids) != 1 {
		return ErrPieceNotInGoal
	}
	piece, err := s.tasks.FindTask(ids[0])
	if err != nil || piece.GoalID == nil || *piece.GoalID != g.ID {
		return ErrPieceNotInGoal
	}
	test := strings.TrimSpace(req.AcceptanceTest)
	if err := domain.AcceptanceTestEditable(c, piece, test); err != nil {
		return err
	}
	if test == piece.AcceptanceTest {
		return nil
	}
	via, agent := signed(ctx)
	before := piece.AcceptanceTest
	if before == "" {
		before = "(none)"
	}
	after := test
	if after == "" {
		after = "(none)"
	}
	entry := &domain.GoalEntry{GoalID: g.ID, Kind: domain.GoalEntryContract, ItemID: &piece.ID,
		Body:     fmt.Sprintf("Acceptance test of «%s»\n\nBefore:\n%s\n\nAfter:\n%s", piece.Title, before, after),
		AuthorID: c.UserID, Via: via, Agent: agent}
	inPerson := c != nil && !c.ViaToken
	written, err := s.goals.SetAcceptanceTest(piece.ID, test, !inPerson, entry)
	if err != nil {
		return err
	}
	if !written {
		if test == "" {
			return domain.ErrAcceptanceTestRequired
		}
		return domain.ErrAcceptanceTestFrozen
	}
	return nil
}

// AddEntry: una línea en el registro de la meta. Si nombra una pieza, tiene
// que ser de esta meta.
func (s *GoalService) AddEntry(ctx context.Context, c *domain.ClaimsJWT, g *domain.Goal, req domain.AddGoalEntryRequest) (*domain.GoalEntry, error) {
	via, agent := signed(ctx)
	e := &domain.GoalEntry{GoalID: g.ID, Kind: req.Kind, Body: req.Body, USD: req.USD,
		AuthorID: c.UserID, Via: via, Agent: agent}
	if req.ItemID != "" {
		ids, err := s.tasks.resolveBlockers(&domain.Task{OrgID: g.OrgID}, []string{req.ItemID})
		if err != nil || len(ids) != 1 {
			return nil, ErrPieceNotInGoal
		}
		t, err := s.tasks.FindTask(ids[0])
		if err != nil || t.GoalID == nil || *t.GoalID != g.ID {
			return nil, ErrPieceNotInGoal
		}
		e.ItemID = &t.ID
	}
	if req.DecisionID != "" {
		e.DecisionID = &req.DecisionID
	}
	if req.Kind == domain.GoalEntryVerdict {
		// El veredicto es lo que abre la puerta de cerrar una pieza: tiene que
		// decir cuál es, de qué pieza, y con un token, de qué sesión.
		e.Verdict = domain.VerdictOf(req.Verdict, req.Body)
		switch {
		case e.Verdict == "":
			return nil, &VerdictInvalidError{Msg: "a verdict says PASA or FALLA"}
		case e.ItemID == nil:
			return nil, &VerdictInvalidError{Msg: "a verdict names the piece it judges (itemId)"}
		case c.ViaToken && agent.Session == "":
			return nil, &VerdictInvalidError{Msg: "a verdict written with a token says its session (agent.session)"}
		}
	}
	if err := s.goals.AddEntry(e); err != nil {
		return nil, err
	}
	if e.ItemID != nil {
		s.tasks.renewClaim(ctx, *e.ItemID, c.UserID)
	}
	return e, nil
}

// ClaimNext: la siguiente pieza lista para un agente, reclamada por su sesión
// en la misma transacción que la elige (GoalRepository.ClaimNext). Sin
// ninguna, NothingReadyError con el motivo.
func (s *GoalService) ClaimNext(ctx context.Context, actorID string, scope repository.ClaimScope) (*domain.ClaimNextResponse, error) {
	session, role := "", ""
	if a := domain.AgentFrom(ctx); a != nil {
		session, role = a.Session, a.Role
	}
	for attempt := 0; attempt < 3; attempt++ {
		scope.Now = s.tasks.clock()
		piece, err := s.goals.ClaimNext(scope, repository.ClaimAttempt{
			UserID: actorID, Session: session, Role: role,
			Rank: s.tasks.rankBetween("items", "", ""), Now: scope.Now, Lease: domain.ClaimLease,
		})
		if err != nil {
			return nil, err
		}
		if piece == nil {
			break
		}
		task, err := s.tasks.FindTask(piece.TaskID)
		if err != nil {
			return nil, err
		}
		// Una pieza con el reclamo vencido ya estaba en curso: cambia de
		// sesión y de responsables, no de estado. Igual que reclamar una tarea
		// en curso: un tablero abierto se entera por `task:update`.
		if piece.From != domain.ReportInProgress {
			if err := s.tasks.afterStatusChange(ctx, task, actorID, piece.From, domain.ReportInProgress); err != nil {
				return nil, err
			}
		} else {
			s.tasks.publish("task:update", task.OrgID, task.ListID, task.ID)
		}
		d, err := s.tasks.Detail(piece.TaskID)
		if err != nil {
			return nil, err
		}
		return &domain.ClaimNextResponse{GoalID: piece.GoalID, Task: d, AcceptanceTest: task.AcceptanceTest}, nil
	}
	counts, err := s.goals.PieceCounts(scope)
	if err != nil {
		return nil, err
	}
	switch domain.GateFor(counts) {
	case domain.GateBudgetSpent:
		goals, err := s.goals.SpentGoals(scope)
		if err != nil {
			return nil, err
		}
		for _, g := range goals {
			s.budgetSpent(g.GoalID)
		}
		return nil, &domain.BudgetSpentError{Pieces: counts.BudgetSpent, Goals: goals}
	case domain.GateReviewerAtCapacity:
		loads, err := s.goals.ReviewerLoads(scope)
		if err != nil {
			return nil, err
		}
		return nil, &domain.ReviewerAtCapacityError{Pieces: counts.AtCapacity, Reviewers: loads}
	}
	return nil, &domain.NothingReadyError{Reason: domain.NothingReadyFor(counts), Counts: counts}
}

// budgetSpent: el aviso al dueño de que su meta gastó el presupuesto, una vez
// hasta que lo cambie (MarkBudgetNotified). Sólo él, en persona, lo sube.
func (s *GoalService) budgetSpent(goalID string) {
	first, err := s.goals.MarkBudgetNotified(goalID, s.tasks.clock())
	if err != nil || !first || s.inbox == nil {
		return
	}
	g, err := s.goals.FindGoal(goalID)
	if err != nil {
		return
	}
	s.inbox.Notify(domain.Aviso{
		UserID: g.OwnerUserID, OrgID: g.OrgID, Kind: GoalBudgetSpentKind,
		TitleKey:  "notify.goal.budgetSpent",
		TitleArgs: map[string]string{"goal": g.Title},
		Body:      fmt.Sprintf("%.2f / %.2f USD", g.SpentUSD, g.BudgetUSD),
		Link:      "/tasks?goal=" + g.ID, Via: domain.ViaApp,
		Group: "goal:" + g.ID, Label: g.Title,
	})
}

// GoalBudgetSpentKind: la clase del aviso de presupuesto gastado: la de un
// aviso de agente, que las apps ya pintan.
const GoalBudgetSpentKind = "agent:notice"

func (s *GoalService) summaries(goals []domain.Goal) ([]domain.GoalSummary, error) {
	ids := make([]string, len(goals))
	for i, g := range goals {
		ids[i] = g.ID
	}
	progress, err := s.goals.Progress(ids)
	if err != nil {
		return nil, err
	}
	keys := map[string]string{}
	out := make([]domain.GoalSummary, len(goals))
	for i, g := range goals {
		key, ok := keys[g.SpaceID]
		if !ok {
			if sp, err := s.tasks.FindSpace(g.SpaceID); err == nil {
				key = sp.Key
			}
			keys[g.SpaceID] = key
		}
		if g.TouchScope == nil {
			g.TouchScope = domain.StringList{}
		}
		out[i] = domain.GoalSummary{Goal: g, Ref: domain.GoalRef(key, g.Seq),
			OwnerName: s.tasks.repo.DisplayName(g.OwnerUserID), Progress: progress[g.ID]}
	}
	return out, nil
}

func (s *GoalService) List(spaceID string) ([]domain.GoalSummary, error) {
	goals, err := s.goals.ListGoals(spaceID)
	if err != nil {
		return nil, err
	}
	return s.summaries(goals)
}

// Detail: la meta con cada pieza (quién la tiene, su PR, su último veredicto y
// su gasto) y las últimas entradas de su registro.
func (s *GoalService) Detail(g *domain.Goal) (*domain.GoalDetail, error) {
	sums, err := s.summaries([]domain.Goal{*g})
	if err != nil {
		return nil, err
	}
	pieces, err := s.goals.Pieces(g.ID)
	if err != nil {
		return nil, err
	}
	verdicts, err := s.goals.LastVerdicts(g.ID)
	if err != nil {
		return nil, err
	}
	spent, err := s.goals.SpentByPiece(g.ID)
	if err != nil {
		return nil, err
	}
	entries, err := s.goals.Entries(g.ID, 50)
	if err != nil {
		return nil, err
	}
	now := s.tasks.clock()
	out := &domain.GoalDetail{GoalSummary: sums[0], Pieces: []domain.GoalPiece{}, Entries: entries}
	for _, p := range pieces {
		gp := domain.GoalPiece{
			ID: p.ID, Title: p.Title, Status: p.Status, Autonomy: p.Autonomy,
			AcceptanceTest: p.AcceptanceTest, Touches: p.Touches, BlockedBy: []domain.TaskBlocker{}, PullRequests: []domain.GoalPiecePR{},
			SpentUSD: spent[p.ID], MergedByLauncher: p.MergedByLauncher,
		}
		if gp.Touches == nil {
			gp.Touches = []string{}
		}
		if p.ReviewerUserID != nil {
			gp.ReviewerUserID = *p.ReviewerUserID
		}
		if p.AutonomyRequested != nil {
			gp.AutonomyRequested = *p.AutonomyRequested
		}
		if p.ProjectID == "" {
			if sp, err := s.tasks.FindSpace(p.SpaceID); err == nil {
				gp.Ref = domain.SpaceTaskRef(sp.Key, p.Seq)
			}
		}
		if c := p.LiveClaim(now); c != nil {
			c.Name = s.tasks.repo.DisplayName(c.UserID)
			gp.Claim = c
		}
		if bs, err := s.tasks.repo.BlockersOf(p.ID); err == nil {
			for _, b := range bs {
				gp.BlockedBy = append(gp.BlockedBy, domain.TaskBlocker{
					ID: b.ID, Ref: s.tasks.blockerRef(b), Title: b.Title, Status: b.Status,
					Open: b.Status == domain.ReportPending || b.Status == domain.ReportInProgress,
				})
			}
		}
		if git, err := s.tasks.repo.GitLinks(p.ID); err == nil && git != nil {
			for _, pr := range git.PRs {
				gp.PullRequests = append(gp.PullRequests, domain.GoalPiecePR{
					Number: pr.Key, Repo: pr.RepoFullName, URL: pr.HTMLURL, State: pr.State, MergedBy: pr.MergedByLogin})
			}
		}
		if v, ok := verdicts[p.ID]; ok {
			v := v
			gp.LastVerdict = &v
		}
		out.Pieces = append(out.Pieces, gp)
	}
	return out, nil
}
