package service

import (
	"context"
	"errors"
	"fmt"
	"strings"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// La autonomía por meta (command-and-control-621, decisión 519bee45): el dueño
// fija en persona un techo y un alcance, las piezas de un token heredan sólo
// dentro y con prueba de aceptación, y activar sube las que bajó el servidor.

func (f *goalFixture) piecesByTitle(t *testing.T, goalID string) map[string]domain.Item {
	t.Helper()
	ps, err := f.goals.goals.Pieces(goalID)
	if err != nil {
		t.Fatal(err)
	}
	out := map[string]domain.Item{}
	for _, p := range ps {
		out[p.Title] = p
	}
	return out
}

func (f *goalFixture) entriesOf(t *testing.T, goalID string, kind domain.GoalEntryKind) []domain.GoalEntry {
	t.Helper()
	var out []domain.GoalEntry
	if err := f.db.Where("goal_id = ? AND kind = ?", goalID, kind).Order("created_at").Find(&out).Error; err != nil {
		t.Fatal(err)
	}
	return out
}

func (f *goalFixture) reload(t *testing.T, id string) *domain.Goal {
	t.Helper()
	g, err := f.goals.FindGoal(id)
	if err != nil {
		t.Fatal(err)
	}
	return g
}

func scopeOf(paths ...string) *[]string { return &paths }

// Subir el techo es del dueño en persona: ni con su token, ni con el de un
// superadmin, ni otro miembro en persona. Bajarlo se puede con un token, y
// `pieceAutonomy` sólo va al activar. Roturas que atrapa: mirar `Superadmin`
// en vez de `ViaToken`, no mirar quién es el dueño, no dejar bajar con un
// token, o aceptar el techo en otro cambio de estado.
func TestOnlyTheOwnerInPersonRaisesTheGoalDefault(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalSpecified)
	approve, manual := domain.AutonomyApprove, domain.AutonomyManual
	for name, c := range map[string]*domain.ClaimsJWT{"token": anaToken, "superadmin con token": anaSuperToken, "otro en persona": beaInPerson} {
		if err := f.goals.Update(context.Background(), c, g, domain.UpdateGoalRequest{PieceAutonomy: &approve}); !errors.Is(err, domain.ErrGoalOwnerInPerson) {
			t.Fatalf("con %s se subió el techo: %v", name, err)
		}
	}
	if got := f.reload(t, g.ID).PieceAutonomy; got != domain.AutonomyManual {
		t.Fatalf("el techo sigue manual: %s", got)
	}
	if err := f.goals.Update(context.Background(), anaInPerson, g, domain.UpdateGoalRequest{PieceAutonomy: &approve}); err != nil {
		t.Fatalf("el dueño en persona lo sube: %v", err)
	}
	g = f.reload(t, g.ID)
	if err := f.goals.Update(context.Background(), anaToken, g, domain.UpdateGoalRequest{PieceAutonomy: &manual}); err != nil {
		t.Fatalf("bajarlo se puede con un token: %v", err)
	}
	if got := f.reload(t, g.ID).PieceAutonomy; got != domain.AutonomyManual {
		t.Fatalf("bajado: %s", got)
	}

	g = f.reload(t, g.ID)
	for name, c := range map[string]*domain.ClaimsJWT{"token": anaToken, "superadmin con token": anaSuperToken} {
		err := f.goals.SetStatus(context.Background(), c, g, domain.GoalStatusRequest{Status: domain.GoalActive, PieceAutonomy: domain.AutonomyAuto})
		if !errors.Is(err, domain.ErrGoalOwnerInPerson) {
			t.Fatalf("con %s se activó con techo: %v", name, err)
		}
	}
	err := f.goals.SetStatus(context.Background(), anaInPerson, g, domain.GoalStatusRequest{Status: domain.GoalDraft, PieceAutonomy: domain.AutonomyAuto})
	if !errors.Is(err, domain.ErrPieceAutonomyNotHere) {
		t.Fatalf("el techo sólo va al activar: %v", err)
	}
	if got := f.reload(t, g.ID); got.Status != domain.GoalSpecified || got.PieceAutonomy != domain.AutonomyManual {
		t.Fatalf("nada cambió: %s %s", got.Status, got.PieceAutonomy)
	}
}

