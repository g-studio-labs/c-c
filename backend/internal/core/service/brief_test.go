package service

import (
	"encoding/json"
	"fmt"
	"strings"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"
)

// El brief de la mañana (command-and-control-601), contra Postgres de verdad:
// lo que se prueba es el índice único, el ON CONFLICT y qué consultas leen.
// Todo con datos inventados.

func briefDB(t *testing.T) *gorm.DB {
	t.Helper()
	if repository.GetEnv("DB_HOST", "") == "" {
		t.Skip("no database configured")
	}
	dsn := func(name string) string {
		return fmt.Sprintf("host=%s port=%s user=%s password=%s dbname=%s sslmode=%s",
			repository.GetEnv("DB_HOST", "localhost"), repository.GetEnv("DB_PORT", "5432"),
			repository.GetEnv("DB_USER", "postgres"), repository.GetEnv("DB_PASSWORD", ""),
			name, repository.GetEnv("DB_SSLMODE", "disable"))
	}
	admin, err := gorm.Open(postgres.Open(dsn(repository.GetEnv("DB_NAME", "cac"))), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatalf("DB_HOST is set but the database does not answer (a skipped test is not a green one): %v", err)
	}
	const name = "cac_test_brief"
	admin.Exec("DROP DATABASE IF EXISTS " + name)
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatalf("DB_HOST is set but a throwaway database cannot be created: %v", err)
	}
	db, err := gorm.Open(postgres.Open(dsn(name)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	if err := db.AutoMigrate(
		&domain.User{}, &domain.Organization{}, &domain.OrgMembership{}, &domain.ReportProject{},
		&domain.TaskSpace{}, &domain.TaskList{}, &domain.Item{}, &domain.ItemAssignee{}, &domain.ItemBlock{},
		&domain.ItemComment{}, &domain.Request{},
		&domain.BasecampProject{}, &domain.BasecampThread{}, &domain.BasecampLink{},
		&domain.WorkflowRun{}, &domain.TaskGitLink{},
		&domain.UserEvent{}, &domain.UserEventHead{}, &domain.DayBrief{},
	); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if inner, _ := db.DB(); inner != nil {
			inner.Close()
		}
		admin.Exec("DROP DATABASE IF EXISTS " + name)
		if a, _ := admin.DB(); a != nil {
			a.Close()
		}
	})
	return db
}

func briefCreate(t *testing.T, db *gorm.DB, rows ...any) {
	t.Helper()
	for _, r := range rows {
		if err := db.Create(r).Error; err != nil {
			t.Fatalf("%T: %v", r, err)
		}
	}
}

