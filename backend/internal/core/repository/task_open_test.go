package repository_test

import (
	"fmt"
	"os"
	"strings"
	"testing"
	"time"

	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// What the dashboard's pending list rests on, checked against a real Postgres
// because every interesting part of ListOpen is SQL: the join across lists, the
// filter that decides what counts as unfinished, and an ORDER BY that has to
// spell out a priority order the database can't infer from the stored strings.
//
// The columns it used to join through are gone — a board's columns are the
// states themselves now — so "Shipped" is expressed as the state a card in a
// renamed done column ends up in. What the test protects is unchanged: finished
// work, archived work and subtasks stay off the dashboard.
//
// Skips when there's no database, so `go test ./...` stays green without one.
func TestListOpenSkipsFinishedSubtasksAndArchived(t *testing.T) {
	db, cleanup := openTaskDB(t)
	defer cleanup()

	const org, other = "org-open", "org-other"
	space := &domain.TaskSpace{OrgID: org, Name: "Producto"}
	space.ID = "sp-1"
	list := &domain.TaskList{SpaceID: space.ID, Name: "Backlog"}
	list.ID = "li-1"
	for _, m := range []any{space, list} {
		if err := db.Create(m).Error; err != nil {
			t.Fatal(err)
		}
	}

	soon := time.Now().Add(24 * time.Hour)
	later := time.Now().Add(240 * time.Hour)
	gone := time.Now()
	mk := func(id, title string, p domain.ItemPriority, status domain.ReportStatus, due *time.Time, mutate func(*domain.Task)) {
		task := &domain.Task{
			ListID: list.ID, SpaceID: space.ID, Status: status, OrgID: org, Seq: 1,
			Title: title, Priority: p, DueAt: due,
		}
		task.ID = id
		if mutate != nil {
			mutate(task)
		}
		if err := db.Create(task).Error; err != nil {
			t.Fatal(err)
		}
	}

	mk("t-normal", "normal sin fecha", domain.ItemPriorityMedium, domain.ReportPending, nil, nil)
	mk("t-urgent", "urgente", domain.ItemPriorityUrgent, domain.ReportPending, &later, nil)
	mk("t-normal-soon", "normal que vence pronto", domain.ItemPriorityMedium, domain.ReportPending, &soon, nil)
	// None of these three may appear.
	mk("t-done", "terminada", domain.ItemPriorityUrgent, domain.ReportResolved, nil, nil)
	mk("t-archived", "archivada", domain.ItemPriorityUrgent, domain.ReportPending, nil, func(x *domain.Task) {
		x.ArchivedAt = &gone
	})
	mk("t-subtask", "subtarea", domain.ItemPriorityUrgent, domain.ReportPending, nil, func(x *domain.Task) {
		parent := "t-normal"
		x.ParentID = &parent
	})
	// Another org's work, to prove the scoping is a filter and not a hope.
	otherSpace := &domain.TaskSpace{OrgID: other, Name: "Ajeno"}
	otherSpace.ID = "sp-2"
	otherList := &domain.TaskList{SpaceID: otherSpace.ID, Name: "Suyo"}
	otherList.ID = "li-2"
	foreign := &domain.Task{
		ListID: otherList.ID, SpaceID: otherSpace.ID, Status: domain.ReportPending, OrgID: other, Seq: 1,
		Title: "de otra org", Priority: domain.ItemPriorityUrgent,
	}
	foreign.ID = "t-foreign"
	for _, m := range []any{otherSpace, otherList, foreign} {
		if err := db.Create(m).Error; err != nil {
			t.Fatal(err)
		}
	}

	repo := repository.NewTaskRepository(db)

	got, err := repo.ListOpen([]string{org}, false, "", 50, domain.OpenTaskFilter{})
	if err != nil {
		t.Fatal(err)
	}
	ids := make([]string, len(got))
	for i, task := range got {
		ids[i] = task.ID
	}
	// Urgent first; then the two normals, soonest due date before no date at all.
	want := []string{"t-urgent", "t-normal-soon", "t-normal"}
	if strings.Join(ids, ",") != strings.Join(want, ",") {
		t.Fatalf("wrong set or order\n got: %v\nwant: %v", ids, want)
	}
	if got[0].ListName != "Backlog" || got[0].SpaceName != "Producto" {
		t.Fatalf("a cross-list row has to say where it came from: %+v", got[0])
	}
	if got[0].StatusName != "Open" || got[0].StatusKind != domain.StatusKindOpen {
		t.Fatalf("status not carried through: %+v", got[0])
	}

	// Membership is what scopes it: a caller in neither org sees nothing, and a
	// superadmin narrowing by ?orgId sees only that org.
	if none, err := repo.ListOpen([]string{"org-nobody"}, false, "", 50, domain.OpenTaskFilter{}); err != nil || len(none) != 0 {
		t.Fatalf("a non-member must see nothing, got %d (%v)", len(none), err)
	}
	narrowed, err := repo.ListOpen(nil, true, other, 50, domain.OpenTaskFilter{})
	if err != nil {
		t.Fatal(err)
	}
	if len(narrowed) != 1 || narrowed[0].ID != "t-foreign" {
		t.Fatalf("?orgId must narrow a superadmin to one org, got %+v", narrowed)
	}
}

func TestListOpenOrdersActiveBeforeFinished(t *testing.T) {
	db, cleanup := openTaskDB(t)
	defer cleanup()

	const org = "org-order"
	space := &domain.TaskSpace{OrgID: org, Name: "Command"}
	space.ID = "sp-order"
	list := &domain.TaskList{SpaceID: space.ID, Name: "tasks"}
	list.ID = "li-order"
	for _, m := range []any{space, list} {
		if err := db.Create(m).Error; err != nil {
			t.Fatal(err)
		}
	}

	seq := 1
	mk := func(id, title string, p domain.ItemPriority, status domain.ReportStatus) {
		task := &domain.Task{
			ListID: list.ID, SpaceID: space.ID, Status: status, OrgID: org, Seq: seq,
			Title: title, Priority: p,
		}
		seq++
		task.ID = id
		if err := db.Create(task).Error; err != nil {
			t.Fatal(err)
		}
	}

	// More high/urgent finished rows than the requested limit (8).
	for i := 0; i < 6; i++ {
		mk(fmt.Sprintf("done-%d", i), "finished urgent", domain.ItemPriorityUrgent, domain.ReportResolved)
		mk(fmt.Sprintf("closed-%d", i), "closed high", domain.ItemPriorityHigh, domain.ReportClosed)
	}
	// Low/none priority active tasks that previously got pushed past LIMIT.
	mk("open-none", "open without priority", domain.ItemPriorityNone, domain.ReportPending)
	mk("open-low", "open low", domain.ItemPriorityLow, domain.ReportPending)
	mk("prog-none", "in progress without priority", domain.ItemPriorityNone, domain.ReportInProgress)
	mk("prog-low", "in progress low", domain.ItemPriorityLow, domain.ReportInProgress)

	repo := repository.NewTaskRepository(db)

	got, err := repo.ListOpen([]string{org}, false, org, 8, domain.OpenTaskFilter{IncludeClosed: true})
	if err != nil {
		t.Fatal(err)
	}
	if len(got) != 8 {
		t.Fatalf("expected 8 tasks, got %d", len(got))
	}

	// All four active tasks must appear first, before any finished task.
	activeFirst := map[string]bool{}
	for i := 0; i < 4; i++ {
		if got[i].Status == domain.ReportResolved || got[i].Status == domain.ReportClosed {
			t.Fatalf("finished task %q (%s) appeared at index %d ahead of active work", got[i].ID, got[i].Status, i)
		}
		activeFirst[got[i].ID] = true
	}
	for _, wantID := range []string{"open-none", "open-low", "prog-none", "prog-low"} {
		if !activeFirst[wantID] {
			t.Fatalf("active task %q was evicted by finished tasks: %+v", wantID, got)
		}
	}
	for i := 4; i < 8; i++ {
		if got[i].Status != domain.ReportResolved && got[i].Status != domain.ReportClosed {
			t.Fatalf("expected finished task at index %d, got %+v", i, got[i])
		}
	}

	// Requesting a limit above 200 (up to 500) must be honored rather than snapping back to 50.
	all, err := repo.ListOpen([]string{org}, false, org, 300, domain.OpenTaskFilter{IncludeClosed: true})
	if err != nil {
		t.Fatal(err)
	}
	if len(all) != 16 {
		t.Fatalf("expected all 16 tasks with limit 300, got %d", len(all))
	}
}

func TestListOpenFiltersBySpaceAndListWithoutCrossOrgLeak(t *testing.T) {
	db, cleanup := openTaskDB(t)
	defer cleanup()

	const orgA, orgB = "org-a", "org-b"
	spA1 := &domain.TaskSpace{OrgID: orgA, Name: "Space A1"}
	spA1.ID = "sp-a1"
	spA2 := &domain.TaskSpace{OrgID: orgA, Name: "Space A2"}
	spA2.ID = "sp-a2"
	spB1 := &domain.TaskSpace{OrgID: orgB, Name: "Space B1"}
	spB1.ID = "sp-b1"

	liA1 := &domain.TaskList{SpaceID: spA1.ID, Name: "List A1"}
	liA1.ID = "li-a1"
	liA2 := &domain.TaskList{SpaceID: spA1.ID, Name: "List A2"}
	liA2.ID = "li-a2"
	liA3 := &domain.TaskList{SpaceID: spA2.ID, Name: "List A3"}
	liA3.ID = "li-a3"
	liB1 := &domain.TaskList{SpaceID: spB1.ID, Name: "List B1"}
	liB1.ID = "li-b1"

	for _, m := range []any{spA1, spA2, spB1, liA1, liA2, liA3, liB1} {
		if err := db.Create(m).Error; err != nil {
			t.Fatal(err)
		}
	}

	mk := func(id, org, spID, liID string) {
		task := &domain.Task{
			OrgID: org, SpaceID: spID, ListID: liID,
			Status: domain.ReportPending, Seq: 1, Title: id, Priority: domain.ItemPriorityMedium,
		}
		task.ID = id
		if err := db.Create(task).Error; err != nil {
			t.Fatal(err)
		}
	}
	mk("t-a1", orgA, spA1.ID, liA1.ID)
	mk("t-a2", orgA, spA1.ID, liA2.ID)
	mk("t-a3", orgA, spA2.ID, liA3.ID)
	mk("t-b1", orgB, spB1.ID, liB1.ID)

	repo := repository.NewTaskRepository(db)

	bySpace, err := repo.ListOpen([]string{orgA}, false, orgA, 50, domain.OpenTaskFilter{SpaceID: spA1.ID})
	if err != nil {
		t.Fatal(err)
	}
	if len(bySpace) != 2 {
		t.Fatalf("expected 2 tasks in sp-a1, got %d: %+v", len(bySpace), bySpace)
	}
	for _, row := range bySpace {
		if row.SpaceID != spA1.ID {
			t.Fatalf("unexpected space in filtered result: %+v", row)
		}
	}

	byList, err := repo.ListOpen([]string{orgA}, false, orgA, 50, domain.OpenTaskFilter{ListID: liA2.ID})
	if err != nil {
		t.Fatal(err)
	}
	if len(byList) != 1 || byList[0].ID != "t-a2" {
		t.Fatalf("expected only t-a2 for li-a2, got %+v", byList)
	}

	// Cross-org spaceId or listId must never leak rows from orgB to an orgA caller.
	leakSpace, err := repo.ListOpen([]string{orgA}, false, orgA, 50, domain.OpenTaskFilter{SpaceID: spB1.ID})
	if err != nil {
		t.Fatal(err)
	}
	if len(leakSpace) != 0 {
		t.Fatalf("cross-org spaceId leaked rows: %+v", leakSpace)
	}

	leakList, err := repo.ListOpen([]string{orgA}, false, orgA, 50, domain.OpenTaskFilter{ListID: liB1.ID})
	if err != nil {
		t.Fatal(err)
	}
	if len(leakList) != 0 {
		t.Fatalf("cross-org listId leaked rows: %+v", leakList)
	}
}

func openTaskDB(t *testing.T) (*gorm.DB, func()) {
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
	const name = "cac_test_open_tasks"
	admin.Exec("DROP DATABASE IF EXISTS " + name)
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatalf("DB_HOST is set but a throwaway database cannot be created: %v", err)
	}
	adminSQL, _ := admin.DB()

	db, err := gorm.Open(postgres.Open(dsn(name)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	if err := db.AutoMigrate(
		&domain.TaskSpace{}, &domain.TaskList{}, &domain.TaskStatus{}, &domain.Task{},
	); err != nil {
		t.Fatal(err)
	}
	return db, func() {
		if inner, _ := db.DB(); inner != nil {
			inner.Close()
		}
		admin.Exec("DROP DATABASE IF EXISTS " + name)
		adminSQL.Close()
	}
}

// repository.LoadEnv opens "./.env" relative to the working directory, which
// under `go test` is this package's directory rather than the module root.
func loadEnvFile(path string) {
	b, err := os.ReadFile(path)
	if err != nil {
		return
	}
	for _, line := range strings.Split(string(b), "\n") {
		line = strings.TrimSpace(line)
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		k, v, ok := strings.Cut(line, "=")
		if !ok {
			continue
		}
		if os.Getenv(strings.TrimSpace(k)) == "" {
			os.Setenv(strings.TrimSpace(k), strings.Trim(strings.TrimSpace(v), `"'`))
		}
	}
}