// Al activar suben sólo las piezas que el servidor bajó: las de un token que
// pidieron algo (o nada, «lo de la meta»), hasta el techo, dentro del alcance
// y con prueba. Las que pidieron manual, las que partió una persona y las que
// una persona bajó después se quedan, y una vieja (sin pedido guardado) no
// sube aunque cumpla. Roturas que atrapa: ignorar lo pedido
// (subiría la manual explícita), no tomar el mínimo con el techo (la que pidió
// auto quedaría auto), subir sin mirar alcance o prueba, tomar el pedido nulo
// por «lo de la meta», y que UpdateTask no
// guarde lo pedido (reactivar volvería a subir la que una persona bajó).
func TestActivatingRaisesOnlyThePiecesTheServerLowered(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalSpecified)
	if err := f.goals.Update(context.Background(), anaInPerson, g, domain.UpdateGoalRequest{TouchScope: scopeOf("backend")}); err != nil {
		t.Fatal(err)
	}
	g = f.reload(t, g.ID)
	res, err := f.goals.AddPieces(asAgent("s1"), anaToken, g, domain.AddPiecesRequest{ListID: "list-1", Pieces: []domain.NewPiece{
		{Title: "pidió auto", Touches: []string{"backend/a"}, Autonomy: domain.AutonomyAuto, AcceptanceTest: "go test ./a"},
		{Title: "sin pedir", Touches: []string{"backend/b"}, AcceptanceTest: "go test ./b"},
		{Title: "manual", Touches: []string{"backend/c"}, Autonomy: domain.AutonomyManual, AcceptanceTest: "go test ./c"},
		{Title: "fuera", Touches: []string{"app/d"}, Autonomy: domain.AutonomyAuto, AcceptanceTest: "bun test d"},
		{Title: "sin prueba", Touches: []string{"backend/e"}, Autonomy: domain.AutonomyAuto},
	}})
	if err != nil {
		t.Fatal(err)
	}
	if fmt.Sprint(res.AutonomyLowered) != "[0 3 4]" {
		t.Fatalf("en borrador se bajan las que pidieron algo: %v", res.AutonomyLowered)
	}
	for _, w := range res.AutonomyLoweredWhy {
		if w.Reason != domain.LoweredGoalNotActive {
			t.Fatalf("y el motivo es que la meta no está activa: %+v", w)
		}
	}
	if _, err := f.goals.AddPieces(context.Background(), anaInPerson, g, domain.AddPiecesRequest{ListID: "list-1", Pieces: []domain.NewPiece{
		{Title: "de una persona", Touches: []string{"backend/f"}, AcceptanceTest: "go test ./f"},
	}}); err != nil {
		t.Fatal(err)
	}
	legacy := f.piece(t, "p-vieja", g.ID, "0.9", domain.AutonomyManual, domain.ReportPending)
	f.db.Exec(`UPDATE items SET touches = ?, acceptance_test = 'go test ./g' WHERE id = ?`, `["backend/g"]`, legacy.ID)
	for title, p := range f.piecesByTitle(t, g.ID) {
		if p.Autonomy != domain.AutonomyManual {
			t.Fatalf("antes de activar todas son manuales: %s es %s", title, p.Autonomy)
		}
	}

	if err := f.goals.SetStatus(context.Background(), anaInPerson, g,
		domain.GoalStatusRequest{Status: domain.GoalActive, PieceAutonomy: domain.AutonomyApprove}); err != nil {
		t.Fatal(err)
	}
	want := map[string]domain.TaskAutonomy{
		"pidió auto": domain.AutonomyApprove, "sin pedir": domain.AutonomyApprove, "manual": domain.AutonomyManual,
		"fuera": domain.AutonomyManual, "sin prueba": domain.AutonomyManual, "de una persona": domain.AutonomyManual,
		"Pieza p-vieja": domain.AutonomyManual,
	}
	pieces := f.piecesByTitle(t, g.ID)
	for title, a := range want {
		if pieces[title].Autonomy != a {
			t.Errorf("«%s»: quería %s y quedó %s", title, a, pieces[title].Autonomy)
		}
	}
	status := f.entriesOf(t, g.ID, domain.GoalEntryStatus)
	if len(status) != 1 || !strings.Contains(status[0].Body, "«pidió auto» → approve") ||
		!strings.Contains(status[0].Body, "«sin pedir» → approve") || strings.Contains(status[0].Body, "«manual»") {
		t.Fatalf("la línea de activar nombra las que subieron, y sólo ésas: %+v", status)
	}

	approved := pieces["sin pedir"].ID
	manual := domain.AutonomyManual
	if err := f.tasks.UpdateTask(inCtx(beaInPerson), approved, "u-bea", domain.UpdateTaskRequest{Autonomy: &manual}); err != nil {
		t.Fatal(err)
	}
	g = f.reload(t, g.ID)
	if err := f.goals.SetStatus(context.Background(), anaInPerson, g, domain.GoalStatusRequest{Status: domain.GoalSpecified}); err != nil {
		t.Fatal(err)
	}
	g = f.reload(t, g.ID)
	if err := f.goals.SetStatus(context.Background(), anaInPerson, g, domain.GoalStatusRequest{Status: domain.GoalActive}); err != nil {
		t.Fatal(err)
	}
	if a := f.piecesByTitle(t, g.ID)["sin pedir"].Autonomy; a != domain.AutonomyManual {
		t.Fatalf("la que una persona bajó no vuelve a subir al reactivar: %s", a)
	}
}

