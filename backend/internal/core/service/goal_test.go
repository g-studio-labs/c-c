package service

import (
	"context"
	"errors"
	"fmt"
	"sync/atomic"
	"testing"
	"time"

	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// Las metas (command-and-control-606, fase 1).

type goalFixture struct {
	db    *gorm.DB
	tasks *TaskService
	goals *GoalService
}

func goalDB(t *testing.T) (*goalFixture, func()) {
	t.Helper()
	db, cleanup := myWorkDB(t)
	if err := db.AutoMigrate(&domain.Goal{}, &domain.GoalEntry{}, &domain.Request{}, &domain.OrgMembership{}); err != nil {
		cleanup()
		t.Fatal(err)
	}
	tasks := myWorkSvc(db)
	claimUsers(t, tasks)
	for _, u := range []string{"u-ana", "u-bea"} {
		if err := db.Create(&domain.OrgMembership{OrgID: "org-1", UserID: u, Role: domain.OrgRoleMember}).Error; err != nil {
			cleanup()
			t.Fatal(err)
		}
	}
	db.Exec(`UPDATE task_spaces SET key = 'cac' WHERE id = 'space-1'`)
	return &goalFixture{db: db, tasks: tasks,
		goals: NewGoalService(repository.NewGoalRepository(db, tasks.repo), tasks)}, cleanup
}

var (
	anaInPerson = &domain.ClaimsJWT{UserID: "u-ana"}
	anaToken    = &domain.ClaimsJWT{UserID: "u-ana", ViaToken: true}
)

func (f *goalFixture) goal(t *testing.T, id, spaceID string, status domain.GoalStatus) *domain.Goal {
	t.Helper()
	g := &domain.Goal{OrgID: "org-1", SpaceID: spaceID, Title: "Meta " + id, OwnerUserID: "u-ana",
		Status: status, DoneCriterion: "todo cerrado", SpecPageID: "page-1", BudgetUSD: 10}
	g.ID = id
	if err := f.goals.goals.CreateGoal(g); err != nil {
		t.Fatal(err)
	}
	return g
}

// piece: una pieza escrita a mano, para montar cada caso sin pasar por split.
func (f *goalFixture) piece(t *testing.T, id, goalID, rank string, autonomy domain.TaskAutonomy, status domain.ReportStatus) *domain.Item {
	t.Helper()
	it := &domain.Item{OrgID: "org-1", ListID: "list-1", SpaceID: "space-1", Title: "Pieza " + id,
		Status: status, Autonomy: autonomy, GoalID: &goalID, Rank: rank, Visibility: domain.VisibilityInternal}
	it.ID = id
	if err := f.db.Create(it).Error; err != nil {
		t.Fatal(err)
	}
	return it
}

func asAgent(session string) context.Context {
	return domain.WithAgent(context.Background(), &domain.AgentStamp{Role: "builder", Model: "opus", Session: session})
}

func nothingReady(t *testing.T, err error) domain.NothingReadyReason {
	t.Helper()
	var n *domain.NothingReadyError
	if !errors.As(err, &n) {
		t.Fatalf("quería nothing-ready, y fue %v", err)
	}
	return n.Reason
}

// ─── La 501: autonomía ───────────────────────────────────────────────────────

// Una tarea es `manual` si nadie dice otra cosa, se puede cambiar, y «lo que
// un agente puede tomar solo» es un filtro. Roturas que atrapa: no guardar la
// autonomía al crear o al editar, o ignorar el filtro.
func TestAutonomyIsManualUnlessSaidAndFiltersMyWork(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	list, err := f.tasks.FindList("list-1")
	if err != nil {
		t.Fatal(err)
	}
	plain, err := f.tasks.CreateTask(context.Background(), list, "org-1", "u-ana", domain.CreateTaskRequest{Title: "Sin decir"})
	if err != nil {
		t.Fatal(err)
	}
	auto, err := f.tasks.CreateTask(context.Background(), list, "org-1", "u-ana",
		domain.CreateTaskRequest{Title: "Para un agente", Autonomy: domain.AutonomyAuto})
	if err != nil {
		t.Fatal(err)
	}
	approve := domain.AutonomyApprove
	if err := f.tasks.UpdateTask(context.Background(), plain.ID, "u-ana", domain.UpdateTaskRequest{Autonomy: &approve}); err != nil {
		t.Fatal(err)
	}
	for id, want := range map[string]domain.TaskAutonomy{
		plain.ID: domain.AutonomyApprove, auto.ID: domain.AutonomyAuto, "it-ajena": domain.AutonomyManual,
	} {
		d, err := f.tasks.Detail(id)
		if err != nil {
			t.Fatal(err)
		}
		if d.Task.Autonomy != want {
			t.Errorf("%s: quería %s, el detalle dice %q", id, want, d.Task.Autonomy)
		}
	}
	got, err := f.tasks.ListOpen([]string{"org-1"}, false, "org-1", 0,
		domain.OpenTaskFilter{Autonomy: []domain.TaskAutonomy{domain.AutonomyAuto, domain.AutonomyApprove}})
	if err != nil {
		t.Fatal(err)
	}
	ids := idsDe(got)
	if len(ids) != 2 || !ids[plain.ID] || !ids[auto.ID] {
		t.Fatalf("el filtro da sólo lo de un agente: %v", ids)
	}
	for _, o := range got {
		if !o.Autonomy.Unattended() {
			t.Fatalf("la línea dice su autonomía: %+v", o)
		}
	}
}

// ─── Partir: piezas internas e independientes ─────────────────────────────────

// Las piezas nacen internas aunque la lista sea de un cliente, con su meta,
// sus `touches` normalizados, su autonomía y lo que esperan. Roturas que
// atrapa: heredar el canal (gasta un folio y publica en su tablero), olvidar
// la meta o los touches, o no guardar el `after` como bloqueo.
func TestPiecesAreBornInternalWithTheirTouches(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	f.db.Exec(`UPDATE task_lists SET project_id = 'proj-1' WHERE id = 'list-1'`)
	g := f.goal(t, "g-1", "space-1", domain.GoalSpecified)
	out, err := f.goals.AddPieces(asAgent("s1"), anaToken, g, domain.AddPiecesRequest{
		ListID: "list-1",
		Pieces: []domain.NewPiece{
			{Title: "Uno", Touches: []string{"./backend/internal/core/"}, Autonomy: domain.AutonomyAuto},
			{Title: "Dos", Touches: []string{"backend/internal/core/domain"}, After: []int{0}},
		},
	})
	if err != nil {
		t.Fatal(err)
	}
	if len(out) != 2 {
		t.Fatalf("dos piezas: %d", len(out))
	}
	one, two := out[0].Task, out[1].Task
	for _, p := range []domain.Task{one, two} {
		if p.ProjectID != "" || p.Visibility != domain.VisibilityInternal {
			t.Fatalf("una pieza nace interna: %q %s", p.ProjectID, p.Visibility)
		}
		if p.GoalID == nil || *p.GoalID != g.ID {
			t.Fatalf("una pieza sabe de qué meta es: %v", p.GoalID)
		}
	}
	if len(one.Touches) != 1 || one.Touches[0] != "backend/internal/core" {
		t.Fatalf("touches normalizados: %v", one.Touches)
	}
	if one.Autonomy != domain.AutonomyAuto || two.Autonomy != domain.AutonomyManual {
		t.Fatalf("la autonomía, y manual si no se dice: %s %s", one.Autonomy, two.Autonomy)
	}
	if len(out[1].BlockedBy) != 1 || out[1].BlockedBy[0].ID != one.ID {
		t.Fatalf("«después de la 0» es un bloqueo de verdad: %+v", out[1].BlockedBy)
	}
	var split int64
	f.db.Model(&domain.GoalEntry{}).Where("goal_id = ? AND kind = ?", g.ID, domain.GoalEntrySplit).Count(&split)
	if split != 1 {
		t.Fatalf("partir deja su línea en el registro: %d", split)
	}
}

// Dos piezas que tocan lo mismo sin esperar una a la otra no entran, ni entre
// las del lote ni contra las abiertas que ya había; una cerrada ya no cuenta.
// Roturas que atrapa: no comprobar al partir, comprobar sólo dentro del lote,
// o contar las cerradas.
func TestOverlappingPiecesNeedABlocker(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalSpecified)
	countPieces := func() int64 {
		var n int64
		f.db.Model(&domain.Item{}).Where("goal_id = ?", g.ID).Count(&n)
		return n
	}
	_, err := f.goals.AddPieces(context.Background(), anaInPerson, g, domain.AddPiecesRequest{
		ListID: "list-1",
		Pieces: []domain.NewPiece{
			{Title: "Uno", Touches: []string{"backend"}},
			{Title: "Dos", Touches: []string{"backend/internal"}},
		},
	})
	var overlap *domain.PiecesOverlapError
	if !errors.As(err, &overlap) || len(overlap.Pairs) != 1 {
		t.Fatalf("dos piezas que se pisan entraron: %v", err)
	}
	if n := countPieces(); n != 0 {
		t.Fatalf("un lote rechazado no deja ninguna a medias: %d", n)
	}
	first, err := f.goals.AddPieces(context.Background(), anaInPerson, g, domain.AddPiecesRequest{
		ListID: "list-1", Pieces: []domain.NewPiece{{Title: "Uno", Touches: []string{"backend"}}},
	})
	if err != nil {
		t.Fatal(err)
	}
	_, err = f.goals.AddPieces(context.Background(), anaInPerson, g, domain.AddPiecesRequest{
		ListID: "list-1", Pieces: []domain.NewPiece{{Title: "Dos", Touches: []string{"backend/internal"}}},
	})
	if !errors.As(err, &overlap) {
		t.Fatalf("una nueva que pisa una abierta entró: %v", err)
	}
	if _, err := f.goals.AddPieces(context.Background(), anaInPerson, g, domain.AddPiecesRequest{
		ListID: "list-1", Pieces: []domain.NewPiece{{Title: "Dos", Touches: []string{"backend/internal"},
			BlockedBy: []string{first[0].Ref}}},
	}); err != nil {
		t.Fatalf("esperando a la otra, por su ref, sí entra: %v", err)
	}
	f.db.Exec(`UPDATE items SET status = 'closed' WHERE goal_id = ?`, g.ID)
	if _, err := f.goals.AddPieces(context.Background(), anaInPerson, g, domain.AddPiecesRequest{
		ListID: "list-1", Pieces: []domain.NewPiece{{Title: "Tres", Touches: []string{"backend"}}},
	}); err != nil {
		t.Fatalf("una pieza cerrada ya no pisa a nadie: %v", err)
	}
}

