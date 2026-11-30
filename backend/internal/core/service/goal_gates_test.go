package service

import (
	"context"
	"errors"
	"fmt"
	"sync/atomic"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// Las puertas de una meta (command-and-control-606, fase 3), con Postgres de
// verdad: sin DB_HOST se saltan y un verde no dice nada.

// verdict deja un veredicto en el registro, por el servicio, y lo pone a la
// hora que diga la prueba: así «después del reclamo» no depende de cuánto
// tarde la máquina.
func (f *goalFixture) verdict(t *testing.T, g *domain.Goal, piece, session, value string, at time.Time) {
	t.Helper()
	c, ctx := anaToken, asAgent(session)
	if session == "" {
		c, ctx = anaInPerson, context.Background()
	}
	e, err := f.goals.AddEntry(ctx, c, g, domain.AddGoalEntryRequest{
		Kind: domain.GoalEntryVerdict, ItemID: piece, Verdict: value, Body: "informe"})
	if err != nil {
		t.Fatal(err)
	}
	if err := f.db.Model(&domain.GoalEntry{}).Where("id = ?", e.ID).Update("created_at", at).Error; err != nil {
		t.Fatal(err)
	}
}

func wantNeedsCleanVerdict(t *testing.T, err error, what string) {
	t.Helper()
	var refusal *NeedsCleanVerdictError
	if !errors.Is(err, domain.ErrNeedsCleanVerdict) || !errors.As(err, &refusal) {
		t.Fatalf("%s: se esperaba needs-clean-verdict y vino %v", what, err)
	}
}

// Una pieza no pasa a hecha ni a cerrada sin un PASA de otra sesión, por las
// dos puertas y en las dos máquinas; con él, sí.
//
// Roturas que atrapa: que una de las dos puertas no pregunte; que se vigile
// sólo «hecha»; que valga el PASA de la misma sesión que la reclamó, o un
// FALLA, o un PASA anterior al último reclamo; medir contra el reclamo vivo
// (se borra al salir de en curso, y la pieza que vuelve a pendiente quedaría
// sin nadie contra quien medir); no guardar quién la reclamó al reclamar; y
// pedírselo a una tarea que no es pieza.
func TestAPieceIsNotDoneWithoutAVerdictFromAnotherSession(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	reports := reportSvcDePrueba(f.db, &notificadorEspia{})
	ctx := context.Background()
	t0 := time.Now().Add(-3 * time.Hour)
	clock := t0
	f.tasks.WithClock(func() time.Time { return clock })

	g := f.goal(t, "g-1", "space-1", domain.GoalActive)
	f.piece(t, "p-int", g.ID, "0.1", domain.AutonomyAuto, domain.ReportPending)
	// La del cliente: una pieza que el cliente ve. Por construcción nacen
	// internas, pero la regla es de la pieza, no de su máquina.
	proj := &domain.ReportProject{BaseModel: domain.BaseModel{ID: "proj-1"}, OrgID: "org-1", Name: "Acme", Slug: "acme", IngestKeyHash: []byte{1}}
	if err := f.db.Create(proj).Error; err != nil {
		t.Fatal(err)
	}
	cli := f.piece(t, "p-cli", g.ID, "0.9", domain.AutonomyManual, domain.ReportPending)
	f.db.Model(cli).Updates(map[string]any{"project_id": "proj-1", "visibility": domain.VisibilityPublic})
	if got, _ := f.tasks.FindTask("p-cli"); got.Flow() != domain.FlowClient {
		t.Fatal("la fixture no es del cliente: hay que rehacer esta prueba")
	}

	if _, err := f.goals.ClaimNext(asAgent("s1"), "u-ana", repository.ClaimScope{GoalID: g.ID}); err != nil {
		t.Fatal(err)
	}
	if err := f.tasks.ClaimTask(asAgent("s1"), "p-cli", "u-ana", ""); err != nil {
		t.Fatal(err)
	}
	board := func(id string, to domain.ReportStatus) error {
		return f.tasks.MoveTask(ctx, id, "u-ana", domain.MoveTaskRequest{StatusID: domain.SyntheticStatusID("list-1", to)})
	}
	screen := func(id string, to domain.ReportStatus) error {
		_, err := reports.Update(ctx, "team", "u-ana", id, domain.UpdateReportRequest{Status: &to})
		return err
	}
	refusedEverywhere := func(what string) {
		t.Helper()
		for _, id := range []string{"p-int", "p-cli"} {
			for _, to := range []domain.ReportStatus{domain.ReportResolved, domain.ReportClosed} {
				wantNeedsCleanVerdict(t, board(id, to), what+", tablero, "+id+" → "+string(to))
				wantNeedsCleanVerdict(t, screen(id, to), what+", reportes, "+id+" → "+string(to))
			}
			if got := statusOf(t, f.db, id); got != domain.ReportInProgress {
				t.Fatalf("%s: rechazada y aun así quedó en %s", what, got)
			}
		}
	}

	refusedEverywhere("sin veredicto")
	f.verdict(t, g, "p-int", "s1", "PASA", t0.Add(time.Minute))
	f.verdict(t, g, "p-cli", "s1", "PASA", t0.Add(time.Minute))
	refusedEverywhere("PASA de la sesión que la reclamó")
	f.verdict(t, g, "p-int", "s2", "FALLA", t0.Add(2*time.Minute))
	f.verdict(t, g, "p-cli", "s2", "FALLA", t0.Add(2*time.Minute))
	refusedEverywhere("FALLA de otra sesión")

	f.verdict(t, g, "p-int", "s2", "PASA", t0.Add(3*time.Minute))
	f.verdict(t, g, "p-cli", "s2", "PASA", t0.Add(3*time.Minute))
	if err := board("p-int", domain.ReportResolved); err != nil {
		t.Fatalf("con un PASA de otra sesión el tablero la termina: %v", err)
	}
	if err := screen("p-cli", domain.ReportResolved); err != nil {
		t.Fatalf("con un PASA de otra sesión la pantalla de reportes la resuelve: %v", err)
	}

	// Reabierta, vuelve a pendiente y la reclama otra sesión: el PASA de antes
	// es de un trabajo que ya no es el que hay. Para entonces el reclamo vivo
	// ya no existe; quien la reclamó sí.
	if err := board("p-int", domain.ReportPending); err != nil {
		t.Fatal(err)
	}
	clock = t0.Add(time.Hour)
	if _, err := f.goals.ClaimNext(asAgent("s3"), "u-ana", repository.ClaimScope{GoalID: g.ID}); err != nil {
		t.Fatal(err)
	}
	if err := board("p-int", domain.ReportPending); err != nil {
		t.Fatal(err)
	}
	wantNeedsCleanVerdict(t, board("p-int", domain.ReportResolved), "un PASA anterior al último reclamo, desde pendiente")
	f.verdict(t, g, "p-int", "s3", "PASA", t0.Add(time.Hour+time.Minute))
	wantNeedsCleanVerdict(t, board("p-int", domain.ReportClosed), "el PASA de quien la reclamó la última vez")
	f.verdict(t, g, "p-int", "s1", "PASA", t0.Add(time.Hour+2*time.Minute))
	if err := board("p-int", domain.ReportClosed); err != nil {
		t.Fatalf("s1 ya no es quien la reclamó: su PASA vale: %v", err)
	}

	// Una tarea que no es pieza no pasa por aquí.
	setStatus(t, f.db, "it-ajena", domain.ReportInProgress)
	if err := board("it-ajena", domain.ReportResolved); err != nil {
		t.Fatalf("una tarea suelta se termina sin veredicto: %v", err)
	}
}

// Un veredicto dice cuál es, de qué pieza, y con un token de qué sesión.
//
// Roturas que atrapa: guardar un veredicto sin PASA ni FALLA; no leerlo del
// informe cuando no viene en el campo; aceptar uno de un token sin sesión (no
// habría con qué compararlo, y sin sesión contaría como la persona); y uno
// que no nombra pieza.
func TestAVerdictSaysWhichWhoseAndOnWhat(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalActive)
	f.piece(t, "p-1", g.ID, "0.5", domain.AutonomyAuto, domain.ReportInProgress)
	add := func(ctx context.Context, c *domain.ClaimsJWT, req domain.AddGoalEntryRequest) (*domain.GoalEntry, error) {
		req.Kind = domain.GoalEntryVerdict
		return f.goals.AddEntry(ctx, c, g, req)
	}
	for what, req := range map[string]domain.AddGoalEntryRequest{
		"sin veredicto":  {ItemID: "p-1", Body: "todo bien"},
		"otro veredicto": {ItemID: "p-1", Verdict: "listo"},
		"sin pieza":      {Verdict: "PASA"},
	} {
		if _, err := add(asAgent("s2"), anaToken, req); !errors.Is(err, domain.ErrVerdictInvalid) {
			t.Errorf("%s: %v", what, err)
		}
	}
	if _, err := add(context.Background(), anaToken, domain.AddGoalEntryRequest{ItemID: "p-1", Verdict: "PASA"}); !errors.Is(err, domain.ErrVerdictInvalid) {
		t.Errorf("un token sin sesión: %v", err)
	}
	e, err := add(asAgent("s2"), anaToken, domain.AddGoalEntryRequest{ItemID: "p-1", Body: "**Veredicto: PASA**\n\nverde"})
	if err != nil || e.Verdict != domain.VerdictPass {
		t.Fatalf("del informe: %+v, %v", e, err)
	}
	e, err = add(context.Background(), anaInPerson, domain.AddGoalEntryRequest{ItemID: "p-1", Verdict: "falla"})
	if err != nil || e.Verdict != domain.VerdictFail {
		t.Fatalf("en persona, del campo: %+v, %v", e, err)
	}
	var stored []string
	f.db.Raw(`SELECT verdict FROM goal_entries WHERE kind = 'verdict' ORDER BY verdict DESC`).Scan(&stored)
	if len(stored) != 2 || stored[0] != "PASA" || stored[1] != "FALLA" {
		t.Fatalf("lo guardado: %v", stored)
	}
}

