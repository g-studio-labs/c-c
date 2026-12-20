package service

import (
	"encoding/json"
	"errors"
	"strings"
	"sync"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// El mapa de autoridad (command-and-control-605). Ver domain/authority.go.

var (
	// ErrAuthorityInPerson: el mapa lo cambia una persona en persona, nunca un
	// token personal, aunque sea de un superadmin: si no, un agente bajaría la
	// clase de lo que él mismo va a hacer (la trampa #84).
	ErrAuthorityInPerson = errors.New("authority-in-person")
	ErrAuthorityNotAdmin = errors.New("authority-admin-required")
	// ErrAuthorityLocked: una regla fija no se baja ni se suelta.
	ErrAuthorityLocked = errors.New("authority-locked")
	// ErrRequestNotNeeded: en `enforce`, una clase 1 o 2 no se pide: se hace
	// y se registra.
	ErrRequestNotNeeded = errors.New("request-not-needed")
	// ErrRequestContextMissing: una clase 4 trae por qué y qué pasa con el sí
	// y con el no.
	ErrRequestContextMissing = errors.New("request-context-missing")
	// ErrAnswerInPerson: una clase 4 hacia TCG o un cliente se contesta con el
	// botón, no desde una sesión.
	ErrAnswerInPerson = errors.New("answer-in-person")
	// ErrActionNeedsRequest: en `enforce`, una clase 3 o 4 no se registra como
	// hecha: se pide.
	ErrActionNeedsRequest = errors.New("action-needs-request")
)

type AuthorityRuleError struct{ Msg string }

func (e *AuthorityRuleError) Error() string { return e.Msg }

// ActionRecordIncompleteError: una clase 2 sin respaldo, vuelta atrás o la
// lectura de después.
type ActionRecordIncompleteError struct{ Missing []string }

func (e *ActionRecordIncompleteError) Error() string {
	return "a class 2 action needs " + strings.Join(e.Missing, ", ")
}

type AuthorityService struct {
	repo *repository.AuthorityRepository
	name func(string) string
	// seeded: las organizaciones a las que ya se les pasó la semilla en este
	// proceso. Pasarla otra vez no duplica (índice parcial); esto sólo ahorra
	// las inserciones en cada pedido.
	seeded sync.Map
}

func NewAuthorityService(repo *repository.AuthorityRepository, name func(string) string) *AuthorityService {
	if name == nil {
		name = func(string) string { return "" }
	}
	return &AuthorityService{repo: repo, name: name}
}

func (s *AuthorityService) Mode(orgID string) string { return s.repo.PolicyMode(orgID) }

// ensureSeed: una organización que sale de `off` recibe el catálogo v1 la
// primera vez que se le pregunta. Así basta el UPDATE del modo al desplegar.
func (s *AuthorityService) ensureSeed(orgID string) {
	if _, done := s.seeded.Load(orgID); done {
		return
	}
	seed, err := domain.LoadAuthoritySeed()
	if err != nil {
		lg.Error("authority seed: " + err.Error())
		return
	}
	if _, err := s.repo.Seed(orgID, seed); err != nil {
		lg.Error("authority seed of org " + orgID + ": " + err.Error())
		return
	}
	s.seeded.Store(orgID, true)
}

// currentRules: las vigentes, con la semilla puesta si el modo no es off.
func (s *AuthorityService) currentRules(orgID, mode string) ([]domain.AuthorityRule, error) {
	if mode != domain.PolicyOff {
		s.ensureSeed(orgID)
	}
	all, err := s.repo.Rules(orgID)
	if err != nil {
		return nil, err
	}
	return domain.CurrentRules(all), nil
}

// Outcome: lo que el mapa dice de una acción en una tarea.
type AuthorityOutcome struct {
	Mode  string
	Class domain.Classification
	// Chain: el dueño y su relevo. Vacío en clases 1 y 2.
	Chain        []string
	RoutedReason string
	Forbidden    error
}

// TaskFloor: el suelo de la tarea. Es donde se engancha el nivel de autonomía
// de la 501 (`manual`, `aprobar`); mientras no exista, no sube nada.
func TaskFloor(*domain.Task) domain.ActionClass { return 0 }

// Classify: la clase de `action` sobre `surface` en la tarea, para quien
// firma (`tokenOwner`). `ctx` decide la regla de Diego para `question.client`.
func (s *AuthorityService) Classify(task *domain.Task, tokenOwner, action, surface string, minClass domain.ActionClass,
	ctx *domain.RequestContext) (AuthorityOutcome, error) {
	out := AuthorityOutcome{Mode: s.Mode(task.OrgID)}
	rules, err := s.currentRules(task.OrgID, out.Mode)
	if err != nil {
		return out, err
	}
	cls, ferr := domain.Classify(rules, action, surface, TaskFloor(task), minClass)
	members := func(id string) bool { return s.repo.IsMember(task.OrgID, id) }
	assignees := s.repo.TaskAssignees(task.ID)
	if ferr != nil {
		out.Class, out.Forbidden, out.RoutedReason = cls, ferr, domain.RouteForbidden
		return out, nil
	}
	out.Class = cls
	// La regla de Diego: una pregunta al cliente sólo sale si cambia lo que
	// ve o paga. Si no, se decide dentro, con el dueño interno. Una regla fija
	// no se reencamina, mande como suelo o como la regla misma: en el segundo
	// caso el motivo queda `rule`, y mirar sólo el motivo la dejaba bajar.
	locked := cls.Reason == domain.ReasonLocked || (cls.Rule != nil && cls.Rule.Locked)
	if strings.EqualFold(strings.TrimSpace(action), domain.ActionQuestionClient) &&
		cls.Class == domain.ClassHuman && !locked && !ctx.ClientWouldNotice() {
		out.Class.Class, out.RoutedReason = domain.ClassAskOwner, domain.ReasonDecideInternally
		internal := &domain.AuthorityRule{OwnerKind: domain.OwnerTaskAssignee}
		out.Chain = domain.OwnerChain(internal, tokenOwner, assignees, members)
		return out, nil
	}
	if cls.Class >= domain.ClassAskOwner {
		out.Chain = domain.OwnerChain(cls.Rule, tokenOwner, assignees, members)
		if len(out.Chain) == 0 {
			out.Chain = []string{tokenOwner}
		}
	}
	return out, nil
}

func (s *AuthorityService) person(id string) *domain.RequestPerson {
	if id == "" {
		return nil
	}
	return &domain.RequestPerson{ID: id, Name: s.name(id)}
}

// ClassifyView: GET /authority/classify.
func (s *AuthorityService) ClassifyView(task *domain.Task, tokenOwner, action, surface string) (domain.AuthorityClassifyView, error) {
	o, err := s.Classify(task, tokenOwner, action, surface, 0, nil)
	if err != nil {
		return domain.AuthorityClassifyView{}, err
	}
	if o.Forbidden != nil {
		return domain.AuthorityClassifyView{}, o.Forbidden
	}
	v := domain.AuthorityClassifyView{Mode: o.Mode, Class: int(o.Class.Class), Reason: o.Class.Reason, Relay: []domain.RequestPerson{}}
	if o.RoutedReason != "" {
		v.Reason = o.RoutedReason
	}
	if o.Class.Rule != nil {
		rv := o.Class.Rule.View()
		v.Rule = &rv
	}
	for i, id := range o.Chain {
		if i == 0 {
			v.Owner = s.person(id)
			continue
		}
		v.Relay = append(v.Relay, *s.person(id))
	}
	return v, nil
}

// Rules: GET /authority/rules. `all` trae también las reemplazadas.
func (s *AuthorityService) Rules(orgID string, all bool) ([]domain.AuthorityRuleView, error) {
	mode := s.Mode(orgID)
	var rules []domain.AuthorityRule
	var err error
	if all {
		if mode != domain.PolicyOff {
			s.ensureSeed(orgID)
		}
		rules, err = s.repo.Rules(orgID)
	} else {
		rules, err = s.currentRules(orgID, mode)
	}
	if err != nil {
		return nil, err
	}
	domain.SortRulesForReading(rules)
	out := make([]domain.AuthorityRuleView, 0, len(rules))
	for _, r := range rules {
		out = append(out, r.View())
	}
	return out, nil
}

// AuthorityAuthor: quién escribe una regla. `ViaToken` lo pone sólo la rama
// PAT del middleware y nunca viaja en JSON.
type AuthorityAuthor struct {
	UserID   string
	Admin    bool
	ViaToken bool
}

// WriteRule: una regla nueva, o el reemplazo de una. Sólo un admin en persona.
func (s *AuthorityService) WriteRule(author AuthorityAuthor, req domain.WriteAuthorityRuleRequest) (*domain.AuthorityRuleView, error) {
	if author.ViaToken {
		return nil, ErrAuthorityInPerson
	}
	if !author.Admin {
		return nil, ErrAuthorityNotAdmin
	}
	class := domain.ActionClass(req.Class)
	switch {
	case !class.Valid():
		return nil, &AuthorityRuleError{Msg: "class is 1, 2, 3 or 4"}
	case !domain.ValidOwnerKind(req.OwnerKind):
		return nil, &AuthorityRuleError{Msg: "ownerKind is none, task_assignee, module_owner, token_owner, users or forbidden"}
	case strings.TrimSpace(req.Action) == "" || strings.TrimSpace(req.Surface) == "":
		return nil, &AuthorityRuleError{Msg: "action and surface are required"}
	case strings.TrimSpace(req.Why) == "":
		return nil, &AuthorityRuleError{Msg: "why is required: a rule says why it is the way it is"}
	case req.FallbackAfterMinutes < 0:
		return nil, &AuthorityRuleError{Msg: "fallbackAfterMinutes cannot be negative"}
	}
	owners := []string{}
	for _, id := range req.OwnerUserIDs {
		id = strings.TrimSpace(id)
		if id == "" {
			continue
		}
		if !s.repo.IsMember(req.OrgID, id) {
			return nil, &AuthorityRuleError{Msg: "owner " + id + " is not a member of the organization"}
		}
		owners = append(owners, id)
	}
	rule := &domain.AuthorityRule{
		OrgID: req.OrgID, Action: strings.ToLower(strings.TrimSpace(req.Action)),
		Surface: strings.ToLower(strings.TrimSpace(req.Surface)), Class: int16(class), Locked: req.Locked,
		Promotable: req.Promotable, OwnerKind: req.OwnerKind, FallbackAfterMinutes: req.FallbackAfterMinutes,
		Source: strings.TrimSpace(req.Source), Why: strings.TrimSpace(req.Why), CreatedByID: author.UserID,
	}
	rule.OwnerUserIDs, _ = json.Marshal(owners)
	if sup := strings.TrimSpace(req.Supersedes); sup != "" {
		old, err := s.repo.Rule(sup)
		if err != nil || old.OrgID != req.OrgID {
			return nil, repository.ErrAuthorityRuleNotFound
		}
		if old.Locked && (!rule.Locked || rule.Class < old.Class || (old.OwnerKind == domain.OwnerForbidden && rule.OwnerKind != domain.OwnerForbidden)) {
			return nil, ErrAuthorityLocked
		}
		rule.SupersedesID = old.ID
	}
	if err := s.repo.CreateRule(rule); err != nil {
		return nil, err
	}
	v := rule.View()
	return &v, nil
}

// RecordAction: lo que un agente hizo solo o hizo y avisa.
func (s *AuthorityService) RecordAction(task *domain.Task, callerID, via string, req domain.RecordActionRequest) (*domain.ActionRecordView, error) {
	t := strings.TrimSpace
	o, err := s.Classify(task, callerID, req.Action, req.Surface, 0, nil)
	if err != nil {
		return nil, err
	}
	if o.Forbidden != nil {
		return nil, o.Forbidden
	}
	if o.Mode == domain.PolicyEnforce && o.Class.Class >= domain.ClassAskOwner {
		return nil, ErrActionNeedsRequest
	}
	rec := &domain.ActionRecord{
		OrgID: task.OrgID, TaskID: task.ID, Action: strings.ToLower(t(req.Action)), Surface: strings.ToLower(t(req.Surface)),
		Class: int16(o.Class.Class), Summary: t(req.Summary), BackupRef: t(req.Backup), RevertRef: t(req.Revert),
		Verified: t(req.Verified), ByID: callerID, Via: domain.NormalizeVia(via),
	}
	if rec.Summary == "" {
		return nil, &AuthorityRuleError{Msg: "summary is required"}
	}
	if o.Class.Class == domain.ClassActAndTell {
		var missing []string
		if rec.BackupRef == "" {
			missing = append(missing, "backup")
		}
		if rec.RevertRef == "" {
			missing = append(missing, "revert")
		}
		if rec.Verified == "" {
			missing = append(missing, "verified")
		}
		if len(missing) > 0 {
			return nil, &ActionRecordIncompleteError{Missing: missing}
		}
	}
	links := []string{}
	for _, l := range req.Links {
		if l = t(l); l != "" {
			links = append(links, l)
		}
	}
	rec.Links, _ = json.Marshal(links)
	if err := s.repo.CreateAction(rec); err != nil {
		return nil, err
	}
	v := s.actionView(*rec)
	return &v, nil
}

func (s *AuthorityService) actionView(a domain.ActionRecord) domain.ActionRecordView {
	links := []string{}
	if len(a.Links) > 0 {
		_ = json.Unmarshal(a.Links, &links)
	}
	return domain.ActionRecordView{ID: a.ID, OrgID: a.OrgID, TaskID: a.TaskID, Action: a.Action, Surface: a.Surface,
		Class: int(a.Class), Summary: a.Summary, Backup: a.BackupRef, Revert: a.RevertRef, Verified: a.Verified,
		Links: links, By: domain.RequestPerson{ID: a.ByID, Name: s.name(a.ByID)}, Via: a.Via, CreatedAt: a.CreatedAt}
}

func (s *AuthorityService) ListActions(f repository.ActionFilter) ([]domain.ActionRecordView, error) {
	rows, err := s.repo.ListActions(f)
	if err != nil {
		return nil, err
	}
	out := make([]domain.ActionRecordView, 0, len(rows))
	for _, r := range rows {
		out = append(out, s.actionView(r))
	}
	return out, nil
}

// ─── El relevo de la clase 3 ─────────────────────────────────────────────────

// relayStep: a quién pasa un pedido de clase 3 cuyo dueño no contestó a
// tiempo, o "" si no toca.
func (s *AuthorityService) relayStep(q *domain.Request, task *domain.Task, now time.Time) string {
	if q.RuleID == "" || q.RoutedReason == domain.ReasonDecideInternally {
		return ""
	}
	rule, err := s.repo.Rule(q.RuleID)
	if err != nil {
		return ""
	}
	since := q.CreatedAt
	if q.RoutedAt != nil {
		since = *q.RoutedAt
	}
	if !domain.RelayDue(since, rule.FallbackAfterMinutes, now) {
		return ""
	}
	members := func(id string) bool { return s.repo.IsMember(q.OrgID, id) }
	chain := domain.OwnerChain(rule, q.RequestedByID, s.repo.TaskAssignees(task.ID), members)
	next, ok := domain.NextOwner(chain, q.RequestedOfID)
	if !ok {
		return ""
	}
	return next
}