// briefWorld: Ana y Bea; tres organizaciones con el brief encendido (o1 y o2
// de Ana, o3 de nadie de ellas) y una apagada (o4, de Ana y de Bea). En cada
// una, una tarea de Ana que vence hoy.
func briefWorld(t *testing.T, db *gorm.DB) {
	t.Helper()
	for _, u := range []struct{ id, name, tz string }{
		{"u-ana", "ana", "America/Mexico_City"}, {"u-bea", "bea", ""}, {"u-otro", "otro", ""},
	} {
		user := &domain.User{Username: u.name, Name: "Persona " + u.name, Timezone: u.tz}
		user.ID = u.id
		briefCreate(t, db, user)
	}
	for _, o := range []struct {
		id string
		on bool
	}{{"o1", true}, {"o2", true}, {"o3", true}, {"o4", false}} {
		org := &domain.Organization{Name: o.id, Slug: o.id, DailyBrief: o.on, ActionPolicyMode: domain.PolicyShadow}
		org.ID = o.id
		sp := &domain.TaskSpace{OrgID: o.id, Name: "Espacio " + o.id, Key: "k" + o.id, Rank: "0.5"}
		sp.ID = "sp-" + o.id
		li := &domain.TaskList{SpaceID: sp.ID, Name: "Lista", Rank: "0.5"}
		li.ID = "li-" + o.id
		briefCreate(t, db, org, sp, li)
	}
	briefCreate(t, db,
		&domain.OrgMembership{OrgID: "o1", UserID: "u-ana", Role: domain.OrgRoleMember},
		&domain.OrgMembership{OrgID: "o2", UserID: "u-ana", Role: domain.OrgRoleMember},
		&domain.OrgMembership{OrgID: "o4", UserID: "u-ana", Role: domain.OrgRoleMember},
		&domain.OrgMembership{OrgID: "o4", UserID: "u-bea", Role: domain.OrgRoleMember},
	)
	ana := "u-ana"
	today := time.Date(2026, 12, 1, 0, 0, 0, 0, time.UTC)
	for i, o := range []string{"o1", "o2", "o3", "o4"} {
		it := &domain.Item{OrgID: o, SpaceID: "sp-" + o, ListID: "li-" + o, Seq: i + 1, Title: "Vence hoy en " + o,
			Status: domain.ReportPending, AssigneeUserID: &ana, DueAt: &today, Visibility: domain.VisibilityInternal}
		it.ID = "it-" + o
		briefCreate(t, db, it)
	}
	// Un pedido a Ana en o3, donde no es miembro: un dato viejo que no debe salir.
	q := &domain.Request{Code: "req-ajeno1", OrgID: "o3", TaskID: "it-o3", Kind: "question", Summary: "Pregunta inventada",
		Body: []byte("{}"), RequestedOfID: "u-ana", RequestedByID: "u-otro", Status: domain.RequestOpen}
	q2 := &domain.Request{Code: "req-mio001", OrgID: "o1", TaskID: "it-o1", Kind: "question", Summary: "Otra inventada",
		Body: []byte("{}"), RequestedOfID: "u-ana", RequestedByID: "u-otro", Status: domain.RequestOpen}
	briefCreate(t, db, q, q2)

	// Lo que **no** es del brief de Ana aunque esté en su organización: tareas
	// de Bea (una vence hoy, otra en curso con el handoff viejo), una suya ya
	// resuelta con fecha de ayer, un pedido a ella ya contestado y uno suyo a
	// otro ya retirado.
	bea := "u-bea"
	yesterday := today.AddDate(0, 0, -1)
	oldHandoff := time.Date(2026, 11, 20, 18, 0, 0, 0, time.UTC)
	beaDue := &domain.Item{OrgID: "o1", SpaceID: "sp-o1", ListID: "li-o1", Seq: 30, Title: "De Bea, vence hoy",
		Status: domain.ReportPending, AssigneeUserID: &bea, DueAt: &today, Visibility: domain.VisibilityInternal}
	beaDue.ID = "it-bea-due"
	beaStale := &domain.Item{OrgID: "o1", SpaceID: "sp-o1", ListID: "li-o1", Seq: 31, Title: "De Bea, en curso",
		Status: domain.ReportInProgress, AssigneeUserID: &bea, HandoffAt: &oldHandoff, DueAt: &yesterday,
		Visibility: domain.VisibilityInternal}
	beaStale.ID = "it-bea-stale"
	anaDone := &domain.Item{OrgID: "o1", SpaceID: "sp-o1", ListID: "li-o1", Seq: 32, Title: "De Ana, ya resuelta",
		Status: domain.ReportResolved, AssigneeUserID: &ana, DueAt: &yesterday, HandoffAt: &oldHandoff,
		Visibility: domain.VisibilityInternal}
	anaDone.ID = "it-ana-done"
	answered := &domain.Request{Code: "req-contest", OrgID: "o1", TaskID: "it-o1", Kind: "question", Summary: "Ya contestada",
		Body: []byte("{}"), RequestedOfID: "u-ana", RequestedByID: "u-otro", Status: domain.RequestAnswered}
	withdrawn := &domain.Request{Code: "req-retira", OrgID: "o1", TaskID: "it-o1", Kind: "question", Summary: "Ya retirada",
		Body: []byte("{}"), RequestedOfID: "u-otro", RequestedByID: "u-ana", Status: domain.RequestWithdrawn}
	briefCreate(t, db, beaDue, beaStale, anaDone, answered, withdrawn)
}

