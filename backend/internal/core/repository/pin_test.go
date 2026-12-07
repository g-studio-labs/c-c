package repository_test

import (
	"fmt"
	"testing"
	"time"

	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

func openPinDB(t *testing.T) *gorm.DB {
	t.Helper()
	loadEnvFile("../../../.env")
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
	const name = "cac_test_pins"
	admin.Exec("DROP DATABASE IF EXISTS " + name)
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatalf("DB_HOST is set but a throwaway database cannot be created: %v", err)
	}
	db, err := gorm.Open(postgres.Open(dsn(name)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	if err := db.AutoMigrate(&domain.User{}, &domain.TaskSpace{}, &domain.TaskList{}, &domain.Task{},
		&domain.Doc{}, &domain.DocPage{}, &domain.Goal{}, &domain.ReportProject{}, &domain.Pin{}); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if inner, _ := db.DB(); inner != nil {
			inner.Close()
		}
		admin.Exec("DROP DATABASE IF EXISTS " + name)
		if inner, _ := admin.DB(); inner != nil {
			inner.Close()
		}
	})
	return db
}

// Lo que pinta el panel «En vivo» sale de SQL, así que se mide contra una base
// de verdad. Roturas que atrapa: fijar dos veces lo mismo deja dos filas;
// fijar en un espacio lo de otro (o de otra organización); contar una subtarea
// o una tarea archivada en una lista; contar lo cerrado como abierto; que el
// handoff de la lista no sea el más nuevo; enseñar una página en la papelera;
// el usuario en vez del nombre de quien fijó; una referencia sin la clave del
// espacio.
func TestPinsListWhatIsPinnedWithItsProgress(t *testing.T) {
	db := openPinDB(t)
	repo := repository.NewPinRepository(db)
	const org = "org-pins"
	ana := &domain.User{Username: "ana", Name: "Ana Ruiz", Password: "x"}
	ana.ID = "u-ana"
	space := &domain.TaskSpace{OrgID: org, Name: "Producto", Key: "prod"}
	space.ID = "sp-1"
	other := &domain.TaskSpace{OrgID: org, Name: "Otro", Key: "otro"}
	other.ID = "sp-2"
	list := &domain.TaskList{SpaceID: space.ID, Name: "Sprint"}
	list.ID = "li-1"
	doc := &domain.Doc{OrgID: org, OwnerKind: domain.DocOwnerSpace, OwnerID: space.ID}
	doc.ID = "doc-1"
	page := &domain.DocPage{DocID: doc.ID, OrgID: org, Title: "Avance", Body: "## Hoy\nSalió la *v2*.\n\n## Mañana\nNada", UpdatedBy: ana.ID}
	page.ID = "pg-1"
	trashed := &domain.DocPage{DocID: doc.ID, OrgID: org, Title: "Vieja", DeletedAt: gorm.DeletedAt{Time: time.Now(), Valid: true}}
	trashed.ID = "pg-2"
	for _, m := range []any{ana, space, other, list, doc, page, trashed} {
		if err := db.Create(m).Error; err != nil {
			t.Fatal(err)
		}
	}
	old, recent := time.Now().Add(-2*time.Hour), time.Now().Add(-time.Minute)
	mk := func(id string, seq int, status domain.ReportStatus, mutate func(*domain.Task)) {
		task := &domain.Task{ListID: list.ID, SpaceID: space.ID, OrgID: org, Seq: seq, Title: id, Status: status}
		task.ID = id
		if mutate != nil {
			mutate(task)
		}
		if err := db.Create(task).Error; err != nil {
			t.Fatal(err)
		}
	}
	mk("t-open", 1, domain.ReportPending, func(x *domain.Task) { x.Handoff, x.HandoffAt = "viejo", &old })
	mk("t-doing", 2, domain.ReportInProgress, func(x *domain.Task) {
		x.Handoff, x.HandoffAt, x.HandoffByID = "nuevo", &recent, ana.ID
	})
	mk("t-done", 3, domain.ReportResolved, nil)
	mk("t-closed", 4, domain.ReportClosed, nil)
	mk("t-sub", 5, domain.ReportPending, func(x *domain.Task) { parent := "t-open"; x.ParentID = &parent })
	mk("t-archived", 6, domain.ReportPending, func(x *domain.Task) { x.ArchivedAt = &old })

	if repo.TargetInOrg(org, other.ID, domain.PinTask, "t-open") {
		t.Fatal("una tarea de otro espacio no se fija aquí")
	}
	if repo.TargetInOrg("org-ajena", space.ID, domain.PinDocPage, page.ID) {
		t.Fatal("la página de otra organización no se fija")
	}
	if repo.TargetInOrg(org, space.ID, domain.PinDocPage, trashed.ID) {
		t.Fatal("una página en la papelera no se fija")
	}
	for _, req := range []domain.PinRequest{
		{SpaceID: space.ID, Kind: domain.PinList, TargetID: list.ID},
		{SpaceID: space.ID, Kind: domain.PinTask, TargetID: "t-doing"},
		{SpaceID: space.ID, Kind: domain.PinDocPage, TargetID: page.ID},
		{SpaceID: space.ID, Kind: domain.PinDocPage, TargetID: page.ID},
		{SpaceID: space.ID, Kind: domain.PinDocPage, TargetID: trashed.ID},
	} {
		if !repo.TargetInOrg(org, req.SpaceID, req.Kind, req.TargetID) && req.TargetID != trashed.ID {
			t.Fatalf("%s %s debería poder fijarse", req.Kind, req.TargetID)
		}
		if _, err := repo.Pin(org, req, ana.ID); err != nil {
			t.Fatal(err)
		}
	}
	var n int64
	db.Model(&domain.Pin{}).Count(&n)
	if n != 4 {
		t.Fatalf("fijar dos veces lo mismo deja una fila: hay %d", n)
	}
	if !repo.PinnedPage(org, page.ID) || repo.PinnedPage(org, "pg-x") {
		t.Fatal("PinnedPage no dice qué páginas están fijadas")
	}

	views, err := repo.List(org)
	if err != nil {
		t.Fatal(err)
	}
	if len(views) != 3 {
		t.Fatalf("la página de la papelera no sale: %d pins", len(views))
	}
	by := map[domain.PinKind]domain.PinView{}
	for _, v := range views {
		by[v.Kind] = v
	}
	l := by[domain.PinList]
	if l.Title != "Sprint" || l.Counts == nil || *l.Counts != (domain.PinCounts{Open: 1, InProgress: 1, Done: 2}) {
		t.Fatalf("la lista: %q %+v", l.Title, l.Counts)
	}
	if l.Handoff != "nuevo" || l.HandoffTask != "prod-2" || l.HandoffBy != "Ana Ruiz" {
		t.Fatalf("el handoff de la lista es el más nuevo: %q de %q por %q", l.Handoff, l.HandoffTask, l.HandoffBy)
	}
	if l.PinnedBy != "Ana Ruiz" || l.SpaceName != "Producto" {
		t.Fatalf("quién fijó y dónde: %q %q", l.PinnedBy, l.SpaceName)
	}
	tk := by[domain.PinTask]
	if tk.Ref != "prod-2" || tk.Status != "in_progress" || tk.Handoff != "nuevo" {
		t.Fatalf("la tarea: %+v", tk)
	}
	pg := by[domain.PinDocPage]
	if pg.Title != "Avance" || pg.DocKind != "space" || pg.DocOwner != space.ID || pg.UpdatedBy != "Ana Ruiz" || pg.Excerpt != "Hoy · Salió la *v2*." {
		t.Fatalf("la página: %+v", pg)
	}
}