// Con la meta activa, una pieza de un token hereda el techo sólo si todas sus
// rutas caen en el alcance, por tramos, y trae prueba de aceptación; si no,
// nace manual y la respuesta dice por qué, aparte de la lista de posiciones
// que lee el MCP 1.42.0. Roturas que atrapa: comparar el alcance como prefijo
// de texto (`backend/internals` cabría en `backend/internal`), saltarse la
// prueba de aceptación, no tomar el mínimo con el techo, o dar el motivo
// equivocado.
func TestATokenSplitInheritsOnlyInsideTheScopeAndWithATest(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalSpecified)
	approve := domain.AutonomyApprove
	if err := f.goals.Update(context.Background(), anaInPerson, g, domain.UpdateGoalRequest{
		TouchScope: scopeOf("./backend/internal/"), PieceAutonomy: &approve}); err != nil {
		t.Fatal(err)
	}
	f.piece(t, "p-0", g.ID, "0.1", domain.AutonomyManual, domain.ReportPending)
	f.db.Exec(`UPDATE goals SET status = 'active' WHERE id = ?`, g.ID)
	g = f.reload(t, g.ID)
	res, err := f.goals.AddPieces(asAgent("s1"), anaToken, g, domain.AddPiecesRequest{ListID: "list-1", Pieces: []domain.NewPiece{
		{Title: "auto dentro", Touches: []string{"backend/internal/core/a"}, Autonomy: domain.AutonomyAuto, AcceptanceTest: "go test ./a"},
		{Title: "vecina", Touches: []string{"backend/internals/b"}, Autonomy: domain.AutonomyApprove, AcceptanceTest: "go test ./b"},
		{Title: "sin prueba", Touches: []string{"backend/internal/c"}, Autonomy: domain.AutonomyApprove, AcceptanceTest: "  "},
		{Title: "sin pedir", Touches: []string{"backend/internal/d"}, AcceptanceTest: "go test ./d"},
		{Title: "media fuera", Touches: []string{"backend/internal/e", "app/e"}, AcceptanceTest: "go test ./e"},
	}})
	if err != nil {
		t.Fatal(err)
	}
	got := map[string]domain.TaskAutonomy{}
	for _, p := range res.Pieces {
		got[p.Task.Title] = p.Task.Autonomy
	}
	want := map[string]domain.TaskAutonomy{"auto dentro": domain.AutonomyApprove, "vecina": domain.AutonomyManual,
		"sin prueba": domain.AutonomyManual, "sin pedir": domain.AutonomyApprove, "media fuera": domain.AutonomyManual}
	for title, a := range want {
		if got[title] != a {
			t.Errorf("«%s»: quería %s y nació %s", title, a, got[title])
		}
	}
	if fmt.Sprint(res.AutonomyLowered) != "[0 1 2 4]" {
		t.Fatalf("las posiciones de las que quedaron por debajo: %v", res.AutonomyLowered)
	}
	why := map[int]domain.AutonomyLoweredReason{}
	for _, w := range res.AutonomyLoweredWhy {
		why[w.Position] = w.Reason
	}
	wantWhy := map[int]domain.AutonomyLoweredReason{0: domain.LoweredGoalCeiling, 1: domain.LoweredOutsideScope,
		2: domain.LoweredNoAcceptanceTest, 4: domain.LoweredOutsideScope}
	if fmt.Sprint(why) != fmt.Sprint(wantWhy) {
		t.Fatalf("el porqué de cada una: %v", why)
	}
	if w := res.AutonomyLoweredWhy[0]; w.Asked != domain.AutonomyAuto || w.Given != domain.AutonomyApprove {
		t.Fatalf("dice qué pidió y qué se le dio: %+v", w)
	}
}