// prOn enlaza una PR a una pieza, en el estado que diga.
func (f *goalFixture) prOn(t *testing.T, piece string, number, state string) {
	t.Helper()
	l := &domain.TaskGitLink{OrgID: "org-1", ItemID: piece, RepoID: 100, RepoFullName: "dwit/api",
		Kind: domain.GitLinkPR, Key: number, State: state, OccurredAt: time.Now()}
	if err := f.db.Create(l).Error; err != nil {
		t.Fatal(err)
	}
}

func (f *goalFixture) reviewedBy(t *testing.T, piece, reviewer string) {
	t.Helper()
	if err := f.db.Model(&domain.Item{}).Where("id = ?", piece).Update("reviewer_user_id", reviewer).Error; err != nil {
		t.Fatal(err)
	}
}

// claim-next no da una pieza si su revisor ya tiene el tope en vuelo: sus PR
// abiertas más sus piezas en curso, en metas activas, sin contar dos veces una
// pieza con su PR. Lo dice con la cuenta, y en cuanto baja vuelve a dar.
//
// Roturas que atrapa: no mirar el tope; contar las PR fusionadas o cerradas,
// o no contar los borradores; contar las de metas que no están activas;
// contar dos veces una PR que nombra dos piezas, o una pieza en curso y su
// PR; contar las de otro revisor; pasarse del tope por uno; dar la pieza de
// quien llegó al tope (o no dar la que no tiene revisor); y contestar
// `nothing-ready` en vez de `reviewer-at-capacity` con su cuenta.
func TestClaimNextStopsAtTheReviewersCap(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalActive)
	f.db.Model(g).Update("wip_per_reviewer", 3)
	old := f.goal(t, "g-old", "space-1", domain.GoalDone)

	// En vuelo para Bea: #1 (en dos piezas) y #2, en piezas en curso que por
	// tener su PR no cuentan aparte. Lo que no cuenta: #3 fusionada, #4
	// cerrada, #9 de una meta hecha, y lo de Ana.
	for _, p := range []string{"busy-1", "busy-2", "busy-3"} {
		f.piece(t, p, g.ID, "0.01", domain.AutonomyAuto, domain.ReportInProgress)
		f.reviewedBy(t, p, "u-bea")
	}
	f.prOn(t, "busy-1", "1", domain.PRStateOpen)
	f.prOn(t, "busy-3", "1", domain.PRStateOpen)
	f.prOn(t, "busy-2", "2", domain.PRStateDraft)
	f.prOn(t, "busy-1", "3", domain.PRStateMerged)
	f.prOn(t, "busy-2", "4", domain.PRStateClosed)
	f.piece(t, "old-1", old.ID, "0.01", domain.AutonomyAuto, domain.ReportInProgress)
	f.reviewedBy(t, "old-1", "u-bea")
	f.prOn(t, "old-1", "9", domain.PRStateOpen)
	f.piece(t, "ana-1", g.ID, "0.01", domain.AutonomyAuto, domain.ReportInProgress)
	f.reviewedBy(t, "ana-1", "u-ana")
	for _, n := range []string{"7", "8", "10"} {
		f.prOn(t, "ana-1", n, domain.PRStateOpen)
	}

	claim := func(session string) (*domain.ClaimNextResponse, error) {
		return f.goals.ClaimNext(asAgent(session), "u-ana", repository.ClaimScope{GoalID: g.ID})
	}
	atCap := func(what string, open int64) {
		t.Helper()
		_, err := claim("s9")
		var capErr *domain.ReviewerAtCapacityError
		if !errors.As(err, &capErr) {
			t.Fatalf("%s: quería reviewer-at-capacity y fue %v", what, err)
		}
		if capErr.Pieces != 1 || len(capErr.Reviewers) != 1 ||
			capErr.Reviewers[0] != (domain.ReviewerLoad{UserID: "u-bea", Open: open, Cap: 3}) {
			t.Fatalf("%s: la cuenta: %+v", what, capErr)
		}
	}
	f.piece(t, "p-a", g.ID, "0.2", domain.AutonomyAuto, domain.ReportPending)
	f.reviewedBy(t, "p-a", "u-bea")
	got, err := claim("s1")
	if err != nil || got.Task.Task.ID != "p-a" {
		t.Fatalf("Bea tiene 2 de 3 en vuelo: se da (%v)", err)
	}

	// p-a, en curso y sin PR, ya pesa: 3 de 3.
	f.piece(t, "p-b", g.ID, "0.3", domain.AutonomyAuto, domain.ReportPending)
	f.reviewedBy(t, "p-b", "u-bea")
	f.piece(t, "p-c", g.ID, "0.4", domain.AutonomyAuto, domain.ReportPending)
	got, err = claim("s2")
	if err != nil || got.Task.Task.ID != "p-c" {
		t.Fatalf("con Bea en 3 de 3 se salta su pieza y da la que no tiene revisor: %+v, %v", got, err)
	}
	atCap("p-a en curso, sin PR", 3)
	// Abre su PR: la pieza y su PR son una sola cosa en vuelo.
	f.prOn(t, "p-a", "5", domain.PRStateOpen)
	atCap("p-a con su PR", 3)

	setStatus(t, f.db, "busy-2", domain.ReportResolved)
	f.db.Model(&domain.TaskGitLink{}).Where("key = '2'").Update("state", domain.PRStateMerged)
	if got, err = claim("s3"); err != nil || got.Task.Task.ID != "p-b" {
		t.Fatalf("fusionada una, se vuelve a dar: %v", err)
	}
}