// «Trabajando ahora» son los reclamos de sesión con el plazo vivo. Roturas que
// atrapa: enseñar un reclamo vencido; enseñar el de una persona sin sesión
// (no caduca nunca); enseñar una tarea que ya no está en curso; enseñar la de
// otra organización; perder el papel o la sesión.
func TestWorkingNowIsLiveSessionClaims(t *testing.T) {
	db := openPinDB(t)
	repo := repository.NewPinRepository(db)
	const org = "org-now"
	jose := &domain.User{Username: "jose", Name: "José", Password: "x"}
	jose.ID = "u-jose"
	space := &domain.TaskSpace{OrgID: org, Name: "cac", Key: "cac"}
	space.ID = "sp-now"
	for _, m := range []any{jose, space} {
		if err := db.Create(m).Error; err != nil {
			t.Fatal(err)
		}
	}
	now := time.Now()
	live, expired := now.Add(time.Hour), now.Add(-time.Minute)
	str := func(s string) *string { return &s }
	mk := func(id, orgID string, seq int, status domain.ReportStatus, session *string, lease *time.Time) {
		claimed := now.Add(-time.Duration(seq) * time.Minute)
		task := &domain.Task{SpaceID: space.ID, OrgID: orgID, Seq: seq, Title: id, Status: status,
			ClaimUserID: str(jose.ID), ClaimSession: session, ClaimRole: str("builder"), ClaimedAt: &claimed, ClaimLeaseUntil: lease}
		task.ID = id
		if err := db.Create(task).Error; err != nil {
			t.Fatal(err)
		}
	}
	mk("t-live", org, 1, domain.ReportInProgress, str("s1"), &live)
	mk("t-expired", org, 2, domain.ReportInProgress, str("s2"), &expired)
	mk("t-person", org, 3, domain.ReportInProgress, nil, nil)
	mk("t-finished", org, 4, domain.ReportResolved, str("s4"), &live)
	mk("t-foreign", "org-otra", 5, domain.ReportInProgress, str("s5"), &live)

	got, err := repo.WorkingNow(org, now)
	if err != nil {
		t.Fatal(err)
	}
	if len(got) != 1 {
		t.Fatalf("sólo el reclamo vivo de una sesión: %+v", got)
	}
	w := got[0]
	if w.TaskID != "t-live" || w.Ref != "cac-1" || w.UserName != "José" || w.Role != "builder" || w.Session != "s1" || w.LeaseUntil == nil {
		t.Fatalf("lo que se enseña de quien trabaja: %+v", w)
	}
}

// El extracto de una página: su primera sección en una línea, o el principio
// del texto si no tiene títulos, cortado con elipsis.
func TestPinExcerpt(t *testing.T) {
	cases := map[string]string{
		"## Estado\nVa bien.\n\n## Siguiente\nOtro": "Estado · Va bien.",
		"Sin títulos,\n  sólo texto.":               "Sin títulos, sólo texto.",
		"## Sólo título":                            "Sólo título",
		"":                                          "",
	}
	for body, want := range cases {
		if got := domain.PinExcerpt(body); got != want {
			t.Errorf("PinExcerpt(%q) = %q, quería %q", body, got, want)
		}
	}
	long := domain.PinExcerpt(string(make([]rune, 0)) + repeat("palabra ", 100))
	if r := []rune(long); len(r) != domain.PinExcerptMax || r[len(r)-1] != '…' {
		t.Fatalf("se corta a %d con elipsis: %d", domain.PinExcerptMax, len(r))
	}
}

func repeat(s string, n int) string {
	out := ""
	for i := 0; i < n; i++ {
		out += s
	}
	return out
}