// ─── Activar ─────────────────────────────────────────────────────────────────

// Por el servicio: un agente con el token del dueño no fija el presupuesto ni
// activa; el dueño en persona sí, y sólo si las piezas abiertas no se pisan.
// Roturas que atrapa: que Create o Update dejen poner presupuesto a un token,
// que SetStatus no compruebe los solapes al activar, o que no deje su línea.
func TestActivatingAGoalThroughTheService(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	sp, err := f.tasks.FindSpace("space-1")
	if err != nil {
		t.Fatal(err)
	}
	budget := 25.0
	if _, err := f.goals.Create(asAgent("s1"), anaToken, sp, domain.CreateGoalRequest{
		SpaceID: "space-1", Title: "Con presupuesto", BudgetUSD: &budget,
	}); !errors.Is(err, domain.ErrGoalOwnerInPerson) {
		t.Fatalf("un agente se fijó el presupuesto al crear: %v", err)
	}
	g, err := f.goals.Create(asAgent("s1"), anaToken, sp, domain.CreateGoalRequest{
		SpaceID: "space-1", Title: "Las brechas", DoneCriterion: "las 13 cerradas", SpecPageID: "page-1",
	})
	if err != nil {
		t.Fatal(err)
	}
	if g.OwnerUserID != "u-ana" || g.Status != domain.GoalDraft || g.Seq != 1 {
		t.Fatalf("la crea en borrador, de la persona del token: %+v", g)
	}
	if err := f.goals.Update(asAgent("s1"), anaToken, g, domain.UpdateGoalRequest{BudgetUSD: &budget}); !errors.Is(err, domain.ErrGoalOwnerInPerson) {
		t.Fatalf("un agente se fijó el presupuesto: %v", err)
	}
	if err := f.goals.Update(context.Background(), anaInPerson, g, domain.UpdateGoalRequest{BudgetUSD: &budget}); err != nil {
		t.Fatal(err)
	}
	reload := func() *domain.Goal {
		g, err := f.goals.FindGoal(g.ID)
		if err != nil {
			t.Fatal(err)
		}
		return g
	}
	if err := f.goals.SetStatus(context.Background(), anaInPerson, reload(), domain.GoalStatusRequest{Status: domain.GoalSpecified}); err != nil {
		t.Fatal(err)
	}
	// Dos piezas que se pisan, metidas por debajo de split: activar las mira.
	a := f.piece(t, "p-a", g.ID, "0.2", domain.AutonomyAuto, domain.ReportPending)
	b := f.piece(t, "p-b", g.ID, "0.4", domain.AutonomyAuto, domain.ReportPending)
	f.db.Exec(`UPDATE items SET touches = '["backend"]' WHERE id IN (?, ?)`, a.ID, b.ID)

	if err := f.goals.SetStatus(asAgent("s1"), anaToken, reload(), domain.GoalStatusRequest{Status: domain.GoalActive}); !errors.Is(err, domain.ErrGoalOwnerInPerson) {
		t.Fatalf("un agente activó la meta: %v", err)
	}
	var overlap *domain.PiecesOverlapError
	if err := f.goals.SetStatus(context.Background(), anaInPerson, reload(), domain.GoalStatusRequest{Status: domain.GoalActive}); !errors.As(err, &overlap) {
		t.Fatalf("se activó con dos piezas que se pisan: %v", err)
	}
	if err := f.tasks.repo.SetBlockers(b.ID, []string{a.ID}); err != nil {
		t.Fatal(err)
	}
	if err := f.goals.SetStatus(context.Background(), anaInPerson, reload(), domain.GoalStatusRequest{Status: domain.GoalActive}); err != nil {
		t.Fatalf("el dueño en persona la activa: %v", err)
	}
	if got := reload(); got.Status != domain.GoalActive || got.ActivatedAt == nil {
		t.Fatalf("activa y con fecha: %+v", got)
	}
	var pieces *domain.GoalPiecesOpenError
	if err := f.goals.SetStatus(asAgent("s1"), anaToken, reload(), domain.GoalStatusRequest{Status: domain.GoalDone}); !errors.As(err, &pieces) || pieces.Open != 2 {
		t.Fatalf("hecha con dos piezas abiertas: %v", err)
	}
	var lines int64
	f.db.Model(&domain.GoalEntry{}).Where("goal_id = ? AND kind = ?", g.ID, domain.GoalEntryStatus).Count(&lines)
	if lines != 2 {
		t.Fatalf("cada cambio de estado deja su línea: %d", lines)
	}
}