// El martes 1 de diciembre a las 09:00 en Ciudad de México.
var briefNow = time.Date(2026, 12, 1, 15, 0, 0, 0, time.UTC)

func newBriefSvc(db *gorm.DB) *BriefService {
	return NewBriefService(repository.NewBriefRepository(db), NewEventJournal(repository.NewUserEventRepository(db), nil)).
		WithClock(func() time.Time { return briefNow })
}

// gate retiene un armado en un punto hasta que la prueba lo suelta, y avisa
// de que llegó. Sin relojes: el orden lo pone la prueba.
type briefGate struct {
	arrived chan struct{}
	release chan struct{}
}

func newBriefGate() *briefGate {
	return &briefGate{arrived: make(chan struct{}, 1), release: make(chan struct{})}
}

func (g *briefGate) hold(string) {
	g.arrived <- struct{}{}
	<-g.release
}

// Dos réplicas arman a la vez el brief de la misma persona: queda uno y un
// solo evento, y el evento nombra la fila que quedó. El cruce es el peor: las
// dos leen «no hay» antes de que ninguna escriba; A inserta y se detiene antes
// de publicar; B intenta insertar y pierde; luego A publica.
//
// Roturas que atrapa: quitar el ON CONFLICT (B falla con la clave duplicada),
// quitar el índice único (quedan dos filas), o publicar aunque no se haya
// insertado (B apunta primero un evento con un id que no existe).
func TestABriefIsBuiltOncePerPersonPerDay(t *testing.T) {
	db := briefDB(t)
	briefWorld(t, db)
	// Sólo Ana: Bea no tiene organizaciones encendidas.
	a, b := newBriefSvc(db), newBriefSvc(db)
	readA, readB, pubA := newBriefGate(), newBriefGate(), newBriefGate()
	a.beforeInsert, b.beforeInsert, a.beforePublish = readA.hold, readB.hold, pubA.hold

	type result struct {
		n   int
		err error
	}
	doneA, doneB := make(chan result, 1), make(chan result, 1)
	go func() { n, err := a.BriefTick(); doneA <- result{n, err} }()
	go func() { n, err := b.BriefTick(); doneB <- result{n, err} }()
	<-readA.arrived
	<-readB.arrived

	close(readA.release)
	// A inserta y se para antes de publicar; si termina sin llegar ahí, la
	// inserción falló y la prueba lo dice en vez de esperar para siempre.
	select {
	case <-pubA.arrived:
	case ra := <-doneA:
		close(readB.release)
		<-doneB
		t.Fatalf("A no llegó a publicar: insertó %d (%v)", ra.n, ra.err)
	}
	close(readB.release)
	rb := <-doneB
	close(pubA.release)
	ra := <-doneA

	if ra.err != nil || rb.err != nil {
		t.Fatalf("ninguna réplica falla porque la otra llegó antes: A %v, B %v", ra.err, rb.err)
	}
	if ra.n != 1 || rb.n != 0 {
		t.Fatalf("A insertó %d y B %d; quería 1 y 0", ra.n, rb.n)
	}
	var rows []domain.DayBrief
	db.Where("user_id = ?", "u-ana").Find(&rows)
	if len(rows) != 1 {
		t.Fatalf("hay %d briefs de Ana para hoy", len(rows))
	}
	var evs []domain.UserEvent
	db.Where("user_id = ? AND type = ?", "u-ana", domain.UserEventBriefReady).Find(&evs)
	if len(evs) != 1 {
		t.Fatalf("hay %d eventos brief:ready", len(evs))
	}
	var data map[string]any
	if err := json.Unmarshal(evs[0].Data, &data); err != nil {
		t.Fatal(err)
	}
	if data["id"] != rows[0].ID {
		t.Fatalf("el evento nombra %v y la fila que quedó es %s", data["id"], rows[0].ID)
	}
	if evs[0].Key == nil || *evs[0].Key != "brief:u-ana:2026-12-01" {
		t.Fatalf("la clave del evento: %v", evs[0].Key)
	}
	// El evento lleva el id y las cuentas, nunca títulos.
	if len(data) != 3 || data["day"] != "2026-12-01" || data["counts"] == nil {
		t.Fatalf("el evento lleva sólo id, día y cuentas: %v", data)
	}
	raw := string(evs[0].Data)
	for _, title := range []string{"Vence hoy", "inventada"} {
		if strings.Contains(raw, title) {
			t.Fatalf("el evento lleva un título (%q): %s", title, raw)
		}
	}

	// Y una tercera pasada, más tarde ese día, no arma otro.
	if n, err := newBriefSvc(db).BriefTick(); err != nil || n != 0 {
		t.Fatalf("la pasada siguiente armó %d (%v)", n, err)
	}
}

