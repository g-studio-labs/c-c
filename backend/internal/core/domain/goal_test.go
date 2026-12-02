package domain

import (
	"errors"
	"strings"
	"testing"
	"time"
)

func readyGoal() *Goal {
	return &Goal{OwnerUserID: "u-ana", Status: GoalSpecified, DoneCriterion: "las 13 cerradas",
		SpecPageID: "page-1", BudgetUSD: 40}
}

// Activar una meta es autorizar a los agentes a gastar en ella: sólo su dueño,
// en persona. Roturas que atrapa: mirar sólo quién es (y no ViaToken), dejar
// pasar a un superadmin que no es el dueño, o no mirar al dueño.
func TestOnlyTheOwnerInPersonActivatesAGoal(t *testing.T) {
	for _, c := range []struct {
		name   string
		claims *ClaimsJWT
		ok     bool
	}{
		{"el dueño en la app", &ClaimsJWT{UserID: "u-ana"}, true},
		{"el dueño con su token", &ClaimsJWT{UserID: "u-ana", ViaToken: true}, false},
		{"otra persona en la app", &ClaimsJWT{UserID: "u-bea"}, false},
		{"un superadmin en persona que no es el dueño", &ClaimsJWT{UserID: "u-root", Superadmin: true}, false},
		{"nadie", nil, false},
	} {
		t.Run(c.name, func(t *testing.T) {
			err := GoalTransitionCheck(c.claims, readyGoal(), GoalActive, 2)
			if c.ok && err != nil {
				t.Fatalf("tenía que poder activarla: %v", err)
			}
			if !c.ok && !errors.Is(err, ErrGoalOwnerInPerson) {
				t.Fatalf("tenía que negarse con goal-owner-in-person: %v", err)
			}
		})
	}
}

// La trampa #84: los claims de un token copian `Superadmin`. Un superadmin
// dueño de la meta que entra con su token no la activa.
func TestATokenCannotActivateEvenAsSuperadmin(t *testing.T) {
	c := &ClaimsJWT{UserID: "u-ana", Superadmin: true, ViaToken: true}
	if err := GoalTransitionCheck(c, readyGoal(), GoalActive, 1); !errors.Is(err, ErrGoalOwnerInPerson) {
		t.Fatalf("un token de superadmin activó una meta: %v", err)
	}
	if err := GoalOwnerInPerson(c, readyGoal()); err == nil {
		t.Fatal("y tampoco fija el presupuesto ni cambia el dueño")
	}
}

// Para activarse le hacen falta las cuatro cosas, y el rechazo dice cuáles.
// Roturas que atrapa: quitar cualquiera de las cuatro comprobaciones.
func TestActivationNeedsCriterionSpecBudgetAndAPiece(t *testing.T) {
	owner := &ClaimsJWT{UserID: "u-ana"}
	for _, c := range []struct {
		missing string
		spoil   func(g *Goal) int64
	}{
		{"done criterion", func(g *Goal) int64 { g.DoneCriterion = "  "; return 1 }},
		{"spec page", func(g *Goal) int64 { g.SpecPageID = ""; return 1 }},
		{"budget above 0", func(g *Goal) int64 { g.BudgetUSD = 0; return 1 }},
		{"at least one open piece", func(*Goal) int64 { return 0 }},
	} {
		t.Run(c.missing, func(t *testing.T) {
			g := readyGoal()
			open := c.spoil(g)
			var notReady *GoalNotReadyError
			if err := GoalTransitionCheck(owner, g, GoalActive, open); !errors.As(err, &notReady) {
				t.Fatalf("se activó sin %s: %v", c.missing, err)
			}
			if len(notReady.Missing) != 1 || notReady.Missing[0] != c.missing {
				t.Fatalf("el rechazo dice qué falta: %v", notReady.Missing)
			}
		})
	}
}