// Un gasto declarado suma al de la meta; una entrada sobre una tarea que no
// es de la meta se rechaza.
func TestGoalEntriesAppendAndCountSpend(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalActive)
	f.piece(t, "p-1", g.ID, "0.5", domain.AutonomyAuto, domain.ReportPending)
	usd := 1.25
	for i := 0; i < 2; i++ {
		if _, err := f.goals.AddEntry(asAgent("s1"), anaToken, g, domain.AddGoalEntryRequest{
			Kind: domain.GoalEntrySpend, ItemID: "p-1", USD: &usd}); err != nil {
			t.Fatal(err)
		}
	}
	if got, _ := f.goals.FindGoal(g.ID); got.SpentUSD != 2.5 {
		t.Fatalf("el gasto suma: %v", got.SpentUSD)
	}
	if _, err := f.goals.AddEntry(context.Background(), anaInPerson, g, domain.AddGoalEntryRequest{
		Kind: domain.GoalEntryNote, ItemID: "it-ajena"}); !errors.Is(err, ErrPieceNotInGoal) {
		t.Fatalf("una tarea que no es de la meta: %v", err)
	}
	d, err := f.goals.Detail(g)
	if err != nil {
		t.Fatal(err)
	}
	if len(d.Pieces) != 1 || d.Pieces[0].SpentUSD != 2.5 || d.Ref != "cac-g1" {
		t.Fatalf("el detalle da el gasto por pieza y la ref: %+v", d)
	}
}