// El brief sólo enseña lo que la persona puede ver: nada de una organización
// de la que no es miembro (aunque haya datos suyos ahí), nada de una apagada,
// y al leer nada de una que dejó entre el armado y la lectura. Roturas que
// atrapa: leer los hechos sin filtrar por organización, filtrar con las de
// todos los miembros, meter las organizaciones apagadas, o no refiltrar al
// leer.
func TestTheBriefOnlyShowsWhatThePersonCanSee(t *testing.T) {
	db := briefDB(t)
	briefWorld(t, db)
	svc := newBriefSvc(db)
	if _, err := svc.BriefTick(); err != nil {
		t.Fatal(err)
	}
	orgsOf := func(lines []domain.BriefLine) map[string]bool {
		out := map[string]bool{}
		for _, l := range lines {
			out[l.OrgID] = true
		}
		return out
	}

	// Lo guardado ya viene filtrado al armar: el refiltrado al leer es la
	// segunda puerta, no la única.
	var stored domain.DayBrief
	if err := db.Where("user_id = ?", "u-ana").First(&stored).Error; err != nil {
		t.Fatal(err)
	}
	for _, bad := range []string{`"orgId":"o3"`, `"orgId":"o4"`, "req-ajeno1"} {
		if strings.Contains(string(stored.Sections), bad) {
			t.Fatalf("se guardó algo que Ana no puede ver (%s): %s", bad, stored.Sections)
		}
	}

	v, err := svc.Get("u-ana", "", map[string]bool{"o1": true, "o2": true, "o3": true, "o4": true})
	if err != nil || v == nil {
		t.Fatalf("Ana no tiene brief: %v", err)
	}
	if got := orgsOf(v.Sections.Due); len(got) != 2 || !got["o1"] || !got["o2"] {
		t.Fatalf("vence hoy debería traer o1 y o2 (o3 no es suya, o4 está apagada): %v", got)
	}
	if v.Counts.AwaitingMe != 1 || v.Sections.AwaitingMe[0].Code != "req-mio001" {
		t.Fatalf("el pedido de o3 no es suyo, y el contestado ya no espera: %+v", v.Sections.AwaitingMe)
	}
	// Sólo lo suyo y abierto: ni lo de Bea, ni lo ya resuelto, ni los pedidos
	// cerrados.
	due := map[string]bool{}
	for _, l := range v.Sections.Due {
		due[l.TaskID] = true
	}
	if len(due) != 2 || !due["it-o1"] || !due["it-o2"] {
		t.Fatalf("vence hoy: %v; quería sólo it-o1 e it-o2 (lo de Bea y lo resuelto no)", due)
	}
	if len(v.Sections.StaleHandoff) != 0 {
		t.Fatalf("la tarea en curso de Bea y la resuelta de Ana no son un handoff viejo de Ana: %+v", v.Sections.StaleHandoff)
	}
	if len(v.Sections.Blocked) != 0 {
		t.Fatalf("un pedido retirado no detiene a nadie: %+v", v.Sections.Blocked)
	}

	// Ana deja o2 después del armado.
	v, _ = svc.Get("u-ana", "", map[string]bool{"o1": true, "o4": true})
	if got := orgsOf(v.Sections.Due); len(got) != 1 || !got["o1"] || v.Counts.Due != 1 {
		t.Fatalf("lo de la organización que dejó sigue saliendo: %v %+v", got, v.Counts)
	}

	// La sesión que arranca ve las cuentas hasta que lo marca visto.
	if s := svc.TodayUnseen("u-ana", map[string]bool{"o1": true}); s == nil || s.Counts.Due != 1 {
		t.Fatalf("el brief de hoy sin ver: %+v", s)
	}
	if ok, err := svc.Seen("u-ana", ""); !ok || err != nil {
		t.Fatalf("marcar visto: %v %v", ok, err)
	}
	if s := svc.TodayUnseen("u-ana", map[string]bool{"o1": true}); s != nil {
		t.Fatalf("ya visto, no se vuelve a decir: %+v", s)
	}
	if _, err := svc.Get("u-ana", "ayer", nil); err != ErrBadBriefDay {
		t.Fatalf("un día mal escrito: %v", err)
	}
}