// Con la meta activa, un token no ensancha el alcance (ni el de un
// superadmin); sí lo estrecha, y en borrador lo escribe. El dueño en persona
// lo ensancha siempre. Roturas que atrapa: no mirar el estado, mirar
// `Superadmin`, o tomar «estrechar» sin comparar por tramos.
func TestATokenCannotWidenTheScopeOfAnActiveGoal(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	draft := f.goal(t, "g-0", "space-1", domain.GoalDraft)
	if err := f.goals.Update(context.Background(), anaToken, draft, domain.UpdateGoalRequest{TouchScope: scopeOf("backend", "app")}); err != nil {
		t.Fatalf("en borrador el coordinador propone el alcance: %v", err)
	}
	g := f.goal(t, "g-1", "space-1", domain.GoalActive)
	f.db.Exec(`UPDATE goals SET touch_scope = ? WHERE id = ?`, `["backend"]`, g.ID)
	g = f.reload(t, g.ID)
	for name, c := range map[string]*domain.ClaimsJWT{"token": anaToken, "superadmin con token": anaSuperToken} {
		for _, wider := range [][]string{{"backend", "app"}, {"backend2"}, {""}} {
			if err := f.goals.Update(context.Background(), c, g, domain.UpdateGoalRequest{TouchScope: &wider}); !errors.Is(err, domain.ErrGoalOwnerInPerson) {
				t.Fatalf("con %s se ensanchó a %v: %v", name, wider, err)
			}
		}
	}
	if got := f.reload(t, g.ID).TouchScope; fmt.Sprint(got) != "[backend]" {
		t.Fatalf("el alcance no cambió: %v", got)
	}
	if err := f.goals.Update(context.Background(), anaToken, g, domain.UpdateGoalRequest{TouchScope: scopeOf("backend/internal")}); err != nil {
		t.Fatalf("estrecharlo se puede con un token: %v", err)
	}
	g = f.reload(t, g.ID)
	if err := f.goals.Update(context.Background(), anaInPerson, g, domain.UpdateGoalRequest{TouchScope: scopeOf("backend", "app")}); err != nil {
		t.Fatalf("el dueño en persona lo ensancha: %v", err)
	}
	if got := f.reload(t, g.ID).TouchScope; fmt.Sprint(got) != "[backend app]" {
		t.Fatalf("ensanchado: %v", got)
	}
}

// Un token sigue sin poder subir una pieza que ya existe, aunque sea hasta el
// techo de una meta activa y dentro de su alcance: es el caso de la pieza que
// espera a otro (B1/B2), que la sube una persona. Roturas que atrapa: que
// UpdateTask deje subir hasta el techo, o mire `Superadmin`.
func TestATokenStillCannotRaiseAnExistingPiece(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalActive)
	f.db.Exec(`UPDATE goals SET touch_scope = ?, piece_autonomy = 'auto' WHERE id = ?`, `["backend"]`, g.ID)
	g = f.reload(t, g.ID)
	res, err := f.goals.AddPieces(asAgent("s1"), anaToken, g, domain.AddPiecesRequest{ListID: "list-1", Pieces: []domain.NewPiece{
		{Title: "espera a TCG", Touches: []string{"backend/a"}, Autonomy: domain.AutonomyManual, AcceptanceTest: "go test ./a"},
	}})
	if err != nil {
		t.Fatal(err)
	}
	piece := res.Pieces[0].Task.ID
	for _, to := range []domain.TaskAutonomy{domain.AutonomyApprove, domain.AutonomyAuto} {
		for name, c := range map[string]*domain.ClaimsJWT{"token": anaToken, "superadmin con token": anaSuperToken} {
			to := to
			if err := f.tasks.UpdateTask(inCtx(c), piece, "u-ana", domain.UpdateTaskRequest{Autonomy: &to}); !errors.Is(err, domain.ErrAutonomyInPerson) {
				t.Fatalf("con %s se subió a %s: %v", name, to, err)
			}
		}
	}
	if a := f.piecesByTitle(t, g.ID)["espera a TCG"].Autonomy; a != domain.AutonomyManual {
		t.Fatalf("sigue manual: %s", a)
	}
}

