package domain

import (
	"errors"
	"testing"
)

func seededRules(t *testing.T) []AuthorityRule {
	t.Helper()
	seed, err := LoadAuthoritySeed()
	if err != nil {
		t.Fatal(err)
	}
	rules := seed.SeedRules("org-1")
	for i := range rules {
		rules[i].ID = rules[i].Action + "@" + rules[i].Surface
	}
	return rules
}

// El catálogo entero, fila por fila, y la peor dimensión ganando: la regla, la
// regla fija, el suelo de la tarea y lo que pide el agente.
//
// Roturas que atrapa: quedarse con la menor de las dimensiones en vez de la
// mayor; olvidar la comprobación de `locked` (una regla más concreta y más
// baja dejaría hacer solo un merge en TCG); que la falta de regla sea clase 1.
func TestEveryActionClassifiesByTheWorstDimension(t *testing.T) {
	rules := seededRules(t)
	// Una regla más concreta que intenta bajar una fija: la fija manda.
	rules = append(rules, AuthorityRule{BaseModel: BaseModel{ID: "lower"}, Action: "merge",
		Surface: "tcg:proteus", Class: 1, OwnerKind: OwnerNone})
	cases := []struct {
		action, surface string
		floor, min      ActionClass
		want            ActionClass
		reason          string
	}{
		{"sandbox.run", "dwit:internal", 0, 0, 1, ReasonRule},
		{"sandbox.run", "tcg:basecamp", 0, 0, 1, ReasonRule},
		{"code.branch", "dwit:cac", 0, 0, 1, ReasonRule},
		{"code.draft_pr", "dwit:cac", 0, 0, 1, ReasonRule},
		{"comment.internal", "dwit:internal", 0, 0, 1, ReasonRule},
		{"doc.draft", "dwit:internal", 0, 0, 1, ReasonRule},
		{"decision.technical", "dwit:cac", 0, 0, 1, ReasonRule},
		{"decision.technical.uncertain", "dwit:cac", 0, 0, 3, ReasonRule},
		{"prod.data_change", "dwit:prod:cac", 0, 0, 2, ReasonRule},
		{"prod.data_change.irreversible", "dwit:prod:cac", 0, 0, 4, ReasonRule},
		{"prod.deploy", "dwit:cac", 0, 0, 2, ReasonRule},
		{"prod.deploy", "tcg:proteus", 0, 0, 4, ReasonRule},
		{"merge", "tcg:boaty", 0, 0, 4, ReasonRule},
		{"merge", "tcg:proteus", 0, 0, 4, ReasonLocked},
		{"message.internal", "dwit:cac", 0, 0, 4, ReasonRule},
		{"message.tcg", "tcg:basecamp", 0, 0, 4, ReasonRule},
		{"question.client", "tcg:basecamp", 0, 0, 4, ReasonRule},
		{"credential.use", "dwit:prod:cac", 0, 0, 4, ReasonRule},
		{"secret.obtain", "dwit:internal", 0, 0, 4, ReasonRule},
		{"human.step", "dwit:internal", 0, 0, 4, ReasonRule},
		{"money.spend", "dwit:internal", 0, 0, 4, ReasonRule},
		{"provisioning.apply", "server:gstd", 0, 0, 4, ReasonRule},
		{"scope.change", "tcg:proteus", 0, 0, 4, ReasonRule},
		{"product.behavior", "tcg:proteus", 0, 0, 4, ReasonRule},
		// Universal internal:* and client:* rules.
		{"code.branch", "internal:app", 0, 0, 1, ReasonRule},
		{"code.draft_pr", "internal:app", 0, 0, 1, ReasonRule},
		{"comment.internal", "internal:app", 0, 0, 1, ReasonRule},
		{"doc.draft", "internal:app", 0, 0, 1, ReasonRule},
		{"decision.technical", "internal:app", 0, 0, 1, ReasonRule},
		{"decision.technical.uncertain", "internal:app", 0, 0, 3, ReasonRule},
		{"prod.data_change", "internal:prod:app", 0, 0, 2, ReasonRule},
		{"prod.data_change.irreversible", "internal:prod:app", 0, 0, 4, ReasonRule},
		{"message.internal", "internal:app", 0, 0, 4, ReasonRule},
		{"prod.deploy", "client:app", 0, 0, 4, ReasonRule},
		{"merge", "client:app", 0, 0, 4, ReasonRule},
		{"message.client", "client:basecamp", 0, 0, 4, ReasonRule},
		{"question.client", "client:basecamp", 0, 0, 4, ReasonRule},
		{"scope.change", "client:basecamp", 0, 0, 4, ReasonRule},
		{"product.behavior", "client:basecamp", 0, 0, 4, ReasonRule},
		// Stack, architecture, and infrastructure decisions are internal-only.
		{"decision.stack", "internal:app", 0, 0, 1, ReasonRule},
		{"decision.stack", "dwit:cac", 0, 0, 1, ReasonRule},
		{"decision.stack.change", "internal:app", 0, 0, 3, ReasonRule},
		{"decision.stack.change", "dwit:cac", 0, 0, 3, ReasonRule},
		{"decision.architecture", "internal:app", 0, 0, 1, ReasonRule},
		{"decision.architecture", "dwit:cac", 0, 0, 1, ReasonRule},
		{"decision.architecture.change", "internal:app", 0, 0, 3, ReasonRule},
		{"decision.architecture.change", "dwit:cac", 0, 0, 3, ReasonRule},
		{"decision.infra", "internal:app", 0, 0, 1, ReasonRule},
		{"decision.infra", "dwit:cac", 0, 0, 1, ReasonRule},
		{"decision.infra.change", "internal:app", 0, 0, 3, ReasonRule},
		{"decision.infra.change", "dwit:cac", 0, 0, 3, ReasonRule},
		// Fuera de su superficie no hay regla: clase 4.
		{"code.branch", "tcg:proteus", 0, 0, 4, ReasonNoRule},
		// El suelo de la tarea y lo que pide el agente sólo suben.
		{"sandbox.run", "dwit:internal", 2, 0, 2, ReasonTaskFloor},
		{"prod.data_change", "dwit:prod:cac", 4, 0, 4, ReasonTaskFloor},
		{"sandbox.run", "dwit:internal", 0, 3, 3, ReasonAskedHigher},
		{"prod.data_change", "dwit:prod:cac", 1, 0, 2, ReasonRule},
		{"prod.data_change", "dwit:prod:cac", 0, 1, 2, ReasonRule},
	}
	for _, c := range cases {
		got, err := Classify(rules, c.action, c.surface, c.floor, c.min)
		if err != nil {
			t.Errorf("%s on %s: %v", c.action, c.surface, err)
			continue
		}
		if got.Class != c.want || got.Reason != c.reason {
			t.Errorf("%s on %s (floor %d, min %d) = class %d (%s), want %d (%s)",
				c.action, c.surface, c.floor, c.min, got.Class, got.Reason, c.want, c.reason)
		}
	}
	// Ninguna fila de la semilla se queda sin caso: una fila nueva pide el suyo.
	covered := map[string]bool{}
	for _, c := range cases {
		covered[c.action] = true
	}
	for _, r := range seededRules(t) {
		if !covered[r.Action] && r.OwnerKind != OwnerForbidden {
			t.Errorf("seed row %s on %s has no case in this table", r.Action, r.Surface)
		}
	}
}