// Armar un brief no escribe en nada más que su fila y su evento. Roturas que
// atrapa: que armar toque tareas, pedidos o comentarios (marcar algo, dejar
// una nota), o que deje de apuntar el evento.
func TestBuildingABriefWritesNothingElse(t *testing.T) {
	db := briefDB(t)
	briefWorld(t, db)
	count := func() map[string]string {
		out := map[string]string{}
		for _, table := range []string{"items", "requests", "item_comments", "item_assignees", "org_memberships",
			"organizations", "users", "day_briefs", "user_events"} {
			var n int64
			db.Table(table).Count(&n)
			out[table] = fmt.Sprint(n)
		}
		// Y una huella de las filas enteras de lo que el brief lee: un UPDATE
		// no cambia la cuenta.
		for _, table := range []string{"items", "requests", "item_assignees", "organizations", "users"} {
			var sum string
			db.Raw(`SELECT COALESCE(md5(string_agg(t::text, ',' ORDER BY t::text)), '') FROM ` + table + ` t`).Scan(&sum)
			out[table+".rows"] = sum
		}
		return out
	}
	before := count()
	if n, err := newBriefSvc(db).BriefTick(); err != nil || n != 1 {
		t.Fatalf("armó %d (%v)", n, err)
	}
	after := count()
	for k, v := range before {
		want := v
		if k == "day_briefs" || k == "user_events" {
			want = "1"
		}
		if after[k] != want {
			t.Fatalf("%s: %s antes, %s después", k, v, after[k])
		}
	}
}

// Quien sólo es de organizaciones apagadas no recibe brief, y nadie lo recibe
// antes de las ocho de su zona. Roturas que atrapa: no mirar `daily_brief`, o
// armar a cualquier hora.
func TestOffOrgsGetNoBrief(t *testing.T) {
	db := briefDB(t)
	briefWorld(t, db)
	early := NewBriefService(repository.NewBriefRepository(db), nil).
		WithClock(func() time.Time { return time.Date(2026, 12, 1, 13, 59, 0, 0, time.UTC) }) // 07:59 en CDMX
	if n, err := early.BriefTick(); err != nil || n != 0 {
		t.Fatalf("antes de las ocho armó %d (%v)", n, err)
	}
	if n, err := newBriefSvc(db).BriefTick(); err != nil || n != 1 {
		t.Fatalf("a las nueve armó %d (%v); quería sólo el de Ana", n, err)
	}
	var bea int64
	db.Model(&domain.DayBrief{}).Where("user_id = ?", "u-bea").Count(&bea)
	if bea != 0 {
		t.Fatalf("Bea sólo es de una organización apagada y recibió brief")
	}
}