// Cada cambio de techo, alcance, presupuesto o dueño deja una línea
// `authority` con el antes y el después, también el techo al activar; lo que
// no cambia, o no es de autoridad, no deja nada. Roturas que atrapa: que
// Update escriba sin registro, que alguno de los cuatro se olvide, o que
// activar con techo no lo apunte.
func TestEveryAuthorityChangeLeavesAnEntry(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalSpecified)
	f.piece(t, "p-1", g.ID, "0.1", domain.AutonomyManual, domain.ReportPending)
	budget, owner, approve, title := 25.0, "u-bea", domain.AutonomyApprove, "Otro título"
	steps := []struct {
		req  domain.UpdateGoalRequest
		want string
	}{
		{domain.UpdateGoalRequest{BudgetUSD: &budget}, "budgetUsd: 10.00 → 25.00"},
		{domain.UpdateGoalRequest{PieceAutonomy: &approve}, "pieceAutonomy: manual → approve"},
		{domain.UpdateGoalRequest{TouchScope: scopeOf("backend", "app/")}, "touchScope: (none) → [backend, app]"},
		{domain.UpdateGoalRequest{Title: &title, BudgetUSD: &budget}, ""},
		{domain.UpdateGoalRequest{OwnerUserID: &owner}, "owner: ana → bea"},
	}
	for i, st := range steps {
		g = f.reload(t, g.ID)
		if err := f.goals.Update(context.Background(), anaInPerson, g, st.req); err != nil {
			t.Fatalf("paso %d: %v", i, err)
		}
		entries := f.entriesOf(t, g.ID, domain.GoalEntryAuthority)
		wantN := 0
		for _, s := range steps[:i+1] {
			if s.want != "" {
				wantN++
			}
		}
		if len(entries) != wantN {
			t.Fatalf("paso %d: quería %d líneas de autoridad y hay %d: %+v", i, wantN, len(entries), entries)
		}
		if st.want != "" && entries[len(entries)-1].Body != st.want {
			t.Fatalf("paso %d: la línea dice %q, quería %q", i, entries[len(entries)-1].Body, st.want)
		}
	}
	g = f.reload(t, g.ID)
	bea := &domain.ClaimsJWT{UserID: "u-bea"}
	if err := f.goals.SetStatus(context.Background(), bea, g,
		domain.GoalStatusRequest{Status: domain.GoalActive, PieceAutonomy: domain.AutonomyAuto}); err != nil {
		t.Fatal(err)
	}
	entries := f.entriesOf(t, g.ID, domain.GoalEntryAuthority)
	if last := entries[len(entries)-1]; last.Body != "pieceAutonomy: approve → auto" || last.AuthorID != "u-bea" {
		t.Fatalf("activar con techo lo apunta, con quién: %+v", last)
	}
}