// Una meta no se da por hecha con piezas abiertas, como un padre con
// subtareas; abandonarla sí se puede. Hecha y abandonada son finales.
func TestAGoalWithOpenPiecesIsNotDone(t *testing.T) {
	agent := &ClaimsJWT{UserID: "u-bea", ViaToken: true}
	g := readyGoal()
	g.Status = GoalActive
	var open *GoalPiecesOpenError
	if err := GoalTransitionCheck(agent, g, GoalDone, 2); !errors.As(err, &open) || open.Open != 2 {
		t.Fatalf("se dio por hecha con dos piezas abiertas: %v", err)
	}
	if !strings.Contains(open.Error(), "2 pieces") {
		t.Fatalf("el motivo lleva la cuenta: %q", open.Error())
	}
	if err := GoalTransitionCheck(agent, g, GoalDone, 1); !errors.As(err, &open) || open.Open != 1 {
		t.Fatalf("ni con una sola: %v", err)
	}
	if err := GoalTransitionCheck(agent, g, GoalDone, 0); err != nil {
		t.Fatalf("sin piezas abiertas sí: %v", err)
	}
	if err := GoalTransitionCheck(agent, g, GoalAbandoned, 2); err != nil {
		t.Fatalf("abandonar no espera a las piezas: %v", err)
	}
	for _, final := range []GoalStatus{GoalDone, GoalAbandoned} {
		g.Status = final
		for _, to := range []GoalStatus{GoalDraft, GoalSpecified, GoalActive, GoalDone, GoalAbandoned} {
			if GoalCanTransition(final, to) {
				t.Fatalf("%s es final y pasó a %s", final, to)
			}
		}
	}
	g.Status = GoalDraft
	if err := GoalTransitionCheck(&ClaimsJWT{UserID: "u-ana"}, g, GoalActive, 1); !errors.Is(err, ErrGoalBadTransition) {
		t.Fatalf("de borrador a activa sin especificar: %v", err)
	}
}

// Dos piezas son independientes si sus `touches` no se solapan; si se
// solapan, una tiene que esperar a la otra, directa o indirectamente.
// Roturas que atrapa: comparar por prefijo de texto (`backend/int` contra
// `backend/internal`), olvidar la dirección contraria del bloqueo, no seguir
// la cadena, o no tratar `.` como todo el repositorio.
func TestOverlappingPiecesNeedABlocker(t *testing.T) {
	for _, c := range []struct {
		name   string
		pieces []PieceTouches
		pairs  int
	}{
		{"rutas distintas", []PieceTouches{
			{ID: "a", Title: "A", Touches: []string{"backend/internal/core"}},
			{ID: "b", Title: "B", Touches: []string{"app/src"}},
		}, 0},
		{"un prefijo de texto no es un tramo", []PieceTouches{
			{ID: "a", Title: "A", Touches: []string{"backend/int"}},
			{ID: "b", Title: "B", Touches: []string{"backend/internal"}},
		}, 0},
		{"una contiene a la otra", []PieceTouches{
			{ID: "a", Title: "A", Touches: []string{"./backend/internal/"}},
			{ID: "b", Title: "B", Touches: []string{"backend/internal/core/domain"}},
		}, 1},
		{"todo el repositorio solapa con todo", []PieceTouches{
			{ID: "a", Title: "A", Touches: []string{"."}},
			{ID: "b", Title: "B", Touches: []string{"app"}},
		}, 1},
		{"b espera a a", []PieceTouches{
			{ID: "a", Title: "A", Touches: []string{"backend"}},
			{ID: "b", Title: "B", Touches: []string{"backend"}, WaitsFor: []string{"a"}},
		}, 0},
		{"a espera a b", []PieceTouches{
			{ID: "a", Title: "A", Touches: []string{"backend"}, WaitsFor: []string{"b"}},
			{ID: "b", Title: "B", Touches: []string{"backend"}},
		}, 0},
		{"por una cadena", []PieceTouches{
			{ID: "a", Title: "A", Touches: []string{"backend"}},
			{ID: "m", Title: "M", Touches: []string{"docs"}, WaitsFor: []string{"a"}},
			{ID: "c", Title: "C", Touches: []string{"backend/x"}, WaitsFor: []string{"m"}},
		}, 0},
		{"esperar a una tercera no separa a dos", []PieceTouches{
			{ID: "a", Title: "A", Touches: []string{"backend"}, WaitsFor: []string{"z"}},
			{ID: "b", Title: "B", Touches: []string{"backend"}, WaitsFor: []string{"z"}},
			{ID: "z", Title: "Z", Touches: []string{"docs"}},
		}, 1},
	} {
		t.Run(c.name, func(t *testing.T) {
			if got := OverlappingPieces(c.pieces); len(got) != c.pairs {
				t.Fatalf("quería %d pares solapados, salieron %+v", c.pairs, got)
			}
		})
	}
}