// Cada apartado lee lo suyo de la base: lo que me detiene (una tarea que
// bloquea la mía y un pedido mío a otro), un handoff viejo, los hilos que
// esperan (mío por enlazado a mi tarea, del equipo, y uno cerrado que no), el
// último run de cada workflow de mi rama, y la PR de la pieza que reviso.
// Roturas que atrapa: tomar el primer run en vez del último, contar los hilos
// cerrados, llamar «mío» a un hilo sin tarea mía, o perder un apartado.
func TestEveryBriefSectionReadsItsFacts(t *testing.T) {
	db := briefDB(t)
	briefWorld(t, db)
	otro, ana := "u-otro", "u-ana"
	old := time.Date(2026, 11, 20, 18, 0, 0, 0, time.UTC)
	blocker := &domain.Item{OrgID: "o1", SpaceID: "sp-o1", ListID: "li-o1", Seq: 20, Title: "La que detiene",
		Status: domain.ReportInProgress, AssigneeUserID: &otro, Visibility: domain.VisibilityInternal}
	blocker.ID = "it-blocker"
	stale := &domain.Item{OrgID: "o1", SpaceID: "sp-o1", ListID: "li-o1", Seq: 21, Title: "En curso hace días",
		Status: domain.ReportInProgress, AssigneeUserID: &ana, HandoffAt: &old, Visibility: domain.VisibilityInternal}
	stale.ID = "it-stale"
	piece := &domain.Item{OrgID: "o1", SpaceID: "sp-o1", ListID: "li-o1", Seq: 22, Title: "Pieza",
		Status: domain.ReportInProgress, AssigneeUserID: &otro, ReviewerUserID: &ana, Visibility: domain.VisibilityInternal}
	piece.ID = "it-piece"
	// Una que ya se resolvió también bloqueaba it-o1: ya no detiene.
	doneBlocker := &domain.Item{OrgID: "o1", SpaceID: "sp-o1", ListID: "li-o1", Seq: 24, Title: "Ya no detiene",
		Status: domain.ReportResolved, AssigneeUserID: &otro, Visibility: domain.VisibilityInternal}
	doneBlocker.ID = "it-blocker-done"
	// Una pieza que revisa otro, con su PR abierta: no es de Ana.
	othersPiece := &domain.Item{OrgID: "o1", SpaceID: "sp-o1", ListID: "li-o1", Seq: 23, Title: "Pieza de otro",
		Status: domain.ReportInProgress, AssigneeUserID: &otro, ReviewerUserID: &otro, Visibility: domain.VisibilityInternal}
	othersPiece.ID = "it-piece-2"
	briefCreate(t, db, blocker, stale, piece, othersPiece,
		doneBlocker,
		&domain.ItemBlock{ItemID: "it-o1", BlockedByID: "it-blocker"},
		&domain.ItemBlock{ItemID: "it-o1", BlockedByID: "it-blocker-done"},
		&domain.Request{Code: "req-asked1", OrgID: "o1", TaskID: "it-o1", Kind: "question", Summary: "Lo que pedí",
			Body: []byte("{}"), RequestedOfID: "u-otro", RequestedByID: "u-ana", Status: domain.RequestOpen},
		&domain.BasecampProject{OrgID: "o1", SpaceID: "sp-o1", ProjectID: 77, Name: "Proyecto", SecretHash: "h1"},
		&domain.BasecampLink{OrgID: "o1", RecordingID: 1, ItemID: "it-o1", ProjectID: 77},
		// El hilo del equipo está enlazado a la tarea de otro: no es «mío».
		&domain.BasecampLink{OrgID: "o1", RecordingID: 2, ItemID: "it-blocker", ProjectID: 77},
	)
	since := time.Date(2026, 11, 30, 12, 0, 0, 0, time.UTC)
	for _, th := range []struct {
		rec    int64
		title  string
		closed bool
	}{{1, "Hilo de mi tarea", false}, {2, "Hilo del equipo", false}, {3, "Hilo cerrado", true}} {
		briefCreate(t, db, &domain.BasecampThread{OrgID: "o1", RecordingID: th.rec, ProjectID: 77, Title: th.title,
			AppURL: "https://3.basecamp.com/1/buckets/2/todos/3", AwaitingReply: true, AwaitingSince: &since, Closed: th.closed})
	}
	briefCreate(t, db,
		&domain.TaskGitLink{OrgID: "o1", ItemID: "it-o1", RepoID: 10, RepoFullName: "acme/app", Kind: "branch", Key: "feat-x", State: "active"},
		&domain.TaskGitLink{OrgID: "o1", ItemID: "it-piece", RepoID: 10, RepoFullName: "acme/app", Kind: "pr", Key: "5",
			Title: "PR de la pieza", HTMLURL: "https://github.com/acme/app/pull/5", State: "open"},
		&domain.TaskGitLink{OrgID: "o1", ItemID: "it-piece-2", RepoID: 10, RepoFullName: "acme/app", Kind: "pr", Key: "6",
			Title: "PR de otro", HTMLURL: "https://github.com/acme/app/pull/6", State: "open"},
	)
	run := func(id int64, path, conclusion string, at time.Time) *domain.WorkflowRun {
		return &domain.WorkflowRun{OrgID: "o1", RepoID: 10, RepoFullName: "acme/app", RunID: id, RunAttempt: 1,
			WorkflowName: path, Path: path, Status: "completed", Conclusion: conclusion, HeadBranch: "feat-x",
			HTMLURL: fmt.Sprintf("https://github.com/acme/app/actions/runs/%d", id), OccurredAt: at}
	}
	t0 := time.Date(2026, 11, 30, 10, 0, 0, 0, time.UTC)
	// ci.yml: pasó y luego falló (rojo). lint.yml: falló y luego pasó (verde).
	// Los de lint se crean al revés para que el orden de inserción no ayude.
	briefCreate(t, db, run(1, "ci.yml", "success", t0), run(2, "ci.yml", "failure", t0.Add(time.Hour)),
		run(4, "lint.yml", "success", t0.Add(time.Hour)), run(3, "lint.yml", "failure", t0))

	svc := newBriefSvc(db)
	if _, err := svc.BriefTick(); err != nil {
		t.Fatal(err)
	}
	v, err := svc.Get("u-ana", "", map[string]bool{"o1": true})
	if err != nil || v == nil {
		t.Fatalf("sin brief: %v", err)
	}
	s := v.Sections
	whoBlocks := map[string]bool{}
	for _, l := range s.Blocked {
		whoBlocks[l.Who] = true
	}
	if len(s.Blocked) != 2 || !whoBlocks["ko1-20 · Persona otro"] || !whoBlocks["Persona otro"] {
		t.Fatalf("lo que me detiene: %+v", s.Blocked)
	}
	if len(s.StaleHandoff) != 1 || s.StaleHandoff[0].TaskID != "it-stale" {
		t.Fatalf("handoff viejo: %+v", s.StaleHandoff)
	}
	if len(s.BasecampMine) != 1 || s.BasecampMine[0].Title != "Hilo de mi tarea" || s.BasecampMine[0].Ref != "ko1-1" {
		t.Fatalf("hilos míos: %+v", s.BasecampMine)
	}
	if len(s.BasecampTeam) != 1 || s.BasecampTeam[0].Title != "Hilo del equipo" {
		t.Fatalf("hilos del equipo: %+v", s.BasecampTeam)
	}
	if len(s.CIRed) != 1 || s.CIRed[0].Link != "https://github.com/acme/app/actions/runs/2" || s.CIRed[0].Ref != "ko1-1" {
		t.Fatalf("CI rojo: %+v", s.CIRed)
	}
	if len(s.Reviews) != 1 || s.Reviews[0].Ref != "ko1-22" || s.Reviews[0].Link != "https://github.com/acme/app/pull/5" {
		t.Fatalf("revisiones: %+v", s.Reviews)
	}
}