// La prueba de aceptación la fija quien parte y la cambia con un token sólo
// antes del primer reclamo; después, sólo una persona en persona, aunque la
// pieza haya vuelto a pendiente. Cada cambio deja una línea `contract` con el
// antes y el después. Roturas que atrapa: mirar el reclamo vivo en vez del
// último (soltarla la descongelaría), mirar `Superadmin`, no escribir la
// línea, o aceptar una pieza de otra meta.
func TestTheAcceptanceTestFreezesAtTheFirstClaim(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalActive)
	other := f.goal(t, "g-2", "space-1", domain.GoalActive)
	res, err := f.goals.AddPieces(asAgent("s1"), anaToken, g, domain.AddPiecesRequest{ListID: "list-1", Pieces: []domain.NewPiece{
		{Title: "una", Touches: []string{"backend/a"}, AcceptanceTest: "go test ./a"},
	}})
	if err != nil {
		t.Fatal(err)
	}
	piece := res.Pieces[0].Task.ID
	set := func(c *domain.ClaimsJWT, goal *domain.Goal, test string) error {
		return f.goals.SetAcceptanceTest(asAgent("s1"), c, goal, piece, domain.SetAcceptanceTestRequest{AcceptanceTest: test})
	}
	testOf := func() string { return f.piecesByTitle(t, g.ID)["una"].AcceptanceTest }
	if testOf() != "go test ./a" {
		t.Fatalf("split la fija: %q", testOf())
	}
	if err := set(anaToken, other, "x"); !errors.Is(err, ErrPieceNotInGoal) {
		t.Fatalf("una pieza de otra meta no se toca: %v", err)
	}
	if err := set(anaToken, g, "go test ./a -run X"); err != nil {
		t.Fatalf("antes del primer reclamo, el coordinador la cambia: %v", err)
	}
	contract := f.entriesOf(t, g.ID, domain.GoalEntryContract)
	if len(contract) != 1 || !strings.Contains(contract[0].Body, "go test ./a\n") ||
		!strings.Contains(contract[0].Body, "go test ./a -run X") || contract[0].ItemID == nil || *contract[0].ItemID != piece {
		t.Fatalf("deja la línea con el antes, el después y la pieza: %+v", contract)
	}

	if err := f.tasks.ClaimTask(asAgent("s2"), piece, "u-bea", ""); err != nil {
		t.Fatal(err)
	}
	if err := f.tasks.ReleaseTask(asAgent("s2"), piece, "u-bea"); err != nil {
		t.Fatal(err)
	}
	f.db.Exec(`UPDATE items SET status = 'pending' WHERE id = ?`, piece)
	for name, c := range map[string]*domain.ClaimsJWT{"token": anaToken, "superadmin con token": anaSuperToken} {
		if err := set(c, g, "true"); !errors.Is(err, domain.ErrAcceptanceTestFrozen) {
			t.Fatalf("con %s se debilitó la prueba de una pieza ya reclamada: %v", name, err)
		}
	}
	if testOf() != "go test ./a -run X" {
		t.Fatalf("la prueba sigue: %q", testOf())
	}
	// La segunda guarda, en el UPDATE: un reclamo que entra entre leer la
	// pieza y escribir gana.
	if written, err := f.goals.goals.SetAcceptanceTest(piece, "true", true,
		&domain.GoalEntry{GoalID: g.ID, Kind: domain.GoalEntryContract}); err != nil || written {
		t.Fatalf("el UPDATE no escribe sobre una pieza ya reclamada: %v %v", written, err)
	}
	if err := set(beaInPerson, g, "go test ./a ./b"); err != nil {
		t.Fatalf("una persona en persona la cambia: %v", err)
	}
	if testOf() != "go test ./a ./b" || len(f.entriesOf(t, g.ID, domain.GoalEntryContract)) != 2 {
		t.Fatalf("cambiada y apuntada: %q", testOf())
	}
}