// Las piezas en curso de un revisor pesan aunque aún no tengan PR: N en
// curso frenan claim-next al llegar al tope (decisión del orquestador en la
// 606). Roturas que atrapa: contar sólo las PR; contar las piezas pendientes,
// las de otro revisor o las de una meta que no está activa.
func TestPiecesInProgressWithoutAPullRequestFillTheCap(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalActive)
	f.db.Model(g).Update("wip_per_reviewer", 2)
	old := f.goal(t, "g-old", "space-1", domain.GoalDone)
	for _, p := range []struct {
		id, goal, reviewer string
		autonomy           domain.TaskAutonomy
		status             domain.ReportStatus
	}{
		{"w-1", g.ID, "u-bea", domain.AutonomyAuto, domain.ReportInProgress},
		{"w-old", old.ID, "u-bea", domain.AutonomyAuto, domain.ReportInProgress},
		{"w-ana", g.ID, "u-ana", domain.AutonomyAuto, domain.ReportInProgress},
		{"w-wait", g.ID, "u-bea", domain.AutonomyManual, domain.ReportPending},
		{"p-x", g.ID, "u-bea", domain.AutonomyAuto, domain.ReportPending},
		{"p-y", g.ID, "u-bea", domain.AutonomyAuto, domain.ReportPending},
	} {
		f.piece(t, p.id, p.goal, "0.5", p.autonomy, p.status)
		f.reviewedBy(t, p.id, p.reviewer)
	}
	f.db.Model(&domain.Item{}).Where("id = ?", "p-y").Update("rank", "0.9")
	claim := func() (*domain.ClaimNextResponse, error) {
		return f.goals.ClaimNext(asAgent("s1"), "u-ana", repository.ClaimScope{GoalID: g.ID})
	}
	if got, err := claim(); err != nil || got.Task.Task.ID != "p-x" {
		t.Fatalf("Bea tiene 1 de 2 en curso: se da (%v)", err)
	}
	_, err := claim()
	var capErr *domain.ReviewerAtCapacityError
	if !errors.As(err, &capErr) || capErr.Reviewers[0].Open != 2 {
		t.Fatalf("2 piezas en curso sin PR llenan el tope de 2: %v %+v", err, capErr)
	}
}