// Si la fila quedó y su evento no (la réplica que insertó cayó, o el diario
// falló justo después), la pasada siguiente lo publica con el id de la fila
// que quedó, y una más no lo repite. Roturas que atrapa: no reintentar (ese
// día nadie se entera) o publicar con otro id.
//
// Mutante equivalente: quitar `HasEvent` y llamar a Append en cada pasada no
// cambia lo que se ve, porque Append es idempotente por clave y sigue
// quedando un evento. `HasEvent` sólo ahorra bloquear la cabecera del diario
// de cada persona cada cinco minutos.
func TestALostBriefEventIsPublishedOnTheNextPass(t *testing.T) {
	db := briefDB(t)
	briefWorld(t, db)
	// Sin diario: la fila se guarda y el evento no.
	noJournal := NewBriefService(repository.NewBriefRepository(db), nil).WithClock(func() time.Time { return briefNow })
	if n, err := noJournal.BriefTick(); err != nil || n != 1 {
		t.Fatalf("armó %d (%v)", n, err)
	}
	events := func() []domain.UserEvent {
		var evs []domain.UserEvent
		db.Where("user_id = ? AND type = ?", "u-ana", domain.UserEventBriefReady).Find(&evs)
		return evs
	}
	if len(events()) != 0 {
		t.Fatal("sin diario no debería haber evento")
	}
	for pass := 0; pass < 2; pass++ {
		if n, err := newBriefSvc(db).BriefTick(); err != nil || n != 0 {
			t.Fatalf("pasada %d: armó %d (%v); la fila ya estaba", pass, n, err)
		}
	}
	evs := events()
	if len(evs) != 1 {
		t.Fatalf("hay %d eventos tras dos pasadas; quería 1", len(evs))
	}
	var row domain.DayBrief
	db.Where("user_id = ?", "u-ana").First(&row)
	var data map[string]any
	_ = json.Unmarshal(evs[0].Data, &data)
	if data["id"] != row.ID || data["day"] != "2026-12-01" {
		t.Fatalf("el evento republicado nombra %v; la fila es %s", data, row.ID)
	}
}