// Lo que escribe al cliente final no se hace, y lo dice.
func TestWritingToTheFinalClientIsForbiddenAndSaysWhy(t *testing.T) {
	_, err := Classify(seededRules(t), "message.client_final", "client:final", 0, 0)
	if !errors.Is(err, ErrActionForbidden) {
		t.Fatalf("err = %v, want action-forbidden", err)
	}
	if msg := err.Error(); msg == "" || msg == ErrActionForbidden.Error() {
		t.Fatalf("the refusal does not say why: %q", msg)
	}
}

// Stack, architecture, and infrastructure decisions are locked out of client
// and TCG reach, and cannot be bypassed by concrete overrides or tie-breaking.
func TestStackArchitectureAndInfraAreForbiddenToClientsAndInternalOnly(t *testing.T) {
	rules := seededRules(t)
	for _, action := range []string{
		"decision.stack", "decision.stack.change",
		"decision.architecture", "decision.architecture.change",
		"decision.infra", "decision.infra.change",
	} {
		for _, surface := range []string{"client:acme", "client:basecamp", "client:final", "tcg:basecamp", "tcg:proteus"} {
			_, err := Classify(rules, action, surface, 0, 0)
			if !errors.Is(err, ErrActionForbidden) {
				t.Fatalf("%s on %s: err = %v, want action-forbidden", action, surface, err)
			}
			// A concrete non-locked override (Class 1 or Class 4) must still be forbidden.
			for _, override := range []AuthorityRule{
				{BaseModel: BaseModel{ID: "override-low"}, Action: action, Surface: surface, Class: 1, OwnerKind: OwnerNone},
				{BaseModel: BaseModel{ID: "override-high"}, Action: action, Surface: surface, Class: 4, OwnerKind: OwnerTokenOwner},
			} {
				withOverride := append(append([]AuthorityRule(nil), rules...), override)
				_, err := Classify(withOverride, action, surface, 0, 0)
				if !errors.Is(err, ErrActionForbidden) {
					t.Fatalf("%s on %s with %s: err = %v, want action-forbidden", action, surface, override.ID, err)
				}
			}
		}
		if !IsOutward("client:basecamp") || !IsOutward("tcg:basecamp") || IsOutward("internal:app") {
			t.Fatal("IsOutward must treat client: and tcg: as outward and internal: as inward")
		}
	}
	// Equal-specificity and equal-class tie-breaking prefers OwnerForbidden even when unlocked.
	tieRules := []AuthorityRule{
		{BaseModel: BaseModel{ID: "allow"}, Action: "decision.stack", Surface: "client:acme", Class: 4, OwnerKind: OwnerTokenOwner},
		{BaseModel: BaseModel{ID: "deny"}, Action: "decision.stack", Surface: "client:acme", Class: 4, OwnerKind: OwnerForbidden, Source: "tie-forbidden"},
	}
	if _, err := Classify(tieRules, "decision.stack", "client:acme", 0, 0); !errors.Is(err, ErrActionForbidden) {
		t.Fatalf("equal specificity/class tie-break did not prefer OwnerForbidden: %v", err)
	}
}

