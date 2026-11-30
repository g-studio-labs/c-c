package service

import (
	"context"
	"errors"
	"sync"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// El reclamo es de la sesión, atómico y con plazo (command-and-control-606).
// Hasta entonces dos sesiones de la misma persona ganaban las dos, dos
// reclamos a la vez de una tarea libre también, y el de una sesión muerta no
// caducaba nunca.

func asSession(session string) context.Context {
	return domain.WithAgent(context.Background(), &domain.AgentStamp{Role: "builder", Model: "opus", Session: session})
}

// claimClock: un reloj que la prueba adelanta a mano.
type claimClock struct {
	mu sync.Mutex
	t  time.Time
}

func (c *claimClock) now() time.Time {
	c.mu.Lock()
	defer c.mu.Unlock()
	return c.t
}

func (c *claimClock) set(t time.Time) {
	c.mu.Lock()
	c.t = t
	c.mu.Unlock()
}

func claimUsers(t *testing.T, svc *TaskService) {
	t.Helper()
	for _, u := range []struct{ id, name string }{{"u-ana", "ana"}, {"u-bea", "bea"}} {
		user := &domain.User{Username: u.name}
		user.ID = u.id
		if err := svc.repo.DB().Create(user).Error; err != nil {
			t.Fatal(err)
		}
	}
}

func holderOf(t *testing.T, err error) *domain.TaskClaim {
	t.Helper()
	var who *ClaimedByOtherError
	if !errors.As(err, &who) {
		t.Fatalf("quería un ClaimedByOtherError con quién la tiene, y fue %v", err)
	}
	return who.Holder
}

// Roturas que atrapa: comparar el reclamo por persona en vez de por sesión
// (la segunda sesión de Ana pasa); que la app de Ana le quite el reclamo a su
// sesión; o que el rechazo no diga quién y qué sesión la tienen.
func TestTwoSessionsOfOnePersonCannotBothClaim(t *testing.T) {
	db, cleanup := myWorkDB(t)
	defer cleanup()
	svc := myWorkSvc(db)
	claimUsers(t, svc)

	if err := svc.ClaimTask(asSession("s1"), "it-creada", "u-ana", ""); err != nil {
		t.Fatal(err)
	}
	err := svc.ClaimTask(asSession("s2"), "it-creada", "u-ana", "")
	if !errors.Is(err, ErrTaskClaimedByOther) {
		t.Fatalf("la segunda sesión de Ana reclamó lo que lleva la primera: %v", err)
	}
	if h := holderOf(t, err); h == nil || h.UserID != "u-ana" || h.Session != "s1" || h.Role != "builder" || h.Name == "" {
		t.Fatalf("el rechazo dice quién, qué sesión y qué rol: %+v", h)
	}
	if err := svc.ClaimTask(asSession("s1"), "it-creada", "u-ana", ""); err != nil {
		t.Fatalf("la sesión que la tiene puede volver a reclamarla: %v", err)
	}
	// Ana desde la app (sin sesión) pasa, como siempre, y no le quita el
	// reclamo a su sesión.
	if err := svc.ClaimTask(context.Background(), "it-creada", "u-ana", ""); err != nil {
		t.Fatalf("la persona sin sesión pasa por lo suyo: %v", err)
	}
	d, err := svc.Detail("it-creada")
	if err != nil {
		t.Fatal(err)
	}
	if d.Claim == nil || d.Claim.Session != "s1" || d.Claim.LeaseUntil == nil {
		t.Fatalf("el detalle dice quién la tiene y hasta cuándo: %+v", d.Claim)
	}
	if len(d.Assignees) != 1 {
		t.Fatalf("reclamar tres veces no repite responsable: %+v", d.Assignees)
	}
}

// Dos reclamos a la vez de una tarea libre: gana uno. Una `Gate` retiene al
// primero entre leer la tarea y reclamarla mientras el segundo reclama entero;
// sin reloj de pared. Roturas que atrapa: decidir con lo leído y escribir
// después sin condición (ganan los dos y quedan dos responsables).
func TestAClaimRaceHasOneWinner(t *testing.T) {
	for _, c := range []struct {
		name            string
		first, second   context.Context
		firstU, secondU string
	}{
		{"dos sesiones de la misma persona", asSession("s1"), asSession("s2"), "u-ana", "u-ana"},
		{"dos personas", context.Background(), context.Background(), "u-ana", "u-bea"},
	} {
		t.Run(c.name, func(t *testing.T) {
			db, cleanup := myWorkDB(t)
			defer cleanup()
			svc := myWorkSvc(db)
			claimUsers(t, svc)

			arrived, gate := make(chan struct{}), make(chan struct{})
			var once sync.Once
			svc.claimHook = func(string) {
				held := false
				once.Do(func() { held = true })
				if held {
					close(arrived)
					<-gate
				}
			}
			firstErr := make(chan error, 1)
			go func() { firstErr <- svc.ClaimTask(c.first, "it-ajena", c.firstU, "") }()
			<-arrived
			if err := svc.ClaimTask(c.second, "it-ajena", c.secondU, ""); err != nil {
				t.Fatalf("el segundo, que llegó entero, gana: %v", err)
			}
			close(gate)
			if err := <-firstErr; !errors.Is(err, ErrTaskClaimedByOther) {
				t.Fatalf("el primero leyó la tarea libre, pero ya no lo estaba: %v", err)
			}
			d, err := svc.Detail("it-ajena")
			if err != nil {
				t.Fatal(err)
			}
			if len(d.Assignees) != 1 || d.Assignees[0].ID != c.secondU {
				t.Fatalf("un solo responsable, el que ganó: %+v", d.Assignees)
			}
		})
	}
}

// Roturas que atrapa: ignorar el plazo (la sesión muerta la retiene para
// siempre), o que caduque antes de tiempo.
func TestAnExpiredClaimCanBeTaken(t *testing.T) {
	db, cleanup := myWorkDB(t)
	defer cleanup()
	clk := &claimClock{t: time.Date(2026, 11, 30, 9, 0, 0, 0, time.UTC)}
	svc := myWorkSvc(db).WithClock(clk.now)
	claimUsers(t, svc)
	t0 := clk.now()

	if err := svc.ClaimTask(asSession("s1"), "it-creada", "u-ana", ""); err != nil {
		t.Fatal(err)
	}
	clk.set(t0.Add(domain.ClaimLease - time.Minute))
	if err := svc.ClaimTask(asSession("s2"), "it-creada", "u-ana", ""); !errors.Is(err, ErrTaskClaimedByOther) {
		t.Fatalf("dentro del plazo sigue siendo de s1: %v", err)
	}
	clk.set(t0.Add(domain.ClaimLease + time.Minute))
	if d, _ := svc.Detail("it-creada"); d.Claim != nil {
		t.Fatalf("vencido, el detalle ya no dice que la tenga nadie: %+v", d.Claim)
	}
	if err := svc.ClaimTask(asSession("s2"), "it-creada", "u-ana", ""); err != nil {
		t.Fatalf("vencido el plazo, otra sesión la toma: %v", err)
	}
	if d, _ := svc.Detail("it-creada"); d.Claim == nil || d.Claim.Session != "s2" {
		t.Fatalf("ahora es de s2: %+v", d.Claim)
	}
	// Y vencido el de s2, la toma otra persona.
	clk.set(t0.Add(2*domain.ClaimLease + 2*time.Minute))
	if err := svc.ClaimTask(asSession("b1"), "it-creada", "u-bea", ""); err != nil {
		t.Fatalf("un reclamo vencido no es de nadie: %v", err)
	}
}

// Roturas que atrapa: no renovar el plazo al comentar, al editar o al mover;
// o renovar el de otra sesión cuando escribe una que no la tiene.
func TestWritingRenewsTheLease(t *testing.T) {
	db, cleanup := myWorkDB(t)
	defer cleanup()
	clk := &claimClock{t: time.Date(2026, 11, 30, 9, 0, 0, 0, time.UTC)}
	svc := myWorkSvc(db).WithClock(clk.now)
	claimUsers(t, svc)
	t0 := clk.now()
	at := func(d time.Duration) { clk.set(t0.Add(d)) }
	stillMine := func(when string) {
		t.Helper()
		if err := svc.ClaimTask(asSession("s2"), "it-creada", "u-ana", ""); !errors.Is(err, ErrTaskClaimedByOther) {
			t.Fatalf("%s: s1 escribió y su plazo se renovó, s2 no puede tomarla: %v", when, err)
		}
	}
	s1 := asSession("s1")

	if err := svc.ClaimTask(s1, "it-creada", "u-ana", ""); err != nil {
		t.Fatal(err)
	}
	at(90 * time.Minute)
	if _, err := svc.AddComment(s1, "it-creada", "u-ana", "medí", ""); err != nil {
		t.Fatal(err)
	}
	at(150 * time.Minute)
	stillMine("tras comentar")

	at(180 * time.Minute)
	if err := svc.UpdateTask(s1, "it-creada", "u-ana", domain.UpdateTaskRequest{Handoff: ptr("falta la prueba")}); err != nil {
		t.Fatal(err)
	}
	at(240 * time.Minute)
	stillMine("tras el handoff")

	at(270 * time.Minute)
	if err := svc.MoveTask(s1, "it-creada", "u-ana", domain.MoveTaskRequest{StatusID: "list-1/in_progress"}); err != nil {
		t.Fatal(err)
	}
	at(360 * time.Minute)
	stillMine("tras mover")

	// s2 escribe, pero no la tiene: el plazo de s1 sigue donde estaba (270 + 120).
	if _, err := svc.AddComment(asSession("s2"), "it-creada", "u-ana", "¿sigues?", ""); err != nil {
		t.Fatal(err)
	}
	at(391 * time.Minute)
	if err := svc.ClaimTask(asSession("s2"), "it-creada", "u-ana", ""); err != nil {
		t.Fatalf("lo que escribe otra sesión no renueva el reclamo de s1: %v", err)
	}
}

// Soltar: deja de ser de quien suelta y vuelve a pendiente si no queda nadie.
// Roturas que atrapa: que otra sesión pueda soltar lo que no tiene; que
// soltar deje la tarea en curso o con su responsable, y nadie más la pueda
// tomar.
func TestAReleasedTaskIsFreeAgain(t *testing.T) {
	db, cleanup := myWorkDB(t)
	defer cleanup()
	svc := myWorkSvc(db)
	claimUsers(t, svc)

	if err := svc.ClaimTask(asSession("s1"), "it-ajena", "u-ana", ""); err != nil {
		t.Fatal(err)
	}
	if err := svc.ReleaseTask(asSession("s2"), "it-ajena", "u-ana"); !errors.Is(err, ErrTaskClaimedByOther) {
		t.Fatalf("otra sesión soltó lo que no tiene: %v", err)
	}
	if err := svc.ReleaseTask(asSession("b1"), "it-ajena", "u-bea"); !errors.Is(err, ErrTaskClaimedByOther) {
		t.Fatalf("otra persona soltó lo que no tiene: %v", err)
	}
	if err := svc.ReleaseTask(asSession("s1"), "it-ajena", "u-ana"); err != nil {
		t.Fatal(err)
	}
	d, err := svc.Detail("it-ajena")
	if err != nil {
		t.Fatal(err)
	}
	if d.Task.Status != domain.ReportPending || len(d.Assignees) != 0 || d.Claim != nil {
		t.Fatalf("soltada vuelve a pendiente, sin responsable ni reclamo: %s %+v %+v", d.Task.Status, d.Assignees, d.Claim)
	}
	if err := svc.ClaimTask(asSession("b1"), "it-ajena", "u-bea", ""); err != nil {
		t.Fatalf("soltada, la toma otra: %v", err)
	}
}

// El reclamo decide sobre el estado que leyó: si mientras tanto otro cerró la
// ficha de un cliente (cerrado es terminal en su flujo), reclamar no la
// reabre. Rotura que atrapa: quitar `status = @from` del UPDATE, que deja
// pasar el reclamo sobre un estado que nadie comprobó.
func TestAClaimDoesNotReopenWhatWasClosedMeanwhile(t *testing.T) {
	db, cleanup := myWorkDB(t)
	defer cleanup()
	svc := myWorkSvc(db)
	claimUsers(t, svc)
	it := &domain.Item{OrgID: "org-1", ListID: "list-1", ProjectID: "p-1", Visibility: domain.VisibilityPublic,
		Title: "Del cliente", Status: domain.ReportPending}
	it.ID = "it-cliente"
	if err := db.Create(it).Error; err != nil {
		t.Fatal(err)
	}
	svc.claimHook = func(string) {
		svc.claimHook = nil
		if err := db.Model(&domain.Item{}).Where("id = ?", "it-cliente").Update("status", domain.ReportClosed).Error; err != nil {
			t.Error(err)
		}
	}
	if err := svc.ClaimTask(asSession("s1"), "it-cliente", "u-ana", ""); !errors.Is(err, ErrBadTransition) {
		t.Fatalf("cerrada mientras tanto, reclamarla no es legal en el flujo del cliente: %v", err)
	}
	var got domain.Item
	db.First(&got, "id = ?", "it-cliente")
	if got.Status != domain.ReportClosed {
		t.Fatalf("la ficha cerrada sigue cerrada: %s", got.Status)
	}
}