// Una pieza que ya trabaja sola no se queda sin prueba de aceptación con un
// token, ni antes del primer reclamo (519bee45); una persona en persona sí la
// vacía. La guarda está también en el UPDATE, por si la pieza sube entre leer
// y escribir. Roturas que atrapa: que el servicio no lo mire, que el UPDATE no
// lo mire, o que tampoco deje a la persona. Que el servicio no le pase la
// prueba nueva al dominio es un mutante equivalente: el UPDATE la frena igual,
// no escribe la entrada y el servicio contesta el mismo error.
func TestATokenCannotLeaveAnUnattendedPieceWithoutItsTest(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalActive)
	auto := domain.AutonomyAuto
	if err := f.goals.Update(context.Background(), anaInPerson, g,
		domain.UpdateGoalRequest{TouchScope: scopeOf("backend"), PieceAutonomy: &auto}); err != nil {
		t.Fatal(err)
	}
	g = f.reload(t, g.ID)
	res, err := f.goals.AddPieces(asAgent("s1"), anaToken, g, domain.AddPiecesRequest{ListID: "list-1", Pieces: []domain.NewPiece{
		{Title: "sola", Touches: []string{"backend/a"}, AcceptanceTest: "go test ./a"},
		{Title: "a mano", Touches: []string{"backend/b"}, Autonomy: domain.AutonomyManual, AcceptanceTest: "go test ./b"},
	}})
	if err != nil {
		t.Fatal(err)
	}
	pieces := f.piecesByTitle(t, g.ID)
	if pieces["sola"].Autonomy != domain.AutonomyAuto {
		t.Fatalf("la pieza heredó auto: %s", pieces["sola"].Autonomy)
	}
	set := func(c *domain.ClaimsJWT, piece, test string) error {
		return f.goals.SetAcceptanceTest(asAgent("s1"), c, g, piece, domain.SetAcceptanceTestRequest{AcceptanceTest: test})
	}
	sola, aMano := res.Pieces[0].Task.ID, res.Pieces[1].Task.ID
	for name, c := range map[string]*domain.ClaimsJWT{"token": anaToken, "superadmin con token": anaSuperToken} {
		if err := set(c, sola, "  "); !errors.Is(err, domain.ErrAcceptanceTestRequired) {
			t.Fatalf("con %s se vació la prueba de una pieza auto: %v", name, err)
		}
	}
	if got := f.piecesByTitle(t, g.ID)["sola"].AcceptanceTest; got != "go test ./a" || len(f.entriesOf(t, g.ID, domain.GoalEntryContract)) != 0 {
		t.Fatalf("la prueba sigue y no se apuntó nada: %q", got)
	}
	if written, err := f.goals.goals.SetAcceptanceTest(sola, "", true,
		&domain.GoalEntry{GoalID: g.ID, Kind: domain.GoalEntryContract}); err != nil || written {
		t.Fatalf("el UPDATE no deja sin prueba una pieza auto: %v %v", written, err)
	}
	if err := set(anaToken, aMano, ""); err != nil {
		t.Fatalf("una pieza manual sí se queda sin prueba: %v", err)
	}
	if err := set(anaInPerson, sola, ""); err != nil {
		t.Fatalf("en persona se puede: %v", err)
	}
	if got := f.piecesByTitle(t, g.ID)["sola"].AcceptanceTest; got != "" {
		t.Fatalf("vaciada en persona: %q", got)
	}
}

// El UPDATE que sube piezas al activar vuelve a mirar lo pedido y la prueba,
// no sólo que siga manual: si entre leer y escribir una persona la fijó en
// manual (o alguien le vació la prueba), se queda. Se llama al repositorio
// con la lista que habría leído el servicio. Roturas que atrapa: quitar la
// guarda de lo pedido, o la de la prueba.
func TestActivationDoesNotRaiseAPieceChangedSinceItWasRead(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalSpecified)
	if err := f.goals.Update(context.Background(), anaInPerson, g, domain.UpdateGoalRequest{TouchScope: scopeOf("backend")}); err != nil {
		t.Fatal(err)
	}
	g = f.reload(t, g.ID)
	if _, err := f.goals.AddPieces(asAgent("s1"), anaToken, g, domain.AddPiecesRequest{ListID: "list-1", Pieces: []domain.NewPiece{
		{Title: "sube", Touches: []string{"backend/a"}, Autonomy: domain.AutonomyAuto, AcceptanceTest: "go test ./a"},
		{Title: "fijada a mano", Touches: []string{"backend/b"}, Autonomy: domain.AutonomyAuto, AcceptanceTest: "go test ./b"},
		{Title: "sin pedido", Touches: []string{"backend/c"}, Autonomy: domain.AutonomyAuto, AcceptanceTest: "go test ./c"},
		{Title: "vaciada", Touches: []string{"backend/d"}, Autonomy: domain.AutonomyAuto, AcceptanceTest: "go test ./d"},
	}}); err != nil {
		t.Fatal(err)
	}
	pieces := f.piecesByTitle(t, g.ID)
	var raise []repository.PieceRaise
	for _, title := range []string{"sube", "fijada a mano", "sin pedido", "vaciada"} {
		raise = append(raise, repository.PieceRaise{ID: pieces[title].ID, Title: title, To: domain.AutonomyAuto})
	}
	// Lo que pasó entre leer y escribir.
	f.db.Exec(`UPDATE items SET autonomy_requested = 'manual' WHERE id = ?`, pieces["fijada a mano"].ID)
	f.db.Exec(`UPDATE items SET autonomy_requested = NULL WHERE id = ?`, pieces["sin pedido"].ID)
	f.db.Exec(`UPDATE items SET acceptance_test = ' ' WHERE id = ?`, pieces["vaciada"].ID)

	var raised []repository.PieceRaise
	changed, err := f.goals.goals.SetGoalStatus(g.ID, domain.GoalSpecified, domain.GoalActive, nil, raise,
		func(r []repository.PieceRaise) []*domain.GoalEntry { raised = r; return nil })
	if err != nil || !changed {
		t.Fatalf("activada: %v %v", changed, err)
	}
	pieces = f.piecesByTitle(t, g.ID)
	want := map[string]domain.TaskAutonomy{"sube": domain.AutonomyAuto, "fijada a mano": domain.AutonomyManual,
		"sin pedido": domain.AutonomyManual, "vaciada": domain.AutonomyManual}
	for title, a := range want {
		if pieces[title].Autonomy != a {
			t.Errorf("«%s»: quería %s y quedó %s", title, a, pieces[title].Autonomy)
		}
	}
	if len(raised) != 1 || raised[0].Title != "sube" {
		t.Fatalf("el registro nombra sólo la que subió: %+v", raised)
	}
}