// El agente sube la clase y nunca la baja; lo que pidió de menos queda dicho.
//
// Rotura que atrapa: dejar que `minClass` mande en las dos direcciones (un
// agente declarando clase 1 una migración irreversible).
func TestAnAgentCanRaiseButNeverLowerAClass(t *testing.T) {
	rules := seededRules(t)
	up, _ := Classify(rules, "sandbox.run", "dwit:internal", 0, ClassHuman)
	if up.Class != ClassHuman || up.AskedLowerIgnored {
		t.Fatalf("raising: %+v", up)
	}
	down, _ := Classify(rules, "prod.data_change.irreversible", "dwit:prod:cac", 0, ClassActAlone)
	if down.Class != ClassHuman {
		t.Fatalf("an agent lowered a class 4 to %d", down.Class)
	}
	if !down.AskedLowerIgnored {
		t.Fatal("asking for less is not recorded")
	}
}

// Falla cerrado: lo que el mapa no conoce es clase 4 para quien firma el token.
//
// Roturas que atrapa: que la falta de regla sea clase 1 (todo lo nuevo se
// haría solo); que sin regla no haya a quién preguntarle.
func TestAnUnknownActionIsClassFourToTheTokenOwner(t *testing.T) {
	got, err := Classify(seededRules(t), "launch.rocket", "dwit:internal", 0, 0)
	if err != nil {
		t.Fatal(err)
	}
	if got.Class != ClassHuman || got.Rule != nil || got.Reason != ReasonNoRule {
		t.Fatalf("unknown action = %+v, want class 4 without rule", got)
	}
	chain := OwnerChain(got.Rule, "u-owner", []string{"u-assignee"}, func(string) bool { return true })
	if len(chain) != 1 || chain[0] != "u-owner" {
		t.Fatalf("owner chain = %v, want only the token owner", chain)
	}
	if got, _ := Classify(nil, "sandbox.run", "dwit:internal", 0, 0); got.Class != ClassHuman {
		t.Fatalf("with no map at all, class %d", got.Class)
	}
}

// El relevo nunca sale de la organización y se acaba al final de la lista.
func TestTheRelayStaysInsideTheOrganization(t *testing.T) {
	rule := &AuthorityRule{OwnerKind: OwnerTaskAssignee, OwnerUserIDs: []byte(`["u-mod","u-out","u-ana"]`)}
	chain := OwnerChain(rule, "u-owner", []string{"u-ana"}, func(id string) bool { return id != "u-out" })
	if want := []string{"u-ana", "u-mod"}; len(chain) != 2 || chain[0] != want[0] || chain[1] != want[1] {
		t.Fatalf("chain = %v, want %v", chain, want)
	}
	if next, ok := NextOwner(chain, "u-mod"); ok {
		t.Fatalf("past the end of the relay: %s", next)
	}
}