// claim-next no da piezas de una meta que gastó su presupuesto declarado, lo
// dice con lo gastado, avisa al dueño una vez, y en cuanto el dueño lo sube
// vuelve a dar.
//
// Roturas que atrapa: no mirar el presupuesto; parar antes de gastarlo
// entero o dejar seguir al llegar justo a él; contestar otra cosa que
// `budget-spent`; no avisar al dueño, avisarle a otro, o avisarle cada vez que
// un agente pregunta; y no volver a avisar cuando el dueño lo sube y se gasta
// otra vez.
func TestClaimNextStopsWhenTheBudgetIsSpent(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	bell := &notificadorEspia{}
	f.goals.WithNotifier(bell)
	g := f.goal(t, "g-1", "space-1", domain.GoalActive)
	for _, p := range []string{"p-1", "p-2", "p-3"} {
		f.piece(t, p, g.ID, "0."+p[2:], domain.AutonomyAuto, domain.ReportPending)
	}
	spend := func(usd float64) {
		t.Helper()
		if _, err := f.goals.AddEntry(asAgent("s1"), anaToken, g, domain.AddGoalEntryRequest{
			Kind: domain.GoalEntrySpend, ItemID: "p-1", USD: &usd}); err != nil {
			t.Fatal(err)
		}
	}
	claim := func() (*domain.ClaimNextResponse, error) {
		return f.goals.ClaimNext(asAgent("s1"), "u-bea", repository.ClaimScope{SpaceID: "space-1"})
	}
	spent := func(what string) *domain.BudgetSpentError {
		t.Helper()
		_, err := claim()
		var b *domain.BudgetSpentError
		if !errors.As(err, &b) {
			t.Fatalf("%s: quería budget-spent y fue %v", what, err)
		}
		return b
	}

	spend(9.99)
	if got, err := claim(); err != nil || got.Task.Task.ID != "p-1" {
		t.Fatalf("con 9.99 de 10 se sigue dando: %v", err)
	}
	spend(0.01)
	b := spent("10 de 10")
	if b.Pieces != 2 || len(b.Goals) != 1 || b.Goals[0] != (domain.GoalSpend{GoalID: "g-1", BudgetUSD: 10, SpentUSD: 10}) {
		t.Fatalf("lo que dice: %+v", b)
	}
	spent("otro agente pregunta")
	owner := 0
	for _, a := range bell.avisos {
		if a.userID != "u-ana" {
			t.Fatalf("el aviso es del dueño, no de %s", a.userID)
		}
		owner++
	}
	if owner != 1 {
		t.Fatalf("un aviso al dueño, no uno por pregunta: %d", owner)
	}

	budget := 20.0
	if err := f.goals.Update(context.Background(), anaInPerson, g, domain.UpdateGoalRequest{BudgetUSD: &budget}); err != nil {
		t.Fatal(err)
	}
	if got, err := claim(); err != nil || got.Task.Task.ID != "p-2" {
		t.Fatalf("con presupuesto nuevo se vuelve a dar: %v", err)
	}
	spend(10)
	spent("gastado otra vez")
	if len(bell.avisos) != 2 {
		t.Fatalf("gastado otra vez, otro aviso: %d", len(bell.avisos))
	}
}