// El motivo de `nothing-ready`, uno por cada situación. Roturas que atrapa:
// confundir «todo tomado» con «todo espera», o callarse lo manual.
func TestNothingReadySaysWhy(t *testing.T) {
	for _, c := range []struct {
		counts PieceCounts
		want   NothingReadyReason
	}{
		{PieceCounts{}, NothingNoActiveGoal},
		{PieceCounts{ActiveGoals: 1}, NothingNoPieces},
		{PieceCounts{ActiveGoals: 1, InProgress: 3}, NothingAllTaken},
		{PieceCounts{ActiveGoals: 1, Pending: 2, Waiting: 1}, NothingAllTaken},
		{PieceCounts{ActiveGoals: 1, Pending: 2, Waiting: 2}, NothingAllWaiting},
		{PieceCounts{ActiveGoals: 1, Pending: 2, Manual: 2}, NothingAllManual},
		{PieceCounts{ActiveGoals: 1, Pending: 2, Waiting: 1, Manual: 1}, NothingWaitOrManual},
	} {
		if got := NothingReadyFor(c.counts); got != c.want {
			t.Errorf("%+v: quería %s, salió %s", c.counts, c.want, got)
		}
	}
}

func TestAGoalRefIsNotATaskRef(t *testing.T) {
	ref := GoalRef("command-and-control", 3)
	if ref != "command-and-control-g3" {
		t.Fatal(ref)
	}
	if key, seq, ok := ParseGoalRef(ref); !ok || key != "command-and-control" || seq != 3 {
		t.Fatalf("%s %d %v", key, seq, ok)
	}
	if _, _, ok := ParseGoalRef("command-and-control-606"); ok {
		t.Fatal("una ref de tarea no es una ref de meta")
	}
	if refs := ExtractTaskRefs(ref, false); len(refs) != 0 {
		t.Fatalf("una ref de meta en un commit no enlaza ninguna tarea: %+v", refs)
	}
}

// Una ruta cae en el alcance por tramos enteros, como se solapan las piezas:
// `backend/internals` no está en `backend/internal`, y un alcance vacío o `.`
// es todo el repositorio. Roturas que atrapa: comparar como prefijo de texto,
// que una ruta vacía (todo el repositorio) quepa en un alcance concreto, o que
// sin alcance herede alguien (command-and-control-621).
func TestTouchWithinGoesBySegments(t *testing.T) {
	for _, c := range []struct {
		touch, scope string
		want         bool
	}{
		{"backend/internal/core", "backend/internal", true},
		{"backend/internal", "./backend/internal/", true},
		{"backend/internals/x", "backend/internal", false},
		{"backend", "backend/internal", false},
		{"", "backend", false},
		{"app/x", ".", true},
		{"", "", true},
	} {
		if got := TouchWithin(c.touch, c.scope); got != c.want {
			t.Errorf("TouchWithin(%q, %q) = %v", c.touch, c.scope, got)
		}
	}
	if TouchesWithinScope([]string{"backend/a"}, nil) || TouchesWithinScope(nil, []string{"backend"}) {
		t.Fatal("sin alcance o sin rutas no cae nadie")
	}
	if TouchesWithinScope([]string{"backend/a", "app/b"}, []string{"backend"}) {
		t.Fatal("todas las rutas tienen que caer, no una")
	}
}