// La zona la fija la propia persona por PATCH /auth/me (UpdateProfile con su
// id: la petición no lleva a quién), sólo si es IANA, y el brief la usa: en
// UTC+13 ya son las ocho cuando en CDMX aún es la tarde de ayer. Roturas que
// atrapa: guardar una zona inválida, tocar la fila de otra persona, o que el
// armador ignore la zona guardada.
func TestAPersonSetsTheirOwnTimezone(t *testing.T) {
	db := briefDB(t)
	briefWorld(t, db)
	auth := NewAuthService(repository.NewAuthRepository(db))
	tzOf := func(id string) string {
		var tz string
		db.Raw(`SELECT COALESCE(timezone, '') FROM users WHERE id = ?`, id).Scan(&tz)
		return tz
	}
	plus13 := "Etc/GMT-13"
	if err := auth.UpdateProfile("u-ana", domain.UpdateProfileRequest{Timezone: &plus13}); err != nil {
		t.Fatal(err)
	}
	if tzOf("u-ana") != plus13 || tzOf("u-bea") != "" {
		t.Fatalf("Ana %q, Bea %q", tzOf("u-ana"), tzOf("u-bea"))
	}
	bad := "CDMX"
	if err := auth.UpdateProfile("u-ana", domain.UpdateProfileRequest{Timezone: &bad}); err != domain.ErrTimezoneInvalid {
		t.Fatalf("una zona inválida: %v", err)
	}
	if tzOf("u-ana") != plus13 {
		t.Fatalf("una zona inválida cambió la guardada: %q", tzOf("u-ana"))
	}

	// Martes 1, 20:00 UTC: en UTC+13 es el miércoles 2 a las 09:00.
	at := time.Date(2026, 12, 1, 20, 0, 0, 0, time.UTC)
	svc := NewBriefService(repository.NewBriefRepository(db), nil).WithClock(func() time.Time { return at })
	if n, err := svc.BriefTick(); err != nil || n != 1 {
		t.Fatalf("armó %d (%v)", n, err)
	}
	var row domain.DayBrief
	db.Where("user_id = ?", "u-ana").First(&row)
	if domain.DayString(row.Day) != "2026-12-02" {
		t.Fatalf("el brief de Ana es del %s; en su zona ya es el 2", domain.DayString(row.Day))
	}

	empty := ""
	if err := auth.UpdateProfile("u-ana", domain.UpdateProfileRequest{Timezone: &empty}); err != nil || tzOf("u-ana") != "" {
		t.Fatalf("vacía la borra: %v %q", err, tzOf("u-ana"))
	}
}