// Las rutas que salen del repositorio o se escapan con `..` se rechazan al
// partir y al fijar el alcance, antes de escribir nada. Roturas que atrapa:
// validar sólo en uno de los dos sitios, o validar después de crear.
func TestTouchesAndScopeOutsideTheRepositoryAreRefused(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalSpecified)
	if err := f.goals.Update(context.Background(), anaInPerson, g, domain.UpdateGoalRequest{TouchScope: scopeOf("backend/internal")}); err != nil {
		t.Fatal(err)
	}
	g = f.reload(t, g.ID)
	for _, bad := range [][]string{{"backend/internal/../../infra"}, {"backend", "/srv/data"}} {
		if err := f.goals.Update(context.Background(), anaInPerson, g, domain.UpdateGoalRequest{TouchScope: &bad}); !errors.Is(err, domain.ErrTouchInvalid) {
			t.Fatalf("alcance %v: %v", bad, err)
		}
	}
	if got := fmt.Sprint(f.reload(t, g.ID).TouchScope); got != "[backend/internal]" {
		t.Fatalf("el alcance no cambió: %s", got)
	}
	_, err := f.goals.AddPieces(asAgent("s1"), anaToken, g, domain.AddPiecesRequest{ListID: "list-1", Pieces: []domain.NewPiece{
		{Title: "buena", Touches: []string{"backend/internal/a"}, AcceptanceTest: "go test ./a"},
		{Title: "se escapa", Touches: []string{"backend/internal/../../infra"}, AcceptanceTest: "true"},
	}})
	if !errors.Is(err, domain.ErrTouchInvalid) {
		t.Fatalf("una pieza que se escapa: %v", err)
	}
	if n := len(f.piecesByTitle(t, g.ID)); n != 0 {
		t.Fatalf("no se creó ninguna: %d", n)
	}
}

// Un techo vacío en el PATCH no es «sin cambio» ni se guarda tal cual: se
// rechaza. Antes pasaba la validación (`omitempty`) y quedaba `""`. Rotura
// que atrapa: quitar la comprobación del servicio.
func TestAnEmptyGoalCeilingIsRefused(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalSpecified)
	approve := domain.AutonomyApprove
	if err := f.goals.Update(context.Background(), anaInPerson, g, domain.UpdateGoalRequest{PieceAutonomy: &approve}); err != nil {
		t.Fatal(err)
	}
	g = f.reload(t, g.ID)
	before := len(f.entriesOf(t, g.ID, domain.GoalEntryAuthority))
	for _, bad := range []domain.TaskAutonomy{"", domain.AutonomyGoal} {
		if err := f.goals.Update(context.Background(), anaInPerson, g, domain.UpdateGoalRequest{PieceAutonomy: &bad}); !errors.Is(err, domain.ErrPieceAutonomyInvalid) {
			t.Fatalf("techo %q: %v", bad, err)
		}
	}
	if got := f.reload(t, g.ID).PieceAutonomy; got != domain.AutonomyApprove {
		t.Fatalf("el techo no cambió: %q", got)
	}
	if n := len(f.entriesOf(t, g.ID, domain.GoalEntryAuthority)); n != before {
		t.Fatalf("y no se apuntó nada: %d → %d", before, n)
	}
}
