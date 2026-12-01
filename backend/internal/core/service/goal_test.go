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
// un agente puede tomar solo» es un filtro. Roturas que atrapa: crear con
// otra autonomía por omisión (se lee la tarea recién creada, sin tocarla), no
// guardar la pedida al crear o al editar, o ignorar el filtro.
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
	if d, err := f.tasks.Detail(plain.ID); err != nil || d.Task.Autonomy != domain.AutonomyManual {
		t.Fatalf("recién creada sin decir nada es manual: %v %+v", err, d)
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
	res, err := f.goals.AddPieces(context.Background(), anaInPerson, g, domain.AddPiecesRequest{
		ListID: "list-1",
		Pieces: []domain.NewPiece{
			{Title: "Uno", Touches: []string{"./backend/internal/core/"}, Autonomy: domain.AutonomyAuto},
			{Title: "Dos", Touches: []string{"backend/internal/core/domain"}, After: []int{0}},
		},
	})
	if err != nil {
		t.Fatal(err)
	}
	out := res.Pieces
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
			BlockedBy: []string{first.Pieces[0].Ref}}},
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

// ─── Revisión de la fase 1 ────────────────────────────────────────────────────

var (
	anaSuperToken = &domain.ClaimsJWT{UserID: "u-ana", ViaToken: true, Superadmin: true}
	beaInPerson   = &domain.ClaimsJWT{UserID: "u-bea"}
	beaSuperadmin = &domain.ClaimsJWT{UserID: "u-bea", Superadmin: true}
)

// Pasarle la meta a otra persona es del dueño en persona, como activarla. Ni
// su token (aunque sea de superadmin) ni otra persona en persona. Rotura que
// atrapa: que Update sólo pida al dueño en persona para el presupuesto y deje
// cambiar el dueño a cualquiera.
func TestOnlyTheOwnerInPersonHandsTheGoalOver(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalSpecified)
	bea := "u-bea"
	for name, c := range map[string]*domain.ClaimsJWT{
		"el token de la dueña": anaToken, "el token de superadmin de la dueña": anaSuperToken,
		"otra persona en persona": beaInPerson, "un superadmin en persona que no es la dueña": beaSuperadmin,
	} {
		if err := f.goals.Update(asAgent("s1"), c, g, domain.UpdateGoalRequest{OwnerUserID: &bea}); !errors.Is(err, domain.ErrGoalOwnerInPerson) {
			t.Fatalf("%s se quedó la meta: %v", name, err)
		}
		if got, _ := f.goals.FindGoal(g.ID); got.OwnerUserID != "u-ana" {
			t.Fatalf("%s cambió el dueño: %s", name, got.OwnerUserID)
		}
	}
	if err := f.goals.Update(context.Background(), anaInPerson, g, domain.UpdateGoalRequest{OwnerUserID: &bea}); err != nil {
		t.Fatalf("la dueña en persona se la pasa a Bea: %v", err)
	}
	if got, _ := f.goals.FindGoal(g.ID); got.OwnerUserID != "u-bea" {
		t.Fatalf("ahora es de Bea: %s", got.OwnerUserID)
	}
}

// otherOrg: una segunda organización con su espacio y su lista.
func (f *goalFixture) otherOrg(t *testing.T) {
	t.Helper()
	org := &domain.Organization{Name: "Dos", Slug: "dos"}
	org.ID = "org-2"
	sp := &domain.TaskSpace{OrgID: "org-2", Name: "Otro", Rank: "0.5", Key: "otro"}
	sp.ID = "space-2"
	li := &domain.TaskList{SpaceID: "space-2", Name: "Lista de otros", Rank: "0.5"}
	li.ID = "list-2"
	for _, m := range []any{org, sp, li} {
		if err := f.db.Create(m).Error; err != nil {
			t.Fatal(err)
		}
	}
}

