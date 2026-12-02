package service

import (
	"errors"
	"strings"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// Una pieza cuyo reclamo de sesión venció vuelve a repartirse
// (command-and-control-620), con Postgres de verdad y el reloj del servicio
// puesto a mano: «vencido» nunca depende de cuánto tarde la máquina.

// reclaimFixture: una meta activa, una pieza que reclamó la sesión `s0` a t0 y
// el reloj en t0. Devuelve cómo moverlo.
func reclaimFixture(t *testing.T) (*goalFixture, func(), time.Time, func(time.Time)) {
	t.Helper()
	f, cleanup := goalDB(t)
	t0 := time.Date(2026, 11, 30, 9, 0, 0, 0, time.UTC)
	clock := t0
	f.tasks.WithClock(func() time.Time { return clock })
	f.goal(t, "g-1", "space-1", domain.GoalActive)
	f.piece(t, "p-dead", "g-1", "0.1", domain.AutonomyAuto, domain.ReportPending)
	got, err := f.goals.ClaimNext(asAgent("s0"), "u-ana", repository.ClaimScope{GoalID: "g-1"})
	if err != nil || got.Task.Task.ID != "p-dead" {
		cleanup()
		t.Fatalf("la fixture: s0 reclama la pieza: %+v %v", got, err)
	}
	return f, cleanup, t0, func(at time.Time) { clock = at }
}

func reclaimEntries(t *testing.T, f *goalFixture) []domain.GoalEntry {
	t.Helper()
	var out []domain.GoalEntry
	if err := f.db.Where("kind = ?", domain.GoalEntryReclaim).Order("created_at, id").Find(&out).Error; err != nil {
		t.Fatal(err)
	}
	return out
}

// Con el reclamo vivo, claim-next no la da a nadie, tampoco en el instante en
// que vence (vence cuando el plazo ya pasó, como en el UPDATE de la fase 0);
// vencido, se la lleva otra sesión: sigue en curso, ahora con su reclamo y su
// plazo, y en el registro queda de quién era.
//
// Roturas que atrapa: ofrecer sólo `pending` (lo de antes: la pieza no vuelve
// nunca); no mirar el plazo, o comparar con `<=`. Éstas dos no le quitan la
// pieza a la sesión viva, porque el UPDATE de la fase 0 vuelve a mirar el
// plazo; lo que sí rompen es la cuenta del motivo, que la daba por libre y no
// en curso, y eso es lo que se mira. No escribir la línea
// del registro, o escribirla sin la sesión de antes, sin quién la toma o con
// la hora de la máquina en vez del reloj inyectado; y reclamarla desde
// `pending` (el UPDATE no la encuentra y no la da).
func TestAnExpiredClaimIsHandedOutAgain(t *testing.T) {
	f, cleanup, t0, setClock := reclaimFixture(t)
	defer cleanup()
	scope := repository.ClaimScope{GoalID: "g-1"}

	for _, at := range []time.Time{t0.Add(time.Hour), t0.Add(domain.ClaimLease)} {
		setClock(at)
		_, err := f.goals.ClaimNext(asAgent("s1"), "u-ana", scope)
		var n *domain.NothingReadyError
		if !errors.As(err, &n) || n.Reason != domain.NothingAllTaken ||
			n.Counts != (domain.PieceCounts{ActiveGoals: 1, InProgress: 1}) {
			t.Fatalf("a las %s el reclamo de s0 sigue vivo: %v", at.Sub(t0), err)
		}
	}

	late := t0.Add(domain.ClaimLease + time.Second)
	setClock(late)
	got, err := f.goals.ClaimNext(asAgent("s1"), "u-ana", scope)
	if err != nil {
		t.Fatalf("vencido, la pieza vuelve a repartirse: %v", err)
	}
	d := got.Task
	if d.Task.ID != "p-dead" || d.Task.Status != domain.ReportInProgress {
		t.Fatalf("se la lleva s1 y sigue en curso: %s %s", d.Task.ID, d.Task.Status)
	}
	if d.Claim == nil || d.Claim.Session != "s1" || d.Claim.LeaseUntil == nil ||
		!d.Claim.LeaseUntil.Equal(late.Add(domain.ClaimLease)) {
		t.Fatalf("el reclamo es de s1, con su plazo desde ahora: %+v", d.Claim)
	}

	entries := reclaimEntries(t, f)
	if len(entries) != 1 {
		t.Fatalf("una línea en el registro, y hay %d", len(entries))
	}
	e := entries[0]
	if e.GoalID != "g-1" || e.ItemID == nil || *e.ItemID != "p-dead" || e.AuthorID != "u-ana" ||
		e.Agent.Session != "s1" || !strings.Contains(e.Body, "s0") || !e.CreatedAt.Equal(late) {
		t.Fatalf("la línea dice qué pieza, de qué sesión era, quién la toma y cuándo: %+v (%s)", e, e.Body)
	}

	_, err = f.goals.ClaimNext(asAgent("s2"), "u-ana", scope)
	if r := nothingReady(t, err); r != domain.NothingAllTaken {
		t.Fatalf("con el reclamo nuevo de s1, nadie más: %s", r)
	}
}

// Lo que no es de nadie sólo lo es por un reclamo de sesión vencido: en curso
// sin sesión (una persona en persona, o arrastrada) no vence, y una hecha con
// restos de un reclamo viejo no se reabre.
//
// Roturas que atrapa: tratar como vencido un reclamo sin sesión (`claim_session
// IS NOT NULL`, con un plazo puesto a mano: un reclamo de persona no lo
// tiene); o no exigir `in_progress` (repartiría una pieza hecha).
func TestOnlyAnExpiredSessionClaimFreesAPiece(t *testing.T) {
	for _, c := range []struct {
		name  string
		spoil string
	}{
		{"en curso de una persona, sin sesión", `UPDATE items SET claim_session = NULL WHERE id = 'p-dead'`},
		{"hecha, con los restos de un reclamo vencido", `UPDATE items SET status = 'resolved' WHERE id = 'p-dead'`},
	} {
		t.Run(c.name, func(t *testing.T) {
			f, cleanup, t0, setClock := reclaimFixture(t)
			defer cleanup()
			if err := f.db.Exec(c.spoil).Error; err != nil {
				t.Fatal(err)
			}
			setClock(t0.Add(domain.ClaimLease + time.Hour))
			got, err := f.goals.ClaimNext(asAgent("s1"), "u-ana", repository.ClaimScope{GoalID: "g-1"})
			if err == nil {
				t.Fatalf("no es de nadie y claim-next la dio: %s", got.Task.Task.ID)
			}
			nothingReady(t, err)
		})
	}
}

// Una pieza con el reclamo vencido no pesa en el tope de su revisor, pero su
// PR abierta sí; y al explicar por qué no hay nada, cuenta como libre.
//
// Roturas que atrapa: contar la pieza vencida en vuelo (el revisor se queda
// lleno con un agente muerto y nada de él se reparte); dejar de contar su PR;
// y, en la cuenta del motivo, contarla en curso, o no contarla entre las
// libres, las que esperan o las manuales (decía «no quedan piezas» o «todo
// tomado» de una pieza que espera).
func TestAnExpiredClaimDoesNotWeighOnTheReviewer(t *testing.T) {
	f, cleanup, t0, setClock := reclaimFixture(t)
	defer cleanup()
	scope := repository.ClaimScope{GoalID: "g-1"}
	f.db.Model(&domain.Goal{}).Where("id = ?", "g-1").Update("wip_per_reviewer", 1)
	f.reviewedBy(t, "p-dead", "u-bea")
	f.piece(t, "p-next", "g-1", "0.5", domain.AutonomyAuto, domain.ReportPending)
	f.reviewedBy(t, "p-next", "u-bea")
	if err := f.tasks.repo.SetBlockers("p-dead", []string{"it-ajena"}); err != nil {
		t.Fatal(err)
	}
	atCap := func(what string, open int64) {
		t.Helper()
		_, err := f.goals.ClaimNext(asAgent("s9"), "u-ana", scope)
		var capErr *domain.ReviewerAtCapacityError
		if !errors.As(err, &capErr) {
			t.Fatalf("%s: quería reviewer-at-capacity y fue %v", what, err)
		}
		if len(capErr.Reviewers) != 1 || capErr.Reviewers[0] != (domain.ReviewerLoad{UserID: "u-bea", Open: open, Cap: 1}) {
			t.Fatalf("%s: la carga de Bea: %+v", what, capErr.Reviewers)
		}
	}
	counts := func(what string, reason domain.NothingReadyReason, want domain.PieceCounts) {
		t.Helper()
		_, err := f.goals.ClaimNext(asAgent("s9"), "u-ana", scope)
		var n *domain.NothingReadyError
		if !errors.As(err, &n) {
			t.Fatalf("%s: quería nothing-ready y fue %v", what, err)
		}
		if n.Reason != reason || n.Counts != want {
			t.Fatalf("%s: %s %+v, quería %s %+v", what, n.Reason, n.Counts, reason, want)
		}
	}

	setClock(t0.Add(time.Hour))
	atCap("con s0 vivo, su pieza ocupa el hueco de Bea", 1)
	// En el instante en que vence, el reclamo aún no está vencido: si el tope
	// dejara de contarla ahí, la pieza no sería ni libre ni en vuelo y Bea
	// recibiría una de más.
	setClock(t0.Add(domain.ClaimLease))
	atCap("en el instante en que vence, la pieza de s0 todavía ocupa el hueco", 1)

	setClock(t0.Add(domain.ClaimLease + time.Second))
	got, err := f.goals.ClaimNext(asAgent("s1"), "u-ana", scope)
	if err != nil || got.Task.Task.ID != "p-next" {
		t.Fatalf("s0 ya no está: su pieza no ocupa el hueco de Bea: %+v %v", got, err)
	}

	// Sólo queda la vencida, y espera a otra tarea; después, sin esperar,
	// es manual.
	f.db.Exec(`UPDATE items SET status = 'resolved', claim_user_id = NULL, claim_session = NULL,
		claim_lease_until = NULL WHERE id = 'p-next'`)
	counts("la vencida espera", domain.NothingAllWaiting,
		domain.PieceCounts{ActiveGoals: 1, Pending: 1, Waiting: 1})
	if err := f.tasks.repo.SetBlockers("p-dead", nil); err != nil {
		t.Fatal(err)
	}
	f.db.Exec(`UPDATE items SET autonomy = 'manual' WHERE id = 'p-dead'`)
	counts("la vencida es manual", domain.NothingAllManual,
		domain.PieceCounts{ActiveGoals: 1, Pending: 1, Manual: 1})

	// Con una PR abierta, la vencida pesa por su PR.
	f.db.Exec(`UPDATE items SET status = 'pending' WHERE id = 'p-next'`)
	f.prOn(t, "p-dead", "7", domain.PRStateOpen)
	atCap("la PR de la vencida sigue en vuelo para Bea", 1)
}

// Dos sesiones piden a la vez una pieza vencida: una se la lleva, la otra no,
// y queda una sola línea en el registro. Una `Gate` retiene a la primera con
// la pieza ya reclamada y sin commit; la segunda corre entera mientras tanto.
//
// Roturas que atrapa: que la segunda, al no ver el reclamo sin commit, se la
// lleve también (quitar `FOR UPDATE … SKIP LOCKED` sólo no basta: el UPDATE
// de la fase 0 vuelve a mirar el plazo ya renovado), o dos líneas «la toma
// otra sesión» para una sola pieza.
func TestTwoSessionsDoNotBothTakeAnExpiredPiece(t *testing.T) {
	f, cleanup, t0, setClock := reclaimFixture(t)
	defer cleanup()
	setClock(t0.Add(domain.ClaimLease + time.Second))
	mine, other := f.claimRace(t, repository.ClaimScope{GoalID: "g-1"})
	if mine.err != nil || mine.got.Task.Task.ID != "p-dead" {
		t.Fatalf("la primera se la lleva: %+v %v", mine.got, mine.err)
	}
	if other.err == nil {
		t.Fatalf("la segunda también se llevó %s", other.got.Task.Task.ID)
	}
	nothingReady(t, other.err)
	var it domain.Item
	f.db.First(&it, "id = ?", "p-dead")
	if it.ClaimSession == nil || *it.ClaimSession != "s1" {
		t.Fatalf("el reclamo es de s1: %v", it.ClaimSession)
	}
	if n := len(reclaimEntries(t, f)); n != 1 {
		t.Fatalf("una sola línea en el registro, y hay %d", n)
	}
}

// Al reasignarse, la pieza no cambia de columna pero sí de sesión y de
// responsables: un tablero abierto tiene que enterarse, como cuando se
// reclama una tarea en curso (`task:update`).
//
// Roturas que atrapa: no publicar nada en el camino del reclamo vencido (el
// tablero sigue enseñando al agente muerto hasta la próxima lectura), o
// publicar sin decir qué tarea.
func TestAReclaimedPieceIsAnnouncedToOpenBoards(t *testing.T) {
	f, cleanup, t0, setClock := reclaimFixture(t)
	defer cleanup()
	hub := events.NewHub()
	f.tasks.hub = hub
	hears, closeHub := hub.Subscribe("u-bea", []string{"org-1"})
	defer closeHub()

	setClock(t0.Add(domain.ClaimLease + time.Second))
	if _, err := f.goals.ClaimNext(asAgent("s1"), "u-ana", repository.ClaimScope{GoalID: "g-1"}); err != nil {
		t.Fatal(err)
	}
	for {
		select {
		case e := <-hears:
			data, _ := e.Data.(map[string]string)
			if e.Type == "task:update" && data["taskId"] == "p-dead" && data["listId"] == "list-1" {
				return
			}
		default:
			t.Fatal("la pieza cambió de sesión y ningún tablero se enteró")
		}
	}
}