// Descartar una pieza (cerrarla sin PASA) lo hace sólo una persona en
// persona, por las dos puertas, y queda en el registro con su motivo; darla
// por hecha sigue pidiendo el veredicto también en persona, y con un token
// cerrar sin veredicto es el 409 de siempre.
//
// Roturas que atrapa: dejar descartar a un token (también de superadmin);
// no dejar descartar a una persona en persona; dejar que una persona en
// persona la dé por hecha sin veredicto; no apuntar el descarte, o sin su
// motivo, o apuntarlo por una sola puerta; y apuntarlo cuando la pieza tenía
// su PASA (eso no es descartar); descartar sin motivo (o pedírselo a una
// pieza con su PASA, que no se descarta).
func TestOnlyAPersonInPersonDiscardsAPiece(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	reports := reportSvcDePrueba(f.db, &notificadorEspia{})
	g := f.goal(t, "g-1", "space-1", domain.GoalActive)
	for _, id := range []string{"p-board", "p-screen", "p-clean"} {
		f.piece(t, id, g.ID, "0.5", domain.AutonomyAuto, domain.ReportInProgress)
	}
	// La pantalla de reportes contesta con el detalle de una ficha del cliente.
	if err := f.db.Create(&domain.ReportProject{BaseModel: domain.BaseModel{ID: "proj-1"}, OrgID: "org-1",
		Name: "Acme", Slug: "acme", IngestKeyHash: []byte{1}}).Error; err != nil {
		t.Fatal(err)
	}
	f.db.Model(&domain.Item{}).Where("id = ?", "p-screen").
		Updates(map[string]any{"project_id": "proj-1", "visibility": domain.VisibilityPublic})
	superToken := &domain.ClaimsJWT{UserID: "u-ana", ViaToken: true, Superadmin: true}
	board := func(c *domain.ClaimsJWT, id string, to domain.ReportStatus, reason string) error {
		return f.tasks.MoveTask(inCtx(c), id, c.UserID, domain.MoveTaskRequest{
			StatusID: domain.SyntheticStatusID("list-1", to), Reason: reason})
	}
	screen := func(c *domain.ClaimsJWT, id string, to domain.ReportStatus, reason string) error {
		_, err := reports.Update(inCtx(c), "team", c.UserID, id, domain.UpdateReportRequest{Status: &to, Reason: reason})
		return err
	}
	for _, c := range []*domain.ClaimsJWT{anaToken, superToken} {
		wantNeedsCleanVerdict(t, board(c, "p-board", domain.ReportClosed, "x"), "token, tablero")
		wantNeedsCleanVerdict(t, screen(c, "p-screen", domain.ReportClosed, "x"), "token, reportes")
	}
	wantNeedsCleanVerdict(t, board(anaInPerson, "p-board", domain.ReportResolved, ""), "hecha en persona, tablero")
	wantNeedsCleanVerdict(t, screen(anaInPerson, "p-screen", domain.ReportResolved, ""), "hecha en persona, reportes")

	if err := board(anaInPerson, "p-board", domain.ReportClosed, "duplicada de otra pieza"); err != nil {
		t.Fatalf("una persona en persona la descarta por el tablero: %v", err)
	}
	f.verdict(t, g, "p-clean", "s2", "PASA", time.Now().Add(-time.Minute))
	if err := screen(anaInPerson, "p-screen", domain.ReportClosed, "  "); !errors.Is(err, ErrReasonRequired) {
		t.Fatalf("sin motivo no se descarta: %v", err)
	}
	if err := board(anaInPerson, "p-clean", domain.ReportClosed, ""); err != nil {
		t.Fatalf("una pieza con su PASA se cierra sin motivo: no es un descarte (%v)", err)
	}
	setStatus(t, f.db, "p-clean", domain.ReportInProgress)
	if err := screen(anaInPerson, "p-screen", domain.ReportClosed, "ya no hace falta"); err != nil {
		t.Fatalf("una persona en persona la descarta por reportes: %v", err)
	}
	if err := board(anaInPerson, "p-clean", domain.ReportClosed, "no cuenta"); err != nil {
		t.Fatal(err)
	}
	var entries []domain.GoalEntry
	f.db.Where("kind = ?", domain.GoalEntryDiscard).Order("body").Find(&entries)
	got := map[string]string{}
	for _, e := range entries {
		if e.AuthorID != "u-ana" || e.GoalID != g.ID {
			t.Fatalf("el descarte es de quien lo hizo, en su meta: %+v", e)
		}
		got[*e.ItemID] = e.Body
	}
	want := map[string]string{"p-board": "duplicada de otra pieza", "p-screen": "ya no hace falta"}
	if fmt.Sprint(got) != fmt.Sprint(want) {
		t.Fatalf("el registro: %v, quería %v", got, want)
	}
}