// ─── claim-next ───────────────────────────────────────────────────────────────

// Cada condición de la consulta de claim-next, una por una. En cada caso hay
// un señuelo con rango menor que la pieza buena y algo que lo descarta: si
// claim-next se lleva el señuelo, o se queda en él y no da nada, esa condición
// no está. Después ya no queda nada, y el motivo es el que toca.
//
// Roturas que atrapa (una por caso): quitar `g.status = 'active'`,
// `i.deleted_at IS NULL`, `i.archived_at IS NULL`, `i.status = 'pending'`,
// `i.autonomy IN (…)`, el NOT EXISTS de los bloqueos (o mirar cualquier
// bloqueo y no sólo los abiertos), el de los pedidos (o cualquier pedido), el
// alcance por meta o por espacio, o el orden por rango.
func TestClaimNextOnlyGivesWhatAnAgentMayTake(t *testing.T) {
	type spoil func(t *testing.T, f *goalFixture, decoy *domain.Item)
	byGoal := repository.ClaimScope{GoalID: "g-1"}
	bySpace := repository.ClaimScope{SpaceID: "space-1"}
	for _, c := range []struct {
		name   string
		scope  repository.ClaimScope
		spoil  spoil
		reason domain.NothingReadyReason
	}{
		{"el señuelo es de una meta que no está activa", bySpace, func(t *testing.T, f *goalFixture, d *domain.Item) {
			f.goal(t, "g-off", "space-1", domain.GoalSpecified)
			f.db.Exec(`UPDATE items SET goal_id = 'g-off' WHERE id = ?`, d.ID)
		}, domain.NothingAllTaken},
		{"el señuelo está borrado", byGoal, func(t *testing.T, f *goalFixture, d *domain.Item) {
			f.db.Exec(`UPDATE items SET deleted_at = now() WHERE id = ?`, d.ID)
		}, domain.NothingAllTaken},
		{"el señuelo está archivado", byGoal, func(t *testing.T, f *goalFixture, d *domain.Item) {
			f.db.Exec(`UPDATE items SET archived_at = now() WHERE id = ?`, d.ID)
		}, domain.NothingAllTaken},
		{"el señuelo ya está en curso (arrastrado, sin reclamo)", byGoal, func(t *testing.T, f *goalFixture, d *domain.Item) {
			f.db.Exec(`UPDATE items SET status = 'in_progress' WHERE id = ?`, d.ID)
		}, domain.NothingAllTaken},
		{"el señuelo está hecho", byGoal, func(t *testing.T, f *goalFixture, d *domain.Item) {
			f.db.Exec(`UPDATE items SET status = 'resolved' WHERE id = ?`, d.ID)
		}, domain.NothingAllTaken},
		{"el señuelo es manual", byGoal, func(t *testing.T, f *goalFixture, d *domain.Item) {
			f.db.Exec(`UPDATE items SET autonomy = 'manual' WHERE id = ?`, d.ID)
		}, domain.NothingAllManual},
		{"el señuelo espera a una tarea abierta", byGoal, func(t *testing.T, f *goalFixture, d *domain.Item) {
			if err := f.tasks.repo.SetBlockers(d.ID, []string{"it-ajena"}); err != nil {
				t.Fatal(err)
			}
		}, domain.NothingAllWaiting},
		{"el señuelo tiene un pedido abierto", byGoal, func(t *testing.T, f *goalFixture, d *domain.Item) {
			q := &domain.Request{Code: "req-aaaaaa", OrgID: "org-1", TaskID: d.ID, Kind: "decide", Summary: "¿B1?",
				Body: []byte("{}"), RequestedOfID: "u-bea", RequestedByID: "u-ana", Status: domain.RequestOpen}
			if err := f.db.Create(q).Error; err != nil {
				t.Fatal(err)
			}
		}, domain.NothingAllWaiting},
		{"el señuelo es de otra meta (por meta)", byGoal, func(t *testing.T, f *goalFixture, d *domain.Item) {
			f.goal(t, "g-other", "space-1", domain.GoalActive)
			f.db.Exec(`UPDATE items SET goal_id = 'g-other' WHERE id = ?`, d.ID)
		}, domain.NothingAllTaken},
		{"el señuelo es de otro espacio (por espacio)", bySpace, func(t *testing.T, f *goalFixture, d *domain.Item) {
			sp := &domain.TaskSpace{OrgID: "org-1", Name: "Otro", Rank: "0.7", Key: "otro"}
			sp.ID = "space-2"
			if err := f.db.Create(sp).Error; err != nil {
				t.Fatal(err)
			}
			f.goal(t, "g-far", "space-2", domain.GoalActive)
			f.db.Exec(`UPDATE items SET goal_id = 'g-far', space_id = 'space-2' WHERE id = ?`, d.ID)
		}, domain.NothingAllTaken},
	} {
		t.Run(c.name, func(t *testing.T) {
			f, cleanup := goalDB(t)
			defer cleanup()
			f.goal(t, "g-1", "space-1", domain.GoalActive)
			decoy := f.piece(t, "p-decoy", "g-1", "0.1", domain.AutonomyAuto, domain.ReportPending)
			f.piece(t, "p-good", "g-1", "0.9", domain.AutonomyAuto, domain.ReportPending)
			c.spoil(t, f, decoy)

			got, err := f.goals.ClaimNext(asAgent("s1"), "u-ana", c.scope)
			if err != nil {
				t.Fatalf("la buena estaba lista: %v", err)
			}
			if got.Task.Task.ID != "p-good" {
				t.Fatalf("se llevó %s y no la buena", got.Task.Task.ID)
			}
			_, err = f.goals.ClaimNext(asAgent("s2"), "u-ana", c.scope)
			if r := nothingReady(t, err); r != c.reason {
				t.Fatalf("el motivo: quería %s, fue %s", c.reason, r)
			}
		})
	}

	t.Run("lo que dejó de esperar se puede tomar", func(t *testing.T) {
		f, cleanup := goalDB(t)
		defer cleanup()
		f.goal(t, "g-1", "space-1", domain.GoalActive)
		blocked := f.piece(t, "p-blocked", "g-1", "0.1", domain.AutonomyAuto, domain.ReportPending)
		asked := f.piece(t, "p-asked", "g-1", "0.2", domain.AutonomyAuto, domain.ReportPending)
		if err := f.tasks.repo.SetBlockers(blocked.ID, []string{"it-cerrada"}); err != nil {
			t.Fatal(err)
		}
		q := &domain.Request{Code: "req-bbbbbb", OrgID: "org-1", TaskID: asked.ID, Kind: "decide", Summary: "¿Ya?",
			Body: []byte("{}"), RequestedOfID: "u-bea", RequestedByID: "u-ana", Status: domain.RequestAnswered}
		if err := f.db.Create(q).Error; err != nil {
			t.Fatal(err)
		}
		for _, want := range []string{"p-blocked", "p-asked"} {
			got, err := f.goals.ClaimNext(asAgent("s-"+want), "u-ana", byGoal)
			if err != nil || got.Task.Task.ID != want {
				t.Fatalf("quería %s, por rango: %+v %v", want, got, err)
			}
		}
	})
}