// Las piezas de una meta se quedan en su organización: ni en una lista de
// otra (la del lote o la de una pieza) ni con un revisor de fuera. Y un lote
// rechazado no deja nada. Roturas que atrapa: no comparar la organización de
// la lista con la de la meta, o aceptar un revisor que no es miembro.
func TestAGoalStaysInsideItsOrganization(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	f.otherOrg(t)
	g := f.goal(t, "g-1", "space-1", domain.GoalSpecified)
	for name, req := range map[string]domain.AddPiecesRequest{
		"la lista del lote": {ListID: "list-2", Pieces: []domain.NewPiece{{Title: "Fuera", Touches: []string{"a"}}}},
		"la lista de una pieza": {ListID: "list-1", Pieces: []domain.NewPiece{
			{Title: "Dentro", Touches: []string{"a"}}, {Title: "Fuera", Touches: []string{"b"}, ListID: "list-2"}}},
	} {
		if _, err := f.goals.AddPieces(context.Background(), anaInPerson, g, req); !errors.Is(err, ErrGoalListOtherOrg) {
			t.Fatalf("%s es de otra organización y entró: %v", name, err)
		}
	}
	if _, err := f.goals.AddPieces(context.Background(), anaInPerson, g, domain.AddPiecesRequest{
		ListID: "list-1", Pieces: []domain.NewPiece{{Title: "Con revisor", Touches: []string{"a"}, ReviewerUserID: "u-zoe"}},
	}); !errors.Is(err, ErrGoalPersonNotMember) {
		t.Fatalf("un revisor que no es de la organización: %v", err)
	}
	var n int64
	f.db.Model(&domain.Item{}).Where("goal_id = ? OR list_id = 'list-2'", g.ID).Count(&n)
	if n != 0 {
		t.Fatalf("un lote rechazado no deja piezas: %d", n)
	}
}

// Una meta hecha o abandonada no se parte más. Rotura que atrapa: quitar esa
// guarda de AddPieces.
func TestAClosedGoalTakesNoPieces(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	for _, st := range []domain.GoalStatus{domain.GoalDone, domain.GoalAbandoned} {
		g := f.goal(t, "g-"+string(st), "space-1", st)
		if _, err := f.goals.AddPieces(context.Background(), anaInPerson, g, domain.AddPiecesRequest{
			ListID: "list-1", Pieces: []domain.NewPiece{{Title: "Tarde", Touches: []string{"a"}}},
		}); !errors.Is(err, ErrGoalClosed) {
			t.Fatalf("una meta %s aceptó una pieza: %v", st, err)
		}
	}
	var n int64
	f.db.Model(&domain.Item{}).Where("goal_id IS NOT NULL").Count(&n)
	if n != 0 {
		t.Fatalf("no quedó ninguna: %d", n)
	}
}

// Las piezas de un lote y sus bloqueos se escriben juntos. Con el lote
// retenido antes del commit, otra conexión no ve ninguna pieza que tomar
// (antes, cada pieza se guardaba por su lado y los bloqueos después: en medio,
// `Dos after Uno` estaba pendiente, `auto` y sin esperar a nadie). Al
// terminar, claim-next da Uno y no Dos. Y si el lote falla a mitad, no queda
// nada: ni piezas, ni bloqueos, ni la línea del registro. Roturas que atrapa:
// guardar las piezas o los bloqueos fuera de la transacción del lote.
func TestABatchIsWrittenWholeWithItsBlockers(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalActive)
	scope := repository.ClaimScope{GoalID: g.ID}
	req := domain.AddPiecesRequest{ListID: "list-1", Pieces: []domain.NewPiece{
		{Title: "Uno", Touches: []string{"backend"}, Autonomy: domain.AutonomyAuto},
		{Title: "Dos", Touches: []string{"backend/internal"}, Autonomy: domain.AutonomyAuto, After: []int{0},
			BlockedBy: []string{"it-ajena"}},
	}}
	count := func() (pieces, blocks, splits int64) {
		f.db.Model(&domain.Item{}).Where("goal_id = ?", g.ID).Count(&pieces)
		f.db.Model(&domain.ItemBlock{}).Count(&blocks)
		f.db.Model(&domain.GoalEntry{}).Where("goal_id = ? AND kind = ?", g.ID, domain.GoalEntrySplit).Count(&splits)
		return
	}

	f.goals.goals.SetPiecesHook(func() error { return errors.New("a mitad") })
	if _, err := f.goals.AddPieces(context.Background(), anaInPerson, g, req); err == nil {
		t.Fatal("el lote tenía que fallar")
	}
	if p, b, e := count(); p != 0 || b != 0 || e != 0 {
		t.Fatalf("un lote que falla a mitad no deja nada: %d piezas, %d bloqueos, %d líneas", p, b, e)
	}

	var during error
	f.goals.goals.SetPiecesHook(func() error {
		_, during = f.goals.ClaimNext(asAgent("s2"), "u-bea", scope)
		return nil
	})
	defer f.goals.goals.SetPiecesHook(nil)
	if _, err := f.goals.AddPieces(context.Background(), anaInPerson, g, req); err != nil {
		t.Fatal(err)
	}
	if r := nothingReady(t, during); r != domain.NothingNoPieces {
		t.Fatalf("con el lote sin commit, otra conexión no ve ninguna pieza: %s", r)
	}
	if p, b, e := count(); p != 2 || b != 2 || e != 1 {
		t.Fatalf("el lote entero: %d piezas, %d bloqueos, %d líneas", p, b, e)
	}
	got, err := f.goals.ClaimNext(asAgent("s2"), "u-bea", scope)
	if err != nil || got.Task.Task.Title != "Uno" {
		t.Fatalf("la primera es Uno: %v %+v", err, got)
	}
	if _, err := f.goals.ClaimNext(asAgent("s3"), "u-bea", scope); err == nil {
		t.Fatal("Dos espera a Uno y no se da")
	}
}