// La prueba de aceptación se congela en el primer reclamo, también después de
// soltarla (el reclamo vivo ya no está, el último sí); una persona en persona
// la cambia siempre, y un superadmin con token no. Roturas que atrapa: mirar
// `ClaimedAt` en vez de `LastClaimedAt`, o `Superadmin` en vez de `ViaToken`.
func TestAcceptanceTestEditable(t *testing.T) {
	at := time.Date(2026, 12, 1, 10, 0, 0, 0, time.UTC)
	fresh := &Item{}
	released := &Item{LastClaimedAt: &at}
	token := &ClaimsJWT{UserID: "u1", ViaToken: true}
	super := &ClaimsJWT{UserID: "u1", ViaToken: true, Superadmin: true}
	person := &ClaimsJWT{UserID: "u1"}
	if AcceptanceTestEditable(token, fresh, "go test") != nil {
		t.Fatal("antes del primer reclamo la cambia un token")
	}
	for name, c := range map[string]*ClaimsJWT{"token": token, "superadmin con token": super, "nadie": nil} {
		if !errors.Is(AcceptanceTestEditable(c, released, "go test"), ErrAcceptanceTestFrozen) {
			t.Fatalf("con %s se cambió la de una pieza ya reclamada y soltada", name)
		}
	}
	if AcceptanceTestEditable(person, released, "go test") != nil {
		t.Fatal("una persona en persona la cambia siempre")
	}
}

// Con un token, una pieza que trabaja sola no se queda sin prueba de
// aceptación: quedaría desatendida y sin nada que la juzgue (519bee45). Una
// `manual` sí, y una persona en persona siempre. Roturas que atrapa: no mirar
// la autonomía (rechazar también en `manual`), mirar sólo `auto`, no recortar
// los espacios, o rechazarlo también en persona.
func TestATokenCannotEmptyTheTestOfAnUnattendedPiece(t *testing.T) {
	token := &ClaimsJWT{UserID: "u1", ViaToken: true}
	person := &ClaimsJWT{UserID: "u1"}
	for _, a := range []TaskAutonomy{AutonomyApprove, AutonomyAuto} {
		piece := &Item{Autonomy: a}
		for _, test := range []string{"", "  \n"} {
			if !errors.Is(AcceptanceTestEditable(token, piece, test), ErrAcceptanceTestRequired) {
				t.Fatalf("un token dejó sin prueba (%q) una pieza %s", test, a)
			}
		}
		if AcceptanceTestEditable(person, piece, "") != nil {
			t.Fatalf("en persona se puede vaciar la de una pieza %s", a)
		}
		if AcceptanceTestEditable(token, piece, "go test") != nil {
			t.Fatalf("un token cambia la de una pieza %s sin reclamar", a)
		}
	}
	if AcceptanceTestEditable(token, &Item{Autonomy: AutonomyManual}, "") != nil {
		t.Fatal("una pieza manual se puede quedar sin prueba")
	}
}

// Las rutas de `touches` y del alcance son relativas al repositorio y no
// salen de donde dicen: con `..` una pieza de `infra` cae «dentro» del
// alcance `backend/internal`. `.` entero sigue siendo todo el repositorio.
// Roturas que atrapa: no mirar `..`, no mirar los `.` sueltos ni los tramos
// vacíos, no mirar las absolutas (con `/` o con letra de unidad), o rechazar
// `./` delante, dejar pasar las de red o con barra invertida delante, o los
// caracteres de control.
func TestTouchesStayInsideTheRepository(t *testing.T) {
	for _, bad := range []string{"backend/internal/../../infra", "..", "../x", "a/./b", "a//b",
		"/etc/passwd", "  /srv", "C:/Windows", "C:\\x", "~/x", "a\\..\\b",
		"\\\\srv\\share", "\\srv", "a\x00b", "a/b\nc", "a\tb"} {
		if !errors.Is(ValidTouches([]string{"backend", bad}), ErrTouchInvalid) {
			t.Errorf("%q pasó", bad)
		}
	}
	if err := ValidTouches([]string{".", "", "./backend/", "backend/internal/core", "app\\src", "a.b/c..d"}); err != nil {
		t.Fatalf("rutas buenas rechazadas: %v", err)
	}
}