// Sin meta activa, el motivo lo dice; y la pieza reclamada es de la sesión,
// con plazo, en curso y con su responsable.
func TestClaimNextClaimsForTheSession(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	if r := nothingReady(t, func() error {
		_, err := f.goals.ClaimNext(asAgent("s1"), "u-ana", repository.ClaimScope{SpaceID: "space-1"})
		return err
	}()); r != domain.NothingNoActiveGoal {
		t.Fatalf("sin meta activa: %s", r)
	}
	f.goal(t, "g-1", "space-1", domain.GoalActive)
	f.piece(t, "p-1", "g-1", "0.5", domain.AutonomyApprove, domain.ReportPending)
	got, err := f.goals.ClaimNext(asAgent("s1"), "u-ana", repository.ClaimScope{SpaceID: "space-1"})
	if err != nil {
		t.Fatal(err)
	}
	d := got.Task
	if got.GoalID != "g-1" || d.Task.Status != domain.ReportInProgress {
		t.Fatalf("reclamada y en curso: %+v", d.Task.Status)
	}
	if d.Claim == nil || d.Claim.Session != "s1" || d.Claim.LeaseUntil == nil {
		t.Fatalf("el reclamo es de la sesión, con plazo: %+v", d.Claim)
	}
	if len(d.Assignees) != 1 || d.Assignees[0].ID != "u-ana" {
		t.Fatalf("quien la toma queda de responsable: %+v", d.Assignees)
	}
	if err := f.tasks.ClaimTask(asAgent("s2"), "p-1", "u-ana", ""); !errors.Is(err, ErrTaskClaimedByOther) {
		t.Fatalf("otra sesión de la misma persona no se la quita: %v", err)
	}
	if r := nothingReady(t, func() error {
		_, err := f.goals.ClaimNext(asAgent("s2"), "u-ana", repository.ClaimScope{GoalID: "g-1"})
		return err
	}()); r != domain.NothingAllTaken {
		t.Fatalf("todo tomado: %s", r)
	}
}