// Si el descarte no se puede apuntar, la pieza no queda cerrada: el registro
// y el cambio de estado van en una transacción, por las dos puertas. El fallo
// lo pone Postgres (una restricción que rechaza la línea), no un gancho.
//
// Rotura que atrapa: apuntar el descarte después de guardar el estado, fuera
// de su transacción, por cualquiera de las dos puertas.
func TestADiscardThatCannotBeRecordedDoesNotClose(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	reports := reportSvcDePrueba(f.db, &notificadorEspia{})
	g := f.goal(t, "g-1", "space-1", domain.GoalActive)
	f.piece(t, "p-board", g.ID, "0.5", domain.AutonomyAuto, domain.ReportInProgress)
	f.piece(t, "p-screen", g.ID, "0.5", domain.AutonomyAuto, domain.ReportInProgress)
	if err := f.db.Create(&domain.ReportProject{BaseModel: domain.BaseModel{ID: "proj-1"}, OrgID: "org-1",
		Name: "Acme", Slug: "acme", IngestKeyHash: []byte{1}}).Error; err != nil {
		t.Fatal(err)
	}
	f.db.Model(&domain.Item{}).Where("id = ?", "p-screen").
		Updates(map[string]any{"project_id": "proj-1", "visibility": domain.VisibilityPublic})
	if err := f.db.Exec(`ALTER TABLE goal_entries ADD CONSTRAINT no_discard CHECK (kind <> 'discard')`).Error; err != nil {
		t.Fatal(err)
	}
	closed := domain.ReportClosed
	if err := f.tasks.MoveTask(inCtx(anaInPerson), "p-board", "u-ana", domain.MoveTaskRequest{
		StatusID: domain.SyntheticStatusID("list-1", closed), Reason: "duplicada"}); err == nil {
		t.Fatal("el tablero contestó bien sin poder apuntar el descarte")
	}
	if _, err := reports.Update(inCtx(anaInPerson), "team", "u-ana", "p-screen",
		domain.UpdateReportRequest{Status: &closed, Reason: "duplicada"}); err == nil {
		t.Fatal("reportes contestó bien sin poder apuntar el descarte")
	}
	for _, id := range []string{"p-board", "p-screen"} {
		if got := statusOf(t, f.db, id); got != domain.ReportInProgress {
			t.Fatalf("%s quedó %s sin registro del descarte", id, got)
		}
	}
}

