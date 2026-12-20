package service

import (
	"encoding/json"
	"errors"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// newAuthorityFixture: la de los pedidos, con la organización en `mode` y el
// mapa migrado. Ana y Bea son miembros; it-0 es la tarea de las pruebas.
func newAuthorityFixture(t *testing.T, mode string) *requestFixture {
	t.Helper()
	f := newRequestFixture(t)
	if err := f.db.AutoMigrate(&domain.AuthorityRule{}, &domain.ActionRecord{}); err != nil {
		t.Fatal(err)
	}
	if err := repository.EnsureAuthorityIndexes(f.db); err != nil {
		t.Fatal(err)
	}
	org := &domain.Organization{Name: "Command and control", Slug: "cac-test", ActionPolicyMode: mode}
	org.ID = "org-1"
	if err := f.db.Create(org).Error; err != nil {
		t.Fatal(err)
	}
	return f
}

func (f *requestFixture) setMode(t *testing.T, mode string) {
	t.Helper()
	if err := f.db.Table("organizations").Where("id = ?", "org-1").Update("action_policy_mode", mode).Error; err != nil {
		t.Fatal(err)
	}
}

func (f *requestFixture) assign(t *testing.T, taskID string, users ...string) {
	t.Helper()
	for i, u := range users {
		if err := f.db.Create(&domain.ItemAssignee{ItemID: taskID, UserID: u, Primary: i == 0}).Error; err != nil {
			t.Fatal(err)
		}
	}
}

func (f *requestFixture) task(t *testing.T, id string) *domain.Task {
	t.Helper()
	it, err := f.svc.ResolveTask([]string{"org-1"}, id)
	if err != nil {
		t.Fatal(err)
	}
	return it
}

func (f *requestFixture) declare(t *testing.T, by, of string, kind domain.RequestKind, body, action, surface string,
	ctx *domain.RequestContext) (*domain.RequestView, error) {
	t.Helper()
	return f.declareOn(t, "it-0", by, of, kind, body, action, surface, ctx)
}

func (f *requestFixture) declareOn(t *testing.T, task, by, of string, kind domain.RequestKind, body, action, surface string,
	ctx *domain.RequestContext) (*domain.RequestView, error) {
	t.Helper()
	return f.svc.Create(f.task(t, task), by, domain.ViaMCP, domain.CreateRequestRequest{
		TaskID: task, Kind: kind, Summary: "Algo que pedir", Body: json.RawMessage(body), RequestedOf: of,
		Action: action, Surface: surface, Context: ctx,
	})
}

const obtainBody = `{"what":"El dato que falta","from":"Quien lo tenga"}`

var fullContext = &domain.RequestContext{Why: "Porque sí", IfYes: "Se publica", IfNo: "Se queda en borrador"}

func (f *requestFixture) requestCount(t *testing.T) int64 {
	t.Helper()
	var n int64
	f.db.Model(&domain.Request{}).Count(&n)
	return n
}

// Un token personal es la persona para los scopes, pero no para cambiar el
// mapa: si pudiera, un agente con el token de un superadmin bajaría la clase
// de lo que él mismo va a hacer (#84). Y una regla fija no se baja.
//
// Roturas que atrapa: quitar la comprobación de `ViaToken`; dejar que un
// miembro que no es admin escriba reglas; dejar bajar una regla `locked`.
func TestAPersonalTokenCannotRewriteTheAuthorityMap(t *testing.T) {
	f := newAuthorityFixture(t, domain.PolicyShadow)
	auth := f.svc.Authority()
	rules, err := auth.Rules("org-1", false)
	if err != nil || len(rules) == 0 {
		t.Fatalf("the seed is not there: %d rules, %v", len(rules), err)
	}
	var locked, open domain.AuthorityRuleView
	for _, r := range rules {
		if r.Action == "merge" {
			locked = r
		}
		if r.Action == "sandbox.run" {
			open = r
		}
	}
	lower := func(sup domain.AuthorityRuleView) domain.WriteAuthorityRuleRequest {
		return domain.WriteAuthorityRuleRequest{OrgID: "org-1", Action: sup.Action, Surface: sup.Surface, Class: 1,
			OwnerKind: domain.OwnerNone, Why: "que lo haga solo", Supersedes: sup.ID}
	}
	if _, err := auth.WriteRule(AuthorityAuthor{UserID: "u-ana", Admin: true, ViaToken: true}, lower(open)); !errors.Is(err, ErrAuthorityInPerson) {
		t.Fatalf("an admin's personal token wrote the map: %v", err)
	}
	if _, err := auth.WriteRule(AuthorityAuthor{UserID: "u-bea"}, lower(open)); !errors.Is(err, ErrAuthorityNotAdmin) {
		t.Fatalf("a member who is not an admin wrote the map: %v", err)
	}
	if _, err := auth.WriteRule(AuthorityAuthor{UserID: "u-ana", Admin: true}, lower(locked)); !errors.Is(err, ErrAuthorityLocked) {
		t.Fatalf("a locked rule was lowered: %v", err)
	}
	raise := lower(open)
	raise.Class = 3
	raise.OwnerKind = domain.OwnerTaskAssignee
	v, err := auth.WriteRule(AuthorityAuthor{UserID: "u-ana", Admin: true}, raise)
	if err != nil || v.SupersedesID != open.ID {
		t.Fatalf("an admin in person could not change the map: %+v, %v", v, err)
	}
	if _, err := auth.WriteRule(AuthorityAuthor{UserID: "u-ana", Admin: true}, raise); !errors.Is(err, repository.ErrAuthorityRuleReplaced) {
		t.Fatalf("one rule replaced twice: %v", err)
	}
	// A locked forbidden rule cannot be superseded by a non-forbidden Class 4 rule.
	var forbidden domain.AuthorityRuleView
	for _, r := range rules {
		if r.Action == "decision.stack" && r.Surface == "client:*" {
			forbidden = r
		}
	}
	if _, err := auth.WriteRule(AuthorityAuthor{UserID: "u-ana", Admin: true}, domain.WriteAuthorityRuleRequest{
		OrgID: "org-1", Action: forbidden.Action, Surface: forbidden.Surface, Class: 4, Locked: true,
		OwnerKind: domain.OwnerTokenOwner, Why: "try to unlock forbidden boundary", Supersedes: forbidden.ID,
	}); !errors.Is(err, ErrAuthorityLocked) {
		t.Fatalf("a locked forbidden rule was superseded by token_owner: %v", err)
	}
}

// En sombra el pedido sale igual que sin mapa —a la misma persona, con el
// mismo aviso— y sólo se guarda la clase y a quién habría ido.
//
// Roturas que atrapa: aplicar el reencaminado (o el «no hacía falta») en
// sombra; no guardar la clase.
func TestShadowModeStoresTheClassAndChangesNothing(t *testing.T) {
	f := newAuthorityFixture(t, domain.PolicyShadow)
	// Clase 2: en `enforce` no existiría; en sombra se deja y se avisa igual.
	v, err := f.declare(t, "u-ana", "bea", domain.RequestObtain, obtainBody, "prod.data_change", "dwit:prod:cac", nil)
	if err != nil {
		t.Fatal(err)
	}
	if v.RequestedOf.ID != "u-bea" {
		t.Fatalf("shadow rerouted the request to %s", v.RequestedOf.ID)
	}
	if v.Classification == nil || v.Classification.Class != 2 || v.Classification.WouldRoute != domain.RouteRequestNotNeeded ||
		v.Classification.Mode != domain.PolicyShadow {
		t.Fatalf("classification = %+v", v.Classification)
	}
	if len(f.inbox.sent) != 1 || f.inbox.sent[0].UserID != "u-bea" {
		t.Fatalf("notices = %+v, want one to Bea", f.inbox.sent)
	}
	q := f.find(t, v.Code)
	if q.ActionClass == nil || *q.ActionClass != 2 || q.RuleID == "" || q.Action != "prod.data_change" {
		t.Fatalf("stored: class %v rule %q action %q", q.ActionClass, q.RuleID, q.Action)
	}
	// Una clase 4 sin contexto tampoco se rechaza en sombra, y dice a quién iría.
	w, err := f.declare(t, "u-ana", "bea", domain.RequestObtain, obtainBody, "message.internal", "dwit:cac", nil)
	if err != nil {
		t.Fatal(err)
	}
	if w.RequestedOf.ID != "u-bea" || w.Classification.Owner == nil || w.Classification.Owner.ID != "u-ana" {
		t.Fatalf("requestedOf %s, would route to %+v", w.RequestedOf.ID, w.Classification.Owner)
	}
	// Sin acción, en sombra no hay nada que medir.
	plain := f.create(t, "it-0", "u-ana", "bea", domain.ViaMCP, domain.RequestObtain, obtainBody)
	if plain.Class != 0 || plain.Classification != nil || len(plain.Warnings) != 0 {
		t.Fatalf("a request without action got %+v", plain)
	}
	// Un mensaje a TCG sigue contestándose desde la terminal y desde Basecamp:
	// «contestar en persona» es de `enforce`. Cada uno en su tarea, para que
	// el comentario de Basecamp tenga un solo pedido que contestar.
	for _, by := range []string{"session", "basecamp"} {
		task := map[string]string{"session": "it-1", "basecamp": "it-2"}[by]
		m, err := f.declareOn(t, task, "u-ana", "ana", domain.RequestObtain, obtainBody, "message.tcg", "tcg:basecamp", nil)
		if err != nil {
			t.Fatal(err)
		}
		if m.Classification == nil || m.Classification.Class != 4 {
			t.Fatalf("message.tcg in shadow: %+v", m.Classification)
		}
		if by == "session" {
			if _, err := f.svc.Answer(f.find(t, m.Code), "u-ana", true, domain.RequestAnswer{Note: "sí"}); err != nil {
				t.Fatalf("shadow stopped a session from answering a message to TCG: %v", err)
			}
		} else if answered, _, err := f.svc.AnswerFromBasecamp("org-1", task, "u-ana", "sí, adelante"); err != nil || !answered {
			t.Fatalf("shadow stopped Basecamp from answering a message to TCG: %v, %v", answered, err)
		}
		if f.find(t, m.Code).Status == domain.RequestOpen {
			t.Fatalf("answered from %s, the request stayed open", by)
		}
	}
}

// Con la organización en `off` —todas menos la de cac— el mapa no existe:
// ni se clasifica un pedido, ni se siembra el catálogo al preguntar o al
// registrar una acción.
//
// Roturas que atrapa: clasificar en `off` (request_policy.go); sembrar el
// mapa fuera de `shadow` y `enforce` (authority.go), también al leer con `all`
// (Rules, authority.go:191).
func TestOffClassifiesNothingAndSeedsNothing(t *testing.T) {
	f := newAuthorityFixture(t, domain.PolicyOff)
	v, err := f.declare(t, "u-ana", "bea", domain.RequestObtain, obtainBody, "message.tcg", "tcg:basecamp", nil)
	if err != nil {
		t.Fatal(err)
	}
	if v.Classification != nil || v.Class != 0 || len(v.Warnings) != 0 || v.RequestedOf.ID != "u-bea" {
		t.Fatalf("off classified a request: %+v", v)
	}
	if q := f.find(t, v.Code); q.ActionClass != nil || q.RuleID != "" {
		t.Fatalf("off stored class %v rule %q", q.ActionClass, q.RuleID)
	}
	auth := f.svc.Authority()
	if _, err := auth.ClassifyView(f.task(t, "it-0"), "u-ana", "message.tcg", "tcg:basecamp"); err != nil {
		t.Fatal(err)
	}
	if _, err := auth.RecordAction(f.task(t, "it-0"), "u-ana", domain.ViaMCP, domain.RecordActionRequest{TaskID: "it-0",
		Action: "sandbox.run", Surface: "dwit:internal", Summary: "Un script"}); err != nil {
		t.Fatal(err)
	}
	// Leer el mapa entero, con las reemplazadas, tampoco lo siembra en off.
	if got, err := auth.Rules("org-1", true); err != nil || len(got) != 0 {
		t.Fatalf("off listed %d rules (%v)", len(got), err)
	}
	var rules int64
	f.db.Model(&domain.AuthorityRule{}).Count(&rules)
	if rules != 0 {
		t.Fatalf("off seeded %d authority rules", rules)
	}
}

// En `enforce` lo que no necesitaba a una persona no se pide, una clase 4
// llega con su contexto a quien firma, y un cliente viejo sin `action` vale
// como clase 4 con un aviso.
//
// Roturas que atrapa: dejar pasar una clase 1 o 2; no exigir el contexto de
// la clase 4; respetar el `requestedOf` del agente en una aprobación que es
// de quien firma.
func TestEnforceRefusesARequestThatDidNotNeedAPerson(t *testing.T) {
	f := newAuthorityFixture(t, domain.PolicyEnforce)
	for _, action := range []string{"sandbox.run", "prod.data_change"} {
		surface := "dwit:internal"
		if action == "prod.data_change" {
			surface = "dwit:prod:cac"
		}
		if _, err := f.declare(t, "u-ana", "", domain.RequestObtain, obtainBody, action, surface, nil); !errors.Is(err, ErrRequestNotNeeded) {
			t.Fatalf("%s: %v, want request-not-needed", action, err)
		}
	}
	if n := f.requestCount(t); n != 0 {
		t.Fatalf("%d requests stored after refusing", n)
	}
	if _, err := f.declare(t, "u-ana", "bea", domain.RequestObtain, obtainBody, "message.internal", "dwit:cac", nil); !errors.Is(err, ErrRequestContextMissing) {
		t.Fatalf("class 4 without context: %v", err)
	}
	v, err := f.declare(t, "u-ana", "bea", domain.RequestObtain, obtainBody, "message.internal", "dwit:cac", fullContext)
	if err != nil {
		t.Fatal(err)
	}
	if v.RequestedOf.ID != "u-ana" || v.Class != 4 || v.Context == nil || v.Context.Why == "" {
		t.Fatalf("a message is approved by whoever signs it: %+v", v)
	}
	old := f.create(t, "it-0", "u-ana", "bea", domain.ViaMCP, domain.RequestObtain, obtainBody)
	if old.RequestedOf.ID != "u-ana" || old.Class != 4 || len(old.Warnings) != 1 || old.Warnings[0] != domain.ReasonActionMissing {
		t.Fatalf("a request without action in enforce: %+v", old)
	}
	// Rehacer uno con una acción que no necesita a nadie también se niega.
	sandbox := "sandbox.run"
	surface := "dwit:internal"
	if _, err := f.svc.Update(f.find(t, v.Code), "u-ana", domain.ViaMCP, domain.UpdateRequestRequest{Action: &sandbox, Surface: &surface}); !errors.Is(err, ErrRequestNotNeeded) {
		t.Fatalf("re-issuing as class 1: %v", err)
	}
}

// La regla de Diego: una pregunta al cliente sólo sale si cambia lo que ve o
// paga. Si no, se decide dentro, con quien lleva la tarea.
//
// Roturas que atrapa: mandarla igual a quien firma (afuera); no mirar la
// marca; aceptar la marca sin su porqué.
func TestAClientQuestionThatChangesNothingStaysInside(t *testing.T) {
	f := newAuthorityFixture(t, domain.PolicyEnforce)
	f.assign(t, "it-0", "u-bea")
	inside, err := f.declare(t, "u-ana", "", domain.RequestObtain, obtainBody, "question.client", "tcg:basecamp",
		&domain.RequestContext{Why: "Para saber el color"})
	if err != nil {
		t.Fatal(err)
	}
	if inside.Class != 3 || inside.RoutedReason != domain.ReasonDecideInternally || inside.RequestedOf.ID != "u-bea" {
		t.Fatalf("a question that changes nothing for the client: class %d, %q, to %s",
			inside.Class, inside.RoutedReason, inside.RequestedOf.ID)
	}
	yes := true
	noWhy := &domain.RequestContext{ChangesWhatClientSeesOrPays: &yes, IfYes: "a", IfNo: "b"}
	if v, err := f.declare(t, "u-ana", "", domain.RequestObtain, obtainBody, "question.client", "tcg:basecamp", noWhy); err != nil || v.Class != 3 {
		t.Fatalf("the mark without its why counted: %+v, %v", v, err)
	}
	out := &domain.RequestContext{ChangesWhatClientSeesOrPays: &yes, Why: "Cambia el precio", IfYes: "a", IfNo: "b"}
	v, err := f.declare(t, "u-ana", "", domain.RequestObtain, obtainBody, "question.client", "tcg:basecamp", out)
	if err != nil {
		t.Fatal(err)
	}
	if v.Class != 4 || v.RequestedOf.ID != "u-ana" || v.RoutedReason != "" {
		t.Fatalf("a question that changes what the client pays: class %d to %s (%q)", v.Class, v.RequestedOf.ID, v.RoutedReason)
	}
	// Una regla fija de clase 4 no se baja a 3 aunque la pregunta no cambie
	// nada: la fija un admin justo para que no se decida dentro.
	auth := f.svc.Authority()
	rules, _ := auth.Rules("org-1", false)
	var question domain.AuthorityRuleView
	for _, r := range rules {
		if r.Action == domain.ActionQuestionClient && r.Surface == "tcg:*" {
			question = r
		}
	}
	if _, err := auth.WriteRule(AuthorityAuthor{UserID: "u-ana", Admin: true}, domain.WriteAuthorityRuleRequest{
		OrgID: "org-1", Action: question.Action, Surface: question.Surface, Class: 4, Locked: true,
		OwnerKind: domain.OwnerTokenOwner, Why: "toda pregunta a este cliente pasa por quien firma", Supersedes: question.ID,
	}); err != nil {
		t.Fatal(err)
	}
	fixed, err := f.declare(t, "u-ana", "", domain.RequestObtain, obtainBody, "question.client", "tcg:basecamp", fullContext)
	if err != nil {
		t.Fatal(err)
	}
	if fixed.Class != 4 || fixed.RoutedReason != "" || fixed.RequestedOf.ID != "u-ana" {
		t.Fatalf("a locked client question was decided inside: class %d, %q, to %s", fixed.Class, fixed.RoutedReason, fixed.RequestedOf.ID)
	}
}

// Una clase 4 hacia TCG o un cliente se contesta en persona: ni una sesión
// ni un comentario en Basecamp la contestan. Una clase 4 interna, sí.
//
// Roturas que atrapa: quitar la comprobación en Answer; olvidar la de
// AnswerFromBasecamp; aplicarla a lo interno.
func TestAnOutwardClassFourIsAnsweredInPerson(t *testing.T) {
	f := newAuthorityFixture(t, domain.PolicyEnforce)
	v, err := f.declare(t, "u-ana", "", domain.RequestObtain, obtainBody, "message.tcg", "tcg:basecamp", fullContext)
	if err != nil {
		t.Fatal(err)
	}
	q := f.find(t, v.Code)
	if _, err := f.svc.Answer(q, "u-ana", true, domain.RequestAnswer{Note: "sí"}); !errors.Is(err, ErrAnswerInPerson) {
		t.Fatalf("a session answered an outward class 4: %v", err)
	}
	answered, _, err := f.svc.AnswerFromBasecamp("org-1", "it-0", "u-ana", "sí, adelante")
	if err != nil || answered {
		t.Fatalf("a Basecamp comment answered an outward class 4: %v, %v", answered, err)
	}
	if f.find(t, v.Code).Status != domain.RequestOpen {
		t.Fatal("the request did not stay open")
	}
	if _, err := f.svc.Answer(q, "u-ana", false, domain.RequestAnswer{Note: "sí"}); err != nil {
		t.Fatalf("the button could not answer it: %v", err)
	}
	inner, err := f.declare(t, "u-ana", "", domain.RequestObtain, obtainBody, "message.internal", "dwit:cac", fullContext)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := f.svc.Answer(f.find(t, inner.Code), "u-ana", true, domain.RequestAnswer{Note: "sí"}); err != nil {
		t.Fatalf("an internal class 4 is still answered from the terminal: %v", err)
	}
}

// Una pregunta al dueño que no contesta pasa al siguiente justo al vencer el
// plazo, se avisa al nuevo y lo de antes queda en el historial. Al final del
// relevo no se mueve más. Con `now` inyectado: sin dormir.
//
// Roturas que atrapa: comparar el plazo con `>` (en el minuto exacto no se
// mueve); moverlo antes de tiempo; dar la vuelta al relevo.
func TestAnUnansweredOwnerQuestionMovesToTheNext(t *testing.T) {
	f := newAuthorityFixture(t, domain.PolicyEnforce)
	f.assign(t, "it-0", "u-ana")
	auth := f.svc.Authority()
	rules, _ := auth.Rules("org-1", false)
	var uncertain domain.AuthorityRuleView
	for _, r := range rules {
		if r.Action == "decision.technical.uncertain" && r.Surface == "dwit:*" {
			uncertain = r
		}
	}
	if _, err := auth.WriteRule(AuthorityAuthor{UserID: "u-ana", Admin: true}, domain.WriteAuthorityRuleRequest{
		OrgID: "org-1", Action: uncertain.Action, Surface: uncertain.Surface, Class: 3,
		OwnerKind: domain.OwnerTaskAssignee, OwnerUserIDs: []string{"u-bea"}, FallbackAfterMinutes: 60,
		Why: "relevo de prueba", Supersedes: uncertain.ID,
	}); err != nil {
		t.Fatal(err)
	}
	t0 := time.Date(2026, 11, 30, 9, 0, 0, 0, time.UTC)
	f.svc.now = func() time.Time { return t0 }
	v, err := f.declare(t, "u-bea", "", domain.RequestObtain, obtainBody, "decision.technical.uncertain", "dwit:cac", nil)
	if err != nil {
		t.Fatal(err)
	}
	if v.RequestedOf.ID != "u-ana" || v.Class != 3 {
		t.Fatalf("an owner question went to %s (class %d), want the assignee", v.RequestedOf.ID, v.Class)
	}
	f.inbox.sent = nil
	if n, err := f.svc.Reroute(t0.Add(59 * time.Minute)); err != nil || n != 0 {
		t.Fatalf("before the deadline: moved %d, %v", n, err)
	}
	// Dos réplicas: la otra leyó la misma foto antes de que ésta lo moviera.
	stale, err := f.svc.authority.repo.OpenOwnerQuestions([]string{"org-1"})
	if err != nil || len(stale) != 1 {
		t.Fatalf("open owner questions: %d, %v", len(stale), err)
	}
	if n, err := f.svc.Reroute(t0.Add(60 * time.Minute)); err != nil || n != 1 {
		t.Fatalf("on the deadline: moved %d, %v", n, err)
	}
	if ok, err := f.svc.rerouteOne(&stale[0], t0.Add(60*time.Minute)); err != nil || ok {
		t.Fatalf("a second replica with the old snapshot moved it again: %v, %v", ok, err)
	}
	q := f.find(t, v.Code)
	if q.RequestedOfID != "u-bea" || q.RoutedReason != domain.ReasonFallback || q.Version != 2 {
		t.Fatalf("after the relay: to %s, %q, version %d", q.RequestedOfID, q.RoutedReason, q.Version)
	}
	if len(f.inbox.sent) != 1 || f.inbox.sent[0].UserID != "u-bea" {
		t.Fatalf("notices = %+v, want one to the next owner", f.inbox.sent)
	}
	if hist, _ := repository.NewRequestRepository(f.db).History(q.ID); len(hist) != 1 {
		t.Fatalf("history has %d versions, want the one before the relay", len(hist))
	}
	if n, _ := f.svc.Reroute(t0.Add(10 * time.Hour)); n != 0 {
		t.Fatalf("past the end of the relay it moved %d", n)
	}
	// En sombra no se mueve nada.
	f.setMode(t, domain.PolicyShadow)
	if n, _ := f.svc.Reroute(t0.Add(20 * time.Hour)); n != 0 {
		t.Fatalf("the relay moved %d requests in shadow", n)
	}
}

// Una acción de clase 2 lleva respaldo, vuelta atrás y la lectura de después;
// una de clase 1 no. Y en `enforce` lo que es de una persona no se registra
// como hecho.
//
// Roturas que atrapa: no exigir uno de los tres; exigirlos en la clase 1;
// dejar registrar una clase 4 como hecha.
func TestAClassTwoActionNeedsBackupRevertAndCheck(t *testing.T) {
	f := newAuthorityFixture(t, domain.PolicyShadow)
	auth := f.svc.Authority()
	task := f.task(t, "it-0")
	full := domain.RecordActionRequest{TaskID: "it-0", Action: "prod.data_change", Surface: "dwit:prod:cac",
		Summary: "Cambio de datos", Backup: "dwit_backup.tabla_20261130", Revert: "restore.sql", Verified: "SELECT count(*) = 3"}
	for _, missing := range []string{"backup", "revert", "verified"} {
		req := full
		switch missing {
		case "backup":
			req.Backup = ""
		case "revert":
			req.Revert = ""
		case "verified":
			req.Verified = ""
		}
		_, err := auth.RecordAction(task, "u-ana", domain.ViaMCP, req)
		var inc *ActionRecordIncompleteError
		if !errors.As(err, &inc) || len(inc.Missing) != 1 || inc.Missing[0] != missing {
			t.Fatalf("without %s: %v", missing, err)
		}
	}
	v, err := auth.RecordAction(task, "u-ana", domain.ViaMCP, full)
	if err != nil || v.Class != 2 {
		t.Fatalf("a complete class 2: %+v, %v", v, err)
	}
	solo, err := auth.RecordAction(task, "u-ana", domain.ViaMCP, domain.RecordActionRequest{TaskID: "it-0",
		Action: "sandbox.run", Surface: "dwit:internal", Summary: "Un script"})
	if err != nil || solo.Class != 1 {
		t.Fatalf("a class 1 without backup: %+v, %v", solo, err)
	}
	list, err := auth.ListActions(repository.ActionFilter{OrgIDs: []string{"org-1"}, TaskID: "it-0"})
	if err != nil || len(list) != 2 {
		t.Fatalf("listed %d actions, %v", len(list), err)
	}
	f.setMode(t, domain.PolicyEnforce)
	if _, err := auth.RecordAction(task, "u-ana", domain.ViaMCP, domain.RecordActionRequest{TaskID: "it-0",
		Action: "message.internal", Surface: "dwit:cac", Summary: "Mandé un mensaje"}); !errors.Is(err, ErrActionNeedsRequest) {
		t.Fatalf("a class 4 logged as done in enforce: %v", err)
	}
}

// «No debió llegarme»: sólo lo marca la persona a quien se le pidió, con una
// de las cinco razones, no cambia el estado del pedido y marcar otra vez
// sustituye la marca.
//
// Roturas que atrapa: que marque otra persona; aceptar una razón que no es de
// las cinco; que la marca cierre o retire el pedido; que no se guarde o que
// la segunda marca se sume en vez de sustituir.
func TestOnlyTheAddresseeMarksARequestAsMisrouted(t *testing.T) {
	f := newAuthorityFixture(t, domain.PolicyShadow)
	v := f.create(t, "it-0", "u-ana", "Bea Gil", domain.ViaMCP, domain.RequestTest, testBody)
	q := f.find(t, v.Code)

	if _, err := f.svc.MarkMisrouted(q, "u-ana", domain.MarkMisroutedRequest{Reason: "wrong_person"}); !errors.Is(err, ErrRequestNotYours) {
		t.Fatalf("only Bea marks it: %v", err)
	}
	if _, err := f.svc.MarkMisrouted(q, "u-bea", domain.MarkMisroutedRequest{Reason: "because"}); !errors.Is(err, ErrMisroutedReason) {
		t.Fatalf("a reason outside the closed set is refused: %v", err)
	}
	got, err := f.svc.MarkMisrouted(q, "u-bea", domain.MarkMisroutedRequest{Reason: "ours_to_decide", Note: " lo decidimos nosotros "})
	if err != nil {
		t.Fatal(err)
	}
	if got.Status != domain.RequestOpen || got.Misrouted == nil || got.Misrouted.Reason != "ours_to_decide" || got.Misrouted.Note != "lo decidimos nosotros" || got.Misrouted.ByID != "u-bea" {
		t.Fatalf("marked, still open: %+v", got)
	}
	again, err := f.svc.MarkMisrouted(f.find(t, v.Code), "u-bea", domain.MarkMisroutedRequest{Reason: "already_answered"})
	if err != nil || again.Misrouted.Reason != "already_answered" || again.Misrouted.Note != "" {
		t.Fatalf("the second mark replaces the first: %+v %v", again, err)
	}
	if reread := f.svc.View(f.find(t, v.Code), "u-bea", false); reread.Misrouted == nil || reread.Misrouted.Reason != "already_answered" {
		t.Fatalf("the mark is stored: %+v", reread.Misrouted)
	}
}

// Universal internal:* / client:* boundary: stack, architecture, and infra
// decisions stay internal (Class 1 within standards, Class 3 on change) and
// are strictly forbidden on client:* and tcg:* surfaces. Universal client:*
// questions without ClientWouldNotice still reroute to Class 3, while
// outward client:* Class 4 requests require answer-in-person.
func TestUniversalClientBoundaryAndStackInfraInternalOnly(t *testing.T) {
	f := newAuthorityFixture(t, domain.PolicyEnforce)
	f.assign(t, "it-0", "u-bea")
	auth := f.svc.Authority()
	task := f.task(t, "it-0")

	// Stack, architecture, and infra decisions are forbidden toward clients and TCG.
	for _, action := range []string{
		"decision.stack", "decision.stack.change",
		"decision.architecture", "decision.architecture.change",
		"decision.infra", "decision.infra.change",
	} {
		for _, surface := range []string{"client:basecamp", "tcg:basecamp"} {
			if _, err := auth.ClassifyView(task, "u-ana", action, surface); !errors.Is(err, domain.ErrActionForbidden) {
				t.Fatalf("ClassifyView(%s, %s) = %v, want action-forbidden", action, surface, err)
			}
			if _, err := f.declare(t, "u-ana", "", domain.RequestObtain, obtainBody, action, surface, fullContext); !errors.Is(err, domain.ErrActionForbidden) {
				t.Fatalf("Create(%s, %s) = %v, want action-forbidden", action, surface, err)
			}
		}
	}

	// Within house standards on internal:* and dwit:*, they are Class 1 (act & log).
	for _, action := range []string{"decision.stack", "decision.architecture", "decision.infra"} {
		for _, surface := range []string{"internal:app", "dwit:cac"} {
			if _, err := f.declare(t, "u-ana", "", domain.RequestObtain, obtainBody, action, surface, nil); !errors.Is(err, ErrRequestNotNeeded) {
				t.Fatalf("Create(%s, %s) = %v, want request-not-needed", action, surface, err)
			}
			rec, err := auth.RecordAction(task, "u-ana", domain.ViaMCP, domain.RecordActionRequest{
				TaskID: "it-0", Action: action, Surface: surface, Summary: "Followed house standard",
			})
			if err != nil || rec.Class != 1 {
				t.Fatalf("RecordAction(%s, %s) = (%+v, %v), want class 1", action, surface, rec, err)
			}
		}
	}

	// Stack, architecture, and infra changes on internal:* route to Class 3 internal owner.
	for _, action := range []string{"decision.stack.change", "decision.architecture.change", "decision.infra.change"} {
		v, err := f.declare(t, "u-ana", "", domain.RequestObtain, obtainBody, action, "internal:app", nil)
		if err != nil {
			t.Fatalf("Create(%s, internal:app): %v", action, err)
		}
		if v.Class != 3 || v.RequestedOf.ID != "u-bea" {
			t.Fatalf("%s on internal:app: class %d to %s, want class 3 to u-bea", action, v.Class, v.RequestedOf.ID)
		}
	}

	// Universal question.client on client:* without ClientWouldNotice stays internal (Class 3).
	inside, err := f.declare(t, "u-ana", "", domain.RequestObtain, obtainBody, "question.client", "client:email",
		&domain.RequestContext{Why: "Clarify spacing"})
	if err != nil {
		t.Fatal(err)
	}
	if inside.Class != 3 || inside.RoutedReason != domain.ReasonDecideInternally || inside.RequestedOf.ID != "u-bea" {
		t.Fatalf("universal question.client without notice: class %d (%q) to %s", inside.Class, inside.RoutedReason, inside.RequestedOf.ID)
	}

	// Universal message.client on client:* is outward Class 4 and must be answered in person.
	outward, err := f.declare(t, "u-ana", "", domain.RequestApproveMessage, `{"draft":"Hello","destination":"client channel"}`, "message.client", "client:email", fullContext)
	if err != nil {
		t.Fatal(err)
	}
	if outward.Class != 4 {
		t.Fatalf("message.client class = %d, want 4", outward.Class)
	}
	if _, err := f.svc.Answer(f.find(t, outward.Code), "u-ana", true, domain.RequestAnswer{Note: "approved"}); !errors.Is(err, ErrAnswerInPerson) {
		t.Fatalf("session answered outward client:* class 4: %v", err)
	}
}

// An organization that was previously seeded with 605-seed-1 automatically
// receives missing 605-seed-2 rules on the next service check, without
// overwriting custom rules the org already configured.
func TestSeededOrgReceivesAdditiveUniversalRulesWithoutClobberingCustom(t *testing.T) {
	f := newAuthorityFixture(t, domain.PolicyEnforce)
	fullSeed, err := domain.LoadAuthoritySeed()
	if err != nil {
		t.Fatal(err)
	}
	var v1Rules []domain.AuthoritySeedRule
	for _, r := range fullSeed.Rules {
		if r.Batch != "605-seed-2" {
			v1Rules = append(v1Rules, r)
		}
	}
	repo := repository.NewAuthorityRepository(f.db)
	if _, err := repo.Seed("org-1", domain.AuthoritySeed{Batch: fullSeed.Batch, Rules: v1Rules}); err != nil {
		t.Fatal(err)
	}
	custom := &domain.AuthorityRule{
		OrgID:       "org-1",
		Action:      "decision.infra.change",
		Surface:     "internal:*",
		Class:       4,
		OwnerKind:   domain.OwnerTokenOwner,
		Why:         "custom policy kept across additive seed",
		CreatedByID: "u-ana",
	}
	if err := repo.CreateRule(custom); err != nil {
		t.Fatal(err)
	}

	// Fresh AuthorityService (empty in-memory seeded cache, simulating restart/deploy).
	freshAuth := NewAuthorityService(repo, f.svc.authority.name)
	task := f.task(t, "it-0")

	// Missing 605-seed-2 forbidden boundary is now active.
	if _, err := freshAuth.ClassifyView(task, "u-ana", "decision.stack", "client:app"); !errors.Is(err, domain.ErrActionForbidden) {
		t.Fatalf("additive seed did not apply client boundary: %v", err)
	}
	// Custom rule for decision.infra.change on internal:* was preserved (class 4, not downgraded to 3).
	view, err := freshAuth.ClassifyView(task, "u-ana", "decision.infra.change", "internal:app")
	if err != nil {
		t.Fatal(err)
	}
	if view.Class != 4 || view.Rule == nil || view.Rule.ID != custom.ID {
		t.Fatalf("custom rule was overwritten: %+v", view)
	}
}
