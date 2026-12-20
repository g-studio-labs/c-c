package service

import (
	"errors"
	"fmt"
	"strings"
	"testing"

	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

func orgSkillDB(t *testing.T) (*gorm.DB, func()) {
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
		t.Fatalf("DB_HOST is set but the database does not answer: %v", err)
	}
	const dbName = "cac_test_org_skills"
	admin.Exec("DROP DATABASE IF EXISTS " + dbName)
	if err := admin.Exec("CREATE DATABASE " + dbName).Error; err != nil {
		t.Fatalf("cannot create test database: %v", err)
	}
	db, err := gorm.Open(postgres.Open(dsn(dbName)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	if err := db.AutoMigrate(
		&domain.Organization{},
		&domain.User{},
		&domain.TaskSpace{},
		&domain.TaskFolder{},
		&domain.TaskList{},
		&domain.Item{},
		&domain.Doc{},
		&domain.DocTab{},
		&domain.DocVersion{},
		&domain.DocPage{},
		&domain.DocPagePoint{},
		&domain.DocPointMessage{},
		&domain.DocPointMessageFile{},
		&domain.DocShareResponder{},
		&domain.DocSection{},
		&domain.Decision{},
		&domain.DecisionLink{},
		&domain.ReportProject{},
		&domain.OrgSkill{},
		&domain.OrgSkillVersion{},
	); err != nil {
		t.Fatal(err)
	}
	repository.EnsureDecisionLinkIndexes(db)

	user := &domain.User{Username: "alice", Name: "Alice Builder"}
	user.ID = "u-alice"
	if err := db.Create(user).Error; err != nil {
		t.Fatal(err)
	}
	for _, s := range []struct{ id, org, name string }{
		{"sp-acme-1", "org-acme", "Core"},
		{"sp-acme-2", "org-acme", "Web"},
		{"sp-other-1", "org-other", "Other"},
	} {
		sp := &domain.TaskSpace{OrgID: s.org, Name: s.name, Key: "ac", Rank: "0.5"}
		sp.ID = s.id
		if err := db.Create(sp).Error; err != nil {
			t.Fatal(err)
		}
	}
	for _, l := range []struct{ id, sp, name string }{
		{"list-acme", "sp-acme-1", "Tasks"},
		{"list-other", "sp-other-1", "Tasks"},
	} {
		list := &domain.TaskList{SpaceID: l.sp, Name: l.name, Rank: "0.5"}
		list.ID = l.id
		if err := db.Create(list).Error; err != nil {
			t.Fatal(err)
		}
	}

	cleanup := func() {
		if inner, _ := db.DB(); inner != nil {
			inner.Close()
		}
		admin.Exec("DROP DATABASE IF EXISTS " + dbName)
		if a, _ := admin.DB(); a != nil {
			a.Close()
		}
	}
	return db, cleanup
}

func TestOrgSkillLifecycleVersioningAndLiveDecisionHeadResolution(t *testing.T) {
	db, cleanup := orgSkillDB(t)
	defer cleanup()

	docSvc := NewDocService(repository.NewDocRepository(db))
	skillSvc := NewOrgSkillService(repository.NewOrgSkillRepository(db))

	d1, err := docSvc.AddDecision("org-acme", domain.DocOwnerList, "list-acme", "u-alice", "", "", domain.DecisionRequest{
		Title:  "Require backup before schema change",
		Body:   "Capture a snapshot in the same transaction.",
		Origin: "doc",
	})
	if err != nil {
		t.Fatal(err)
	}
	dOtherOrg, err := docSvc.AddDecision("org-other", domain.DocOwnerList, "list-other", "u-alice", "", "", domain.DecisionRequest{
		Title:  "Secret other org rule",
		Body:   "Never leak across organizations.",
		Origin: "doc",
	})
	if err != nil {
		t.Fatal(err)
	}

	// Cross-org decision must be rejected on create.
	if _, err := skillSvc.Create("org-acme", "u-alice", domain.CreateOrgSkillRequest{
		Slug:        "supabase-safe-change",
		Name:        "Safe DB Change",
		Description: "Safely mutate database tables.",
		Body:        "# Steps\n\n1. Backup first.",
		DecisionIDs: []string{dOtherOrg.ID},
	}); !errors.Is(err, ErrOrgSkillInvalidDecision) {
		t.Fatalf("expected ErrOrgSkillInvalidDecision for cross-org decision, got %v", err)
	}

	// Cross-org space must be rejected on create.
	if _, err := skillSvc.Create("org-acme", "u-alice", domain.CreateOrgSkillRequest{
		Slug:        "supabase-safe-change",
		Name:        "Safe DB Change",
		Description: "Safely mutate database tables.",
		Body:        "# Steps\n\n1. Backup first.",
		SpaceID:     "sp-other-1",
	}); !errors.Is(err, ErrOrgSkillInvalidSpace) {
		t.Fatalf("expected ErrOrgSkillInvalidSpace for cross-org space, got %v", err)
	}

	created, err := skillSvc.Create("org-acme", "u-alice", domain.CreateOrgSkillRequest{
		Slug:        "supabase-safe-change",
		Name:        "Safe DB Change",
		Description: "Safely mutate database tables.",
		Body:        "# Steps\n\n1. Backup first.",
		SpaceID:     "sp-acme-1",
		DecisionIDs: []string{d1.ID},
		Files: []domain.OrgSkillFile{
			{Path: "scripts/check.sh", Content: "#!/usr/bin/env bash\necho ok\n"},
			{Path: "references/guide.md", Content: "# Guide\n"},
		},
		ChangeNote: "Initial release",
	})
	if err != nil {
		t.Fatalf("unexpected create error: %v", err)
	}
	if created.Version != 1 || created.EffectiveVersion != 1 {
		t.Fatalf("expected v1, got version=%d effective=%d", created.Version, created.EffectiveVersion)
	}
	if !strings.Contains(created.RenderedMarkdown, "Require backup before schema change") {
		t.Fatalf("expected resolved decision title in rendered markdown:\n%s", created.RenderedMarkdown)
	}
	if !strings.Contains(created.RenderedMarkdown, "<!-- supabase-safe-change v1 sha256:"+created.RenderedSHA256+" -->") {
		t.Fatalf("expected version+sha256 marker in rendered markdown:\n%s", created.RenderedMarkdown)
	}

	// Duplicate slug in same org must be rejected.
	if _, err := skillSvc.Create("org-acme", "u-alice", domain.CreateOrgSkillRequest{
		Slug:        "supabase-safe-change",
		Name:        "Duplicate",
		Description: "Desc",
		Body:        "Body",
	}); !errors.Is(err, repository.ErrOrgSkillSlugTaken) {
		t.Fatalf("expected ErrOrgSkillSlugTaken, got %v", err)
	}

	// Superseding the referenced decision updates renderedSha256 and renderedMarkdown live without bumping skill version.
	d2, err := docSvc.AddDecision("org-acme", domain.DocOwnerList, "list-acme", "u-alice", "", "", domain.DecisionRequest{
		Title:      "Require backup and restore script before schema change",
		Body:       "Include both apply.sql and restore.sql.",
		Origin:     "doc",
		Supersedes: d1.ID,
	})
	if err != nil {
		t.Fatal(err)
	}
	afterSupersede, err := skillSvc.Get("org-acme", "supabase-safe-change", 0)
	if err != nil {
		t.Fatal(err)
	}
	if afterSupersede.RenderedSHA256 == created.RenderedSHA256 {
		t.Fatalf("expected renderedSha256 to change when referenced decision was superseded")
	}
	if len(afterSupersede.ResolvedDecisions) != 1 || afterSupersede.ResolvedDecisions[0].ID != d2.ID || !afterSupersede.ResolvedDecisions[0].Superseded {
		t.Fatalf("expected active superseding decision %s, got %+v", d2.ID, afterSupersede.ResolvedDecisions)
	}
	if !strings.Contains(afterSupersede.RenderedMarkdown, "Include both apply.sql and restore.sql.") {
		t.Fatalf("expected superseding decision body in rendered markdown:\n%s", afterSupersede.RenderedMarkdown)
	}

	// Updating body creates v2 while preserving v1 immutable snapshot.
	newBody := "# Steps\n\n1. Backup first.\n2. Verify restore."
	updated, err := skillSvc.Update("org-acme", "supabase-safe-change", "u-alice", domain.UpdateOrgSkillRequest{
		Body:       &newBody,
		ChangeNote: "Add restore check",
	})
	if err != nil {
		t.Fatal(err)
	}
	if updated.Version != 2 || len(updated.Versions) != 2 {
		t.Fatalf("expected v2 with 2 version rows, got v%d len=%d", updated.Version, len(updated.Versions))
	}

	v1Snap, err := skillSvc.Get("org-acme", "supabase-safe-change", 1)
	if err != nil {
		t.Fatal(err)
	}
	if v1Snap.EffectiveVersion != 1 || !strings.Contains(v1Snap.Body, "1. Backup first.") || strings.Contains(v1Snap.Body, "Verify restore.") {
		t.Fatalf("expected immutable v1 snapshot, got %+v", v1Snap)
	}

	// Toggling enabled=false hides from default List, shows in includeDisabled=true, and does not bump version.
	disabled := false
	toggled, err := skillSvc.Update("org-acme", "supabase-safe-change", "u-alice", domain.UpdateOrgSkillRequest{
		Enabled: &disabled,
	})
	if err != nil {
		t.Fatal(err)
	}
	if toggled.Enabled || toggled.Version != 2 {
		t.Fatalf("expected disabled=false at v2, got enabled=%v v%d", toggled.Enabled, toggled.Version)
	}
	activeList, err := skillSvc.List("org-acme", "", false)
	if err != nil || len(activeList) != 0 {
		t.Fatalf("expected 0 active skills, got %d (%v)", len(activeList), err)
	}
	allList, err := skillSvc.List("org-acme", "", true)
	if err != nil || len(allList) != 1 {
		t.Fatalf("expected 1 skill with includeDisabled=true, got %d (%v)", len(allList), err)
	}

	// Re-enable and check space scoping in List and ContextSkills.
	enabled := true
	if _, err := skillSvc.Update("org-acme", "supabase-safe-change", "u-alice", domain.UpdateOrgSkillRequest{
		Enabled: &enabled,
	}); err != nil {
		t.Fatal(err)
	}
	if _, err := skillSvc.Create("org-acme", "u-alice", domain.CreateOrgSkillRequest{
		Slug:        "org-wide-checklist",
		Name:        "Org Wide Checklist",
		Description: "Applies to every space.",
		Body:        "# Checklist",
	}); err != nil {
		t.Fatal(err)
	}

	sp1Skills, err := skillSvc.ContextSkills("org-acme", "sp-acme-1")
	if err != nil || len(sp1Skills) != 2 {
		t.Fatalf("expected 2 skills (org-wide + sp-acme-1), got %d (%v)", len(sp1Skills), err)
	}
	sp2Skills, err := skillSvc.ContextSkills("org-acme", "sp-acme-2")
	if err != nil || len(sp2Skills) != 1 || sp2Skills[0].Slug != "org-wide-checklist" {
		t.Fatalf("expected only org-wide skill for sp-acme-2, got %+v (%v)", sp2Skills, err)
	}

	// Cross-org access returns ErrOrgSkillNotFound.
	if _, err := skillSvc.Get("org-other", "supabase-safe-change", 0); !errors.Is(err, repository.ErrOrgSkillNotFound) {
		t.Fatalf("expected ErrOrgSkillNotFound cross-org, got %v", err)
	}
	if err := skillSvc.Delete("org-other", "supabase-safe-change"); !errors.Is(err, repository.ErrOrgSkillNotFound) {
		t.Fatalf("expected ErrOrgSkillNotFound on cross-org delete, got %v", err)
	}

	// Same-org delete removes skill and its versions.
	if err := skillSvc.Delete("org-acme", "supabase-safe-change"); err != nil {
		t.Fatal(err)
	}
	if _, err := skillSvc.Get("org-acme", "supabase-safe-change", 0); !errors.Is(err, repository.ErrOrgSkillNotFound) {
		t.Fatalf("expected deleted skill to return not found, got %v", err)
	}
}