type claimResult struct {
	got *domain.ClaimNextResponse
	err error
}

// netForAHang: sólo una red para que una regresión a un candado que espera no
// cuelgue la suite entera. No es una aserción de tiempo: lo correcto contesta
// en milisegundos y nadie mide cuánto.
const netForAHang = 2 * time.Minute

// claimWithin: un ClaimNext que no puede quedarse esperando.
func (f *goalFixture) claimWithin(t *testing.T, session string, scope repository.ClaimScope) claimResult {
	t.Helper()
	done := make(chan claimResult, 1)
	go func() {
		got, err := f.goals.ClaimNext(asAgent(session), "u-ana", scope)
		done <- claimResult{got, err}
	}()
	select {
	case r := <-done:
		return r
	case <-time.After(netForAHang):
		t.Fatal("ClaimNext se quedó esperando un candado: tenía que saltarse la pieza")
		return claimResult{}
	}
}

// claimRace: dos ClaimNext de verdad a la vez. Una `Gate` retiene al primero
// con su pieza ya en curso, el candado de su revisor tomado y sin commit; el
// segundo corre entero mientras tanto (con try-lock no espera a nadie) y
// después se suelta al primero.
func (f *goalFixture) claimRace(t *testing.T, scope repository.ClaimScope) (claimResult, claimResult) {
	t.Helper()
	arrived, gate := make(chan struct{}), make(chan struct{})
	var held atomic.Bool
	f.tasks.repo.SetClaimHook(func(string) {
		if held.CompareAndSwap(false, true) {
			close(arrived)
			<-gate
		}
	})
	defer f.tasks.repo.SetClaimHook(nil)
	first := make(chan claimResult, 1)
	go func() {
		got, err := f.goals.ClaimNext(asAgent("s1"), "u-ana", scope)
		first <- claimResult{got, err}
	}()
	<-arrived
	var other claimResult
	func() {
		defer close(gate)
		other = f.claimWithin(t, "s2", scope)
	}()
	return <-first, other
}

func (f *goalFixture) raceForOneSlot(t *testing.T) repository.ClaimScope {
	t.Helper()
	g := f.goal(t, "g-1", "space-1", domain.GoalActive)
	f.db.Model(g).Update("wip_per_reviewer", 1)
	f.piece(t, "p-x", g.ID, "0.3", domain.AutonomyAuto, domain.ReportPending)
	f.piece(t, "p-y", g.ID, "0.6", domain.AutonomyAuto, domain.ReportPending)
	f.reviewedBy(t, "p-x", "u-bea")
	f.reviewedBy(t, "p-y", "u-bea")
	return repository.ClaimScope{GoalID: g.ID}
}

func (f *goalFixture) beaInFlight(t *testing.T) int64 {
	t.Helper()
	var n int64
	f.db.Raw(`SELECT COUNT(*) FROM items WHERE reviewer_user_id = 'u-bea' AND status = 'in_progress'`).Scan(&n)
	return n
}

// Dos agentes piden a la vez piezas del mismo revisor, al que le queda un
// hueco: uno se la lleva y el otro no pasa el tope. El segundo encuentra el
// candado del revisor ocupado y se salta su pieza sin esperar; cuando el
// primero termina, el revisor está lleno de verdad.
//
// Roturas que atrapa: no tomar el candado del revisor (el segundo no ve el
// reclamo sin commit y se lleva la otra: 2 en vuelo con tope 1); tomarlo pero
// no volver a contar; contar con un `>` que deja pasar uno más; esperar el
// candado en vez de saltar (se queda esperando al primero, que no termina
// hasta que el segundo conteste).
func TestTwoClaimsAtOnceDoNotPassTheReviewersCap(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	scope := f.raceForOneSlot(t)
	mine, other := f.claimRace(t, scope)
	if mine.err != nil || mine.got.Task.Task.ID != "p-x" {
		t.Fatalf("el primero se lleva p-x: %+v %v", mine.got, mine.err)
	}
	if other.got != nil {
		t.Fatalf("el segundo se llevó %s con el revisor en su tope", other.got.Task.Task.ID)
	}
	if r := nothingReady(t, other.err); r != domain.NothingAllTaken {
		t.Fatalf("mientras el primero reclama, la otra la está tomando alguien: %s", r)
	}
	if n := f.beaInFlight(t); n != 1 {
		t.Fatalf("Bea tiene %d en vuelo con tope 1", n)
	}
	var capErr *domain.ReviewerAtCapacityError
	if r := f.claimWithin(t, "s3", scope); !errors.As(r.err, &capErr) {
		t.Fatalf("ya con el commit, el revisor está lleno: %+v %v", r.got, r.err)
	}
}