// Dos agentes piden a la vez y se llevan dos piezas distintas, sin esperarse.
// Una `Gate` retiene al primero con su pieza ya reclamada y bloqueada, antes
// del commit; el segundo tiene que contestar sin esperar ese candado (se mira
// en pg_stat_activity, sin cronometrar). Roturas que atrapa: quitar `SKIP
// LOCKED` (el segundo espera), quitar `FOR UPDATE` (el segundo elige la misma
// y su UPDATE espera), o quitar `OF i` (se bloquea la meta y el segundo no ve
// ninguna pieza).
func TestClaimNextGivesEachPieceOnce(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	f.goal(t, "g-1", "space-1", domain.GoalActive)
	f.piece(t, "p-1", "g-1", "0.3", domain.AutonomyAuto, domain.ReportPending)
	f.piece(t, "p-2", "g-1", "0.6", domain.AutonomyAuto, domain.ReportPending)
	scope := repository.ClaimScope{GoalID: "g-1"}

	// Sólo el primero se queda en la puerta. Con un sync.Once el segundo, que
	// también llega al gancho con su pieza, esperaría dentro de Do al primero.
	arrived, gate := make(chan struct{}), make(chan struct{})
	var held atomic.Bool
	f.tasks.repo.SetClaimHook(func(string) {
		if held.CompareAndSwap(false, true) {
			close(arrived)
			<-gate
		}
	})
	defer f.tasks.repo.SetClaimHook(nil)

	type result struct {
		got *domain.ClaimNextResponse
		err error
	}
	first := make(chan result, 1)
	go func() {
		got, err := f.goals.ClaimNext(asAgent("s1"), "u-ana", scope)
		first <- result{got, err}
	}()
	<-arrived

	second := make(chan result, 1)
	go func() {
		got, err := f.goals.ClaimNext(asAgent("s2"), "u-ana", scope)
		second <- result{got, err}
	}()
	var other result
	for done := false; !done; {
		select {
		case other = <-second:
			done = true
			continue
		default:
		}
		var waiting int64
		if err := f.db.Raw(`SELECT COUNT(*) FROM pg_stat_activity
			WHERE datname = current_database() AND wait_event_type = 'Lock'`).Scan(&waiting).Error; err != nil {
			close(gate)
			t.Fatal(err)
		}
		if waiting > 0 {
			close(gate)
			<-second
			t.Fatal("el segundo se quedó esperando la pieza que tiene el primero: tenía que saltársela")
		}
		time.Sleep(5 * time.Millisecond) // sondeo de una condición, no un plazo
	}
	close(gate)
	mine := <-first
	if mine.err != nil || other.err != nil {
		t.Fatalf("los dos tenían una pieza: %v / %v", mine.err, other.err)
	}
	a, b := mine.got.Task.Task.ID, other.got.Task.Task.ID
	if a != "p-1" || b != "p-2" {
		t.Fatalf("el primero la primera por rango y el segundo la otra: %s %s", a, b)
	}
	for id, session := range map[string]string{a: "s1", b: "s2"} {
		d, err := f.tasks.Detail(id)
		if err != nil {
			t.Fatal(err)
		}
		if d.Claim == nil || d.Claim.Session != session {
			t.Fatalf("%s es de %s: %+v", id, session, d.Claim)
		}
	}
	_, err := f.goals.ClaimNext(asAgent("s3"), "u-ana", scope)
	if r := nothingReady(t, err); r != domain.NothingAllTaken {
		t.Fatal(fmt.Sprint("todo tomado: ", r))
	}
}
