package service

import (
	"context"
	"errors"
	"sync"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// Fuera de en curso no hay reclamo, por cualquiera de las dos puertas que
// cambian un estado: el tablero (TaskService.MoveTask) y la pantalla de
// reportes (ReportService.Update, que guarda la fila entera con `Save`). Si el
// reclamo sobrevive, reabrir la tarea antes de que venza lo revive: el detalle
// vuelve a decir que la tiene la sesión que ya la cerró, y otra sesión recibe
// 409 por una tarea libre.
//
// Roturas que atrapa: quitar el borrado de repository.MoveTask, o el de
// ReportService.Update.
func TestLeavingInProgressDropsTheClaimThroughBothDoors(t *testing.T) {
	for _, door := range []struct {
		name  string
		leave func(svc *TaskService, reports *ReportService, to domain.ReportStatus) error
	}{
		{"el tablero", func(svc *TaskService, _ *ReportService, to domain.ReportStatus) error {
			return svc.MoveTask(context.Background(), "it-creada", "u-bea",
				domain.MoveTaskRequest{StatusID: domain.SyntheticStatusID("list-1", to)})
		}},
		{"la pantalla de reportes", func(_ *TaskService, reports *ReportService, to domain.ReportStatus) error {
			_, err := reports.Update(context.Background(), "team", "u-bea", "it-creada",
				domain.UpdateReportRequest{Status: &to})
			// La respuesta de esta puerta es el detalle del reporte, que pide un
			// proyecto de cliente; una tarea interna no lo tiene. El cambio ya
			// está guardado, y la prueba comprueba el estado en la base.
			if errors.Is(err, repository.ErrReportNotFound) {
				return nil
			}
			return err
		}},
	} {
		for _, to := range []domain.ReportStatus{domain.ReportResolved, domain.ReportClosed} {
			t.Run(door.name+" → "+string(to), func(t *testing.T) {
				db, cleanup := myWorkDB(t)
				defer cleanup()
				svc := myWorkSvc(db)
				reports := reportSvcRuta(db)
				claimUsers(t, svc)

				if err := svc.ClaimTask(asSession("s1"), "it-creada", "u-ana", ""); err != nil {
					t.Fatal(err)
				}
				if err := door.leave(svc, reports, to); err != nil {
					t.Fatal(err)
				}
				if got := statusOf(t, db, "it-creada"); got != to {
					t.Fatalf("no salió de en curso: %s", got)
				}
				// Bea la reabre en el tablero, mucho antes de que venzan las 2 h.
				if err := svc.MoveTask(context.Background(), "it-creada", "u-bea",
					domain.MoveTaskRequest{StatusID: "list-1/in_progress"}); err != nil {
					t.Fatal(err)
				}
				d, err := svc.Detail("it-creada")
				if err != nil {
					t.Fatal(err)
				}
				if d.Claim != nil {
					t.Fatalf("reabierta, nadie la ha reclamado y el detalle dice que la tiene %+v", d.Claim)
				}
				if err := svc.ClaimTask(asSession("s2"), "it-creada", "u-ana", ""); err != nil {
					t.Fatalf("s1 ya la soltó al cerrarla; otra sesión la toma: %v", err)
				}
			})
		}
	}
}

// Dos UPDATE a la vez sobre la fila de una tarea en curso sin responsables ni
// reclamo (alguien la arrastró a en curso sin asignarla). Ahí `status = @from`
// no decide nada: los dos leyeron en curso y sigue en curso. Lo único que ve
// al que acaba de ganar es `claim_user_id` en la propia fila, porque Postgres
// vuelve a evaluar el WHERE del segundo sobre la fila nueva, pero la
// subconsulta de responsables la mira con la foto de antes de esperar.
//
// El primero se retiene después de su UPDATE y antes del commit, con la fila
// bloqueada; el segundo espera el candado, y se sabe que espera preguntándole
// a Postgres, sin reloj.
//
// Rotura que atrapa: decidir «nadie la tiene» sólo con la subconsulta
// (`OR (NOT EXISTS (…))` en vez de `OR (claim_user_id IS NULL AND NOT EXISTS (…))`):
// ganan los dos y quedan dos responsables.
func TestTwoClaimsOnTheSameRowAtOnceHaveOneWinner(t *testing.T) {
	db, cleanup := myWorkDB(t)
	defer cleanup()
	svc := myWorkSvc(db)
	claimUsers(t, svc)
	it := &domain.Item{OrgID: "org-1", ListID: "list-1", Title: "Arrastrada sin dueño", Status: domain.ReportInProgress}
	it.ID = "it-suelta"
	if err := db.Create(it).Error; err != nil {
		t.Fatal(err)
	}

	arrived, gate := make(chan struct{}), make(chan struct{})
	var once sync.Once
	svc.repo.SetClaimHook(func(string) {
		once.Do(func() {
			close(arrived)
			<-gate
		})
	})
	defer svc.repo.SetClaimHook(nil)

	// Las dos desde la app, sin sesión: con un reclamo de sesión vivo la
	// primera condición ya rechaza al segundo y la carrera no se ve.
	firstErr := make(chan error, 1)
	go func() { firstErr <- svc.ClaimTask(context.Background(), "it-suelta", "u-ana", "") }()
	<-arrived

	secondErr := make(chan error, 1)
	go func() { secondErr <- svc.ClaimTask(context.Background(), "it-suelta", "u-bea", "") }()
	for waiting := int64(0); waiting == 0; {
		select {
		case err := <-secondErr:
			close(gate)
			t.Fatalf("el segundo tenía que esperar el candado de la fila y contestó antes: %v", err)
		default:
		}
		if err := db.Raw(`SELECT COUNT(*) FROM pg_stat_activity
			WHERE datname = current_database() AND wait_event_type = 'Lock'`).Scan(&waiting).Error; err != nil {
			close(gate)
			t.Fatal(err)
		}
		if waiting == 0 {
			time.Sleep(5 * time.Millisecond) // sondeo de una condición, no un plazo
		}
	}
	close(gate)

	if err := <-firstErr; err != nil {
		t.Fatalf("el primero, que tenía la fila, gana: %v", err)
	}
	if err := <-secondErr; !errors.Is(err, ErrTaskClaimedByOther) {
		t.Fatalf("el segundo esperó al primero y ya no estaba libre: %v", err)
	}
	d, err := svc.Detail("it-suelta")
	if err != nil {
		t.Fatal(err)
	}
	if len(d.Assignees) != 1 || d.Assignees[0].ID != "u-ana" {
		t.Fatalf("un solo responsable, el que ganó: %+v", d.Assignees)
	}
	if d.Claim == nil || d.Claim.UserID != "u-ana" {
		t.Fatalf("el reclamo es del que ganó: %+v", d.Claim)
	}
}

// La sesión es declarada: otra persona cuyo agente diga el mismo id de sesión
// no alarga un reclamo ajeno al escribir en la tarea.
//
// Rotura que atrapa: renovar mirando sólo `claim_session` y no también
// `claim_user_id`.
func TestAnotherPersonWithTheSameSessionIDDoesNotRenewTheLease(t *testing.T) {
	db, cleanup := myWorkDB(t)
	defer cleanup()
	clk := &claimClock{t: time.Date(2026, 11, 30, 9, 0, 0, 0, time.UTC)}
	svc := myWorkSvc(db).WithClock(clk.now)
	claimUsers(t, svc)
	t0 := clk.now()

	if err := svc.ClaimTask(asSession("s1"), "it-creada", "u-ana", ""); err != nil {
		t.Fatal(err)
	}
	clk.set(t0.Add(90 * time.Minute))
	if _, err := svc.AddComment(asSession("s1"), "it-creada", "u-bea", "¿la sigues?", ""); err != nil {
		t.Fatal(err)
	}
	clk.set(t0.Add(domain.ClaimLease + time.Minute))
	if err := svc.ClaimTask(asSession("s2"), "it-creada", "u-ana", ""); err != nil {
		t.Fatalf("el plazo de s1 venció a su hora; lo que escribió Bea con el mismo id no lo alargó: %v", err)
	}
}