// Si otro reclamo del mismo revisor hace commit entre la consulta que eligió
// la pieza y el candado, el recuento con el candado tomado lo ve: la consulta
// no (su foto es de antes). El otro reclamo corre entero, por otra conexión,
// dentro del gancho de ese hueco.
//
// Rotura que atrapa: tomar el candado y fiarse de la cuenta de la consulta
// (no volver a contar): 2 en vuelo con tope 1.
func TestTheCapIsCountedAgainOnceTheReviewerIsLocked(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	scope := f.raceForOneSlot(t)
	var other claimResult
	var fired atomic.Bool
	f.goals.goals.SetPickHook(func() {
		if fired.CompareAndSwap(false, true) {
			other = f.claimWithin(t, "s2", scope)
		}
	})
	defer f.goals.goals.SetPickHook(nil)
	mine := f.claimWithin(t, "s1", scope)
	if other.err != nil || other.got.Task.Task.ID != "p-y" {
		t.Fatalf("el de en medio se salta p-x (tomada) y se lleva p-y: %+v %v", other.got, other.err)
	}
	if mine.got != nil {
		t.Fatalf("el primero se llevó %s con Bea ya en su tope", mine.got.Task.Task.ID)
	}
	if n := f.beaInFlight(t); n != 1 {
		t.Fatalf("Bea tiene %d en vuelo con tope 1", n)
	}
}

// Con el candado de un revisor tomado por otra transacción abierta (otro
// reclamo en otra réplica), claim-next da la pieza de otro revisor sin
// quedarse esperando. Rotura que atrapa: volver al candado que espera
// (`pg_advisory_xact_lock`), que con dos reclamos cruzados se interbloquea.
func TestABusyReviewerIsSkippedWithoutWaiting(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalActive)
	f.piece(t, "p-bea", g.ID, "0.1", domain.AutonomyAuto, domain.ReportPending)
	f.piece(t, "p-ana", g.ID, "0.5", domain.AutonomyAuto, domain.ReportPending)
	f.reviewedBy(t, "p-bea", "u-bea")
	f.reviewedBy(t, "p-ana", "u-ana")
	other := f.db.Begin()
	defer other.Rollback()
	if err := other.Exec(`SELECT pg_advisory_xact_lock(hashtext('goal-reviewer:u-bea'))`).Error; err != nil {
		t.Fatal(err)
	}
	r := f.claimWithin(t, "s1", repository.ClaimScope{GoalID: g.ID})
	if r.err != nil || r.got.Task.Task.ID != "p-ana" {
		t.Fatalf("Bea está ocupada: se da la de Ana (%+v %v)", r.got, r.err)
	}
}

// Una pieza sin revisor no toma candado: ni siquiera el de un revisor vacío.
// Con `goal-reviewer:` tomado por otra transacción, la pieza se da igual.
// Rotura que atrapa: tomar el candado para todas las piezas.
func TestAPieceWithoutAReviewerTakesNoLock(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalActive)
	f.piece(t, "p-free", g.ID, "0.1", domain.AutonomyAuto, domain.ReportPending)
	other := f.db.Begin()
	defer other.Rollback()
	if err := other.Exec(`SELECT pg_advisory_xact_lock(hashtext('goal-reviewer:'))`).Error; err != nil {
		t.Fatal(err)
	}
	r := f.claimWithin(t, "s1", repository.ClaimScope{GoalID: g.ID})
	if r.err != nil || r.got.Task.Task.ID != "p-free" {
		t.Fatalf("una pieza sin revisor no espera ni salta por un candado: %+v %v", r.got, r.err)
	}
}

// Y el segundo, al encontrar al revisor ocupado, se salta esa pieza y se
// lleva la siguiente que sí puede (una sin revisor), en vez de irse sin nada.
// Rotura que atrapa: rendirse en cuanto la elegida no se puede dar.
func TestAClaimThatFindsTheReviewerFullTakesTheNextPiece(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	scope := f.raceForOneSlot(t)
	f.piece(t, "p-z", "g-1", "0.9", domain.AutonomyAuto, domain.ReportPending)
	mine, other := f.claimRace(t, scope)
	if mine.err != nil || mine.got.Task.Task.ID != "p-x" {
		t.Fatalf("el primero se lleva p-x: %+v %v", mine.got, mine.err)
	}
	if other.err != nil || other.got.Task.Task.ID != "p-z" {
		t.Fatalf("el segundo se salta p-y y se lleva p-z: %+v %v", other.got, other.err)
	}
	if n := f.beaInFlight(t); n != 1 {
		t.Fatalf("Bea tiene %d en vuelo con tope 1", n)
	}
}