// La pieza de integración (command-and-control-621, fase 6) toca la unión de
// las rutas de todas y espera a todas: aunque se solape con cada una, el lote
// se acepta, y claim-next da las otras y no ella mientras alguna siga abierta.
// Roturas que atrapa: que `after` no cubra a todas (queda una sin bloqueo
// y el lote se rechaza por solape, o ella sale antes de tiempo).
func TestTheIntegrationPieceWaitsForEveryPiece(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalActive)
	scope := repository.ClaimScope{GoalID: g.ID}
	req := domain.AddPiecesRequest{ListID: "list-1", Pieces: []domain.NewPiece{
		{Title: "Uno", Touches: []string{"backend"}, Autonomy: domain.AutonomyAuto},
		{Title: "Dos", Touches: []string{"app"}, Autonomy: domain.AutonomyAuto},
		{Title: "Integrar", Touches: []string{"backend", "app"}, Autonomy: domain.AutonomyAuto, After: []int{0, 1}},
	}}
	if _, err := f.goals.AddPieces(context.Background(), anaInPerson, g, req); err != nil {
		t.Fatal(err)
	}
	var blocks int64
	f.db.Model(&domain.ItemBlock{}).Count(&blocks)
	if blocks != 2 {
		t.Fatalf("Integrar espera a las dos: %d bloqueos", blocks)
	}
	for _, session := range []string{"s1", "s2"} {
		got, err := f.goals.ClaimNext(asAgent(session), "u-bea", scope)
		if err != nil || got.Task.Task.Title == "Integrar" {
			t.Fatalf("antes de las otras no se da Integrar: %v %+v", err, got)
		}
	}
	if got, err := f.goals.ClaimNext(asAgent("s3"), "u-bea", scope); err == nil && got != nil && got.Task != nil {
		t.Fatalf("con Uno y Dos abiertas Integrar espera: %+v", got)
	}
}

// inCtx: la petición como la deja el middleware, con los claims de quien
// llama, que es de donde UpdateTask saca si es una persona en persona.
func inCtx(c *domain.ClaimsJWT) context.Context {
	return context.WithValue(asAgent("s1"), repository.UserContextKey, c)
}

