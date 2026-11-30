package service

import (
	"encoding/json"
	"errors"
	"strings"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// La clase de un pedido (command-and-control-605). En `shadow` se calcula y se
// guarda sin cambiar nada: mismo destinatario, mismo aviso. En `enforce` se
// aplica: una clase 1 o 2 no se pide, la 3 va al dueño que dice el mapa y la
// 4 trae su contexto. En `off`, como antes.

type requestPolicy struct {
	mode        string
	requestedOf string
	action      string
	surface     string
	ctx         *domain.RequestContext
	asked       *int16
	class       *int16
	ruleID      string
	reason      string
	routed      string
	routedAt    *time.Time
	changedOf   bool
	view        *domain.RequestClassification
	warnings    []string
}

func storedContext(raw []byte) *domain.RequestContext {
	if len(raw) == 0 {
		return nil
	}
	var c domain.RequestContext
	if json.Unmarshal(raw, &c) != nil {
		return nil
	}
	return &c
}

func classPtr(c domain.ActionClass) *int16 {
	v := int16(c)
	return &v
}

// classifyRequest: lo que el mapa dice del pedido, y a quién va. `of` es a
// quién lo dirigía quien llama; sólo `enforce` lo cambia.
func (s *RequestService) classifyRequest(task *domain.Task, callerID, of, action, surface string,
	minClass domain.ActionClass, ctx *domain.RequestContext) (*requestPolicy, error) {
	p := &requestPolicy{
		mode: s.authority.Mode(task.OrgID), requestedOf: of,
		action: strings.ToLower(strings.TrimSpace(action)), surface: strings.ToLower(strings.TrimSpace(surface)),
		ctx: ctx.Normalize(),
	}
	if minClass.Valid() {
		p.asked = classPtr(minClass)
	}
	if p.mode == domain.PolicyOff {
		return p, nil
	}
	if p.action == "" {
		// Un cliente viejo sin `action`: en `enforce` vale como clase 4 a quien
		// firma el token, y se le avisa. En sombra no hay nada que medir.
		if p.mode == domain.PolicyEnforce {
			p.class, p.routed = classPtr(domain.ClassHuman), domain.ReasonActionMissing
			p.setOwner(callerID)
			p.warnings = []string{domain.ReasonActionMissing}
			p.view = &domain.RequestClassification{Mode: p.mode, Class: int(domain.ClassHuman),
				Reason: domain.ReasonActionMissing, Owner: s.authority.person(callerID), WouldRoute: domain.RouteOwner}
		}
		return p, nil
	}
	o, err := s.authority.Classify(task, callerID, p.action, p.surface, minClass, p.ctx)
	if err != nil {
		return nil, err
	}
	p.class, p.reason, p.routed = classPtr(o.Class.Class), o.Class.Reason, o.RoutedReason
	if o.Class.Rule != nil {
		p.ruleID = o.Class.Rule.ID
	}
	view := &domain.RequestClassification{Mode: p.mode, Class: int(o.Class.Class), Reason: o.Class.Reason}
	if o.RoutedReason != "" {
		view.Reason = o.RoutedReason
	}
	if o.Class.Rule != nil {
		rv := o.Class.Rule.View()
		view.Rule = &rv
	}
	p.view = view
	switch {
	case o.Forbidden != nil:
		if p.mode == domain.PolicyEnforce {
			return nil, o.Forbidden
		}
		view.WouldRoute = domain.RouteForbidden
		return p, nil
	case o.Class.Class <= domain.ClassActAndTell:
		view.WouldRoute = domain.RouteRequestNotNeeded
	case o.RoutedReason == domain.ReasonDecideInternally:
		view.WouldRoute = domain.RouteDecideInternally
	default:
		view.WouldRoute = domain.RouteOwner
	}
	if len(o.Chain) > 0 {
		view.Owner = s.authority.person(o.Chain[0])
	}
	if p.mode != domain.PolicyEnforce {
		return p, nil
	}
	switch {
	case o.Class.Class <= domain.ClassActAndTell:
		return nil, ErrRequestNotNeeded
	case o.Class.Class == domain.ClassHuman && !p.ctx.CompleteForClassFour():
		return nil, ErrRequestContextMissing
	}
	p.setOwner(o.Chain[0])
	if o.Class.Class == domain.ClassAskOwner {
		now := s.now()
		p.routedAt = &now
	}
	return p, nil
}

func (p *requestPolicy) setOwner(id string) {
	if id != "" && id != p.requestedOf {
		p.requestedOf, p.changedOf = id, true
	}
}

func (p *requestPolicy) contextJSON() []byte {
	if p.ctx == nil {
		return nil
	}
	raw, _ := json.Marshal(p.ctx)
	return raw
}

// apply: en un pedido nuevo.
func (p *requestPolicy) apply(q *domain.Request) {
	q.Action, q.Surface, q.Context = p.action, p.surface, p.contextJSON()
	q.ActionClass, q.AskedClass, q.RuleID, q.RoutedReason, q.RoutedAt = p.class, p.asked, p.ruleID, p.routed, p.routedAt
	q.RequestedOfID = p.requestedOf
}

// fields: en un pedido que se rehace.
func (p *requestPolicy) fields(f map[string]any) {
	f["action"], f["surface"], f["context"] = p.action, p.surface, p.contextJSON()
	f["action_class"], f["asked_class"], f["rule_id"], f["routed_reason"] = p.class, p.asked, p.ruleID, p.routed
	if p.routedAt != nil {
		f["routed_at"] = p.routedAt
	}
	if p.changedOf {
		f["requested_of_id"] = p.requestedOf
	}
}

func (p *requestPolicy) annotate(v *domain.RequestView) {
	v.Classification = p.view
	v.Warnings = p.warnings
}

// answeredInPerson: una clase 4 hacia TCG o un cliente, en `enforce`, se
// contesta con el botón. Si no, «el agente apunta que dijo que sí» es una
// aprobación que no se puede comprobar.
func (s *RequestService) answeredInPerson(q *domain.Request) bool {
	if q.ActionClass == nil || domain.ActionClass(*q.ActionClass) != domain.ClassHuman || !domain.IsOutward(q.Surface) {
		return false
	}
	return s.authority.Mode(q.OrgID) == domain.PolicyEnforce
}

// Reroute: el relevo de la clase 3. Un pedido cuyo dueño no contestó en el
// plazo de su regla pasa al siguiente; lo de antes queda en el historial y se
// avisa al nuevo. Sólo en `enforce`: en sombra no se mueve nada. `now` llega
// de fuera para probarlo sin dormir. Devuelve cuántos se movieron.
func (s *RequestService) Reroute(now time.Time) (int, error) {
	orgs, err := s.authority.repo.OrgsInMode(domain.PolicyEnforce)
	if err != nil {
		return 0, err
	}
	open, err := s.authority.repo.OpenOwnerQuestions(orgs)
	if err != nil {
		return 0, err
	}
	moved := 0
	for i := range open {
		ok, err := s.rerouteOne(&open[i], now)
		if err != nil {
			return moved, err
		}
		if ok {
			moved++
		}
	}
	return moved, nil
}

// rerouteOne: mueve un pedido de la foto que leyó Reroute. La foto puede ser
// vieja —otra réplica lo movió entretanto—, y entonces la versión no casa y no
// se mueve ni se avisa dos veces.
func (s *RequestService) rerouteOne(q *domain.Request, now time.Time) (bool, error) {
	task, err := s.tasks.FindTask(q.TaskID)
	if err != nil {
		return false, nil
	}
	next := s.authority.relayStep(q, task, now)
	if next == "" {
		return false, nil
	}
	err = s.repo.Reissue(*q, map[string]any{
		"requested_of_id": next, "routed_reason": domain.ReasonFallback, "routed_at": now,
		"requested_by_id": q.RequestedByID, "via": q.Via,
	})
	if errors.Is(err, repository.ErrRequestNotOpen) {
		return false, nil // lo contestaron, lo rehicieron o lo movió otra réplica
	}
	if err != nil {
		return false, err
	}
	fresh, err := s.repo.Find(q.ID)
	if err != nil {
		return false, err
	}
	s.announce(domain.RequestUpdatedEvent, fresh)
	s.notify(fresh, task, "", fresh.Via)
	return true, nil
}