// La autonomía de una pieza de meta sólo la sube una persona en persona
// (decisión de la 606). Con un token, partir crea `manual` aunque pida otra
// cosa y lo dice; editar para subirla se niega; bajarla a `manual` se puede
// siempre. Una tarea suelta, por ahora, no cambia. Roturas que atrapa: que
// partir con un token respete la autonomía pedida, que la respuesta no diga
// cuáles bajó, que UpdateTask deje subirla a un token (o mire `Superadmin` en
// vez de `ViaToken`), que no deje bajarla, o que la regla alcance a una tarea
// suelta.
func TestOnlyAPersonInPersonRaisesAPiece(t *testing.T) {
	f, cleanup := goalDB(t)
	defer cleanup()
	g := f.goal(t, "g-1", "space-1", domain.GoalActive)
	batch := func(title string) domain.AddPiecesRequest {
		return domain.AddPiecesRequest{ListID: "list-1", Pieces: []domain.NewPiece{
			{Title: title + " auto", Touches: []string{title + "/a"}, Autonomy: domain.AutonomyAuto},
			{Title: title + " approve", Touches: []string{title + "/b"}, Autonomy: domain.AutonomyApprove},
			{Title: title + " manual", Touches: []string{title + "/c"}},
		}}
	}
	for name, c := range map[string]*domain.ClaimsJWT{"token": anaToken, "superadmin": anaSuperToken} {
		res, err := f.goals.AddPieces(asAgent("s1"), c, g, batch(name))
		if err != nil {
			t.Fatal(err)
		}
		for _, p := range res.Pieces {
			if p.Task.Autonomy != domain.AutonomyManual {
				t.Fatalf("con %s una pieza nace manual: %s es %s", name, p.Task.Title, p.Task.Autonomy)
			}
		}
		if fmt.Sprint(res.AutonomyLowered) != "[0 1]" {
			t.Fatalf("con %s la respuesta dice cuáles bajó: %v", name, res.AutonomyLowered)
		}
	}
	res, err := f.goals.AddPieces(context.Background(), anaInPerson, g, batch("persona"))
	if err != nil {
		t.Fatal(err)
	}
	if res.Pieces[0].Task.Autonomy != domain.AutonomyAuto || res.Pieces[1].Task.Autonomy != domain.AutonomyApprove ||
		len(res.AutonomyLowered) != 0 {
		t.Fatalf("en persona se queda lo pedido: %s %s %v", res.Pieces[0].Task.Autonomy, res.Pieces[1].Task.Autonomy, res.AutonomyLowered)
	}

	piece := res.Pieces[2].Task.ID
	auto, manual := domain.AutonomyAuto, domain.AutonomyManual
	autonomyOf := func(id string) domain.TaskAutonomy {
		d, err := f.tasks.Detail(id)
		if err != nil {
			t.Fatal(err)
		}
		return d.Task.Autonomy
	}
	for name, c := range map[string]*domain.ClaimsJWT{"token": anaToken, "superadmin": anaSuperToken} {
		if err := f.tasks.UpdateTask(inCtx(c), piece, "u-ana", domain.UpdateTaskRequest{Autonomy: &auto}); !errors.Is(err, domain.ErrAutonomyInPerson) {
			t.Fatalf("con %s se subió una pieza: %v", name, err)
		}
	}
	if err := f.tasks.UpdateTask(context.Background(), piece, "u-ana", domain.UpdateTaskRequest{Autonomy: &auto}); !errors.Is(err, domain.ErrAutonomyInPerson) {
		t.Fatalf("sin nadie que la pida no se sube: %v", err)
	}
	if a := autonomyOf(piece); a != domain.AutonomyManual {
		t.Fatalf("sigue manual: %s", a)
	}
	if err := f.tasks.UpdateTask(inCtx(beaInPerson), piece, "u-bea", domain.UpdateTaskRequest{Autonomy: &auto}); err != nil {
		t.Fatalf("una persona en persona la sube: %v", err)
	}
	if err := f.tasks.UpdateTask(inCtx(anaToken), piece, "u-ana", domain.UpdateTaskRequest{Autonomy: &manual}); err != nil {
		t.Fatalf("bajarla a manual se puede con un token: %v", err)
	}
	if a := autonomyOf(piece); a != domain.AutonomyManual {
		t.Fatalf("bajada: %s", a)
	}
	if err := f.tasks.UpdateTask(inCtx(anaToken), "it-ajena", "u-ana", domain.UpdateTaskRequest{Autonomy: &auto}); err != nil {
		t.Fatalf("una tarea suelta todavía no tiene la regla: %v", err)
	}
}
