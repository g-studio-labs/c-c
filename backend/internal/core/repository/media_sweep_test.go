package repository

import (
	"context"
	"fmt"
	"slices"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"
)

func mediaSweepDB(t *testing.T) *gorm.DB {
	t.Helper()
	if GetEnv("DB_HOST", "") == "" {
		t.Skip("no database configured")
	}
	dsn := func(name string) string {
		return fmt.Sprintf("host=%s port=%s user=%s password=%s dbname=%s sslmode=%s",
			GetEnv("DB_HOST", "localhost"), GetEnv("DB_PORT", "5432"),
			GetEnv("DB_USER", "postgres"), GetEnv("DB_PASSWORD", ""), name, GetEnv("DB_SSLMODE", "disable"))
	}
	admin, err := gorm.Open(postgres.Open(dsn(GetEnv("DB_NAME", "postgres"))), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatalf("DB_HOST is set but the database does not answer (a skipped test is not a green one): %v", err)
	}
	name := fmt.Sprintf("cac_test_mediasweep_%d", time.Now().UnixNano())
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatalf("DB_HOST is set but a throwaway database cannot be created: %v", err)
	}
	adminSQL, _ := admin.DB()
	t.Cleanup(func() {
		admin.Exec("DROP DATABASE IF EXISTS " + name)
		adminSQL.Close()
	})

	db, err := gorm.Open(postgres.Open(dsn(name)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if inner, _ := db.DB(); inner != nil {
			inner.Close()
		}
	})
	if err := db.AutoMigrate(
		&domain.Item{}, &domain.ItemComment{}, &domain.ItemAttachment{},
		&domain.Doc{}, &domain.DocTab{}, &domain.DocVersion{}, &domain.DocAttachment{},
		&domain.DocPage{}, &domain.DocPageVersion{},
		&domain.DocPagePoint{}, &domain.DocPointMessage{}, &domain.DocPointMessageFile{},
		&domain.Note{}, &domain.NoteAttachment{}, &domain.NoteRevision{},
		&domain.ChatMessage{}, &domain.ChatAttachment{},
		&domain.DMMessage{}, &domain.DMAttachment{},
		&domain.CallMessage{},
		&domain.Post{}, &domain.PostComment{}, &domain.PostAttachment{},
		&domain.Decision{}, &domain.Incident{},
		&domain.Request{}, &domain.RequestVersion{},
		&domain.Goal{}, &domain.GoalEntry{},
		&domain.RepoDoc{},
		&domain.Collection{}, &domain.CollectionNode{},
		&domain.ActionRecord{}, &domain.AuthorityRule{},
		&domain.SpaceSource{}, &domain.ProvisioningRequest{},
		&domain.ServerTemplate{}, &domain.ServerTemplateVersion{}, &domain.ServerConfigVersion{},
	); err != nil {
		t.Fatal(err)
	}
	return db
}

func TestMediaSweepRepositoryLoadsAllSources(t *testing.T) {
	db := mediaSweepDB(t)
	repo := NewMediaSweepRepository(db)

	liveTaskAtt := domain.ItemAttachment{BaseModel: domain.BaseModel{ID: "att-live"}, ItemID: "t1", Path: "tasks/t1/live.webp"}
	deletedTaskAtt := domain.ItemAttachment{BaseModel: domain.BaseModel{ID: "att-del"}, ItemID: "t1", Path: "tasks/t1/deleted.webp"}
	deletedDocAtt := domain.DocAttachment{BaseModel: domain.BaseModel{ID: "att-doc-del"}, DocID: "d1", Path: "docs/d1/softdel.webp"}
	deletedNoteAtt := domain.NoteAttachment{BaseModel: domain.BaseModel{ID: "att-note-del"}, NoteID: "n1", Path: "notes/n1/softdel.webp"}
	for _, rec := range []any{&liveTaskAtt, &deletedTaskAtt, &deletedDocAtt, &deletedNoteAtt} {
		if err := db.Create(rec).Error; err != nil {
			t.Fatal(err)
		}
	}
	for _, rec := range []any{&deletedTaskAtt, &deletedDocAtt, &deletedNoteAtt} {
		if err := db.Delete(rec).Error; err != nil {
			t.Fatal(err)
		}
	}

	for _, rec := range []any{
		&domain.DocAttachment{BaseModel: domain.BaseModel{ID: "att-doc"}, DocID: "d1", Path: "docs/d1/a.webp", URL: "/api/v1/docs/d1/attachments/att-doc/raw"},
		&domain.NoteAttachment{BaseModel: domain.BaseModel{ID: "att-note"}, NoteID: "n1", Path: "notes/n1/b.png", URL: "/api/v1/notes/n1/attachments/att-note/raw"},
		&domain.ChatAttachment{BaseModel: domain.BaseModel{ID: "att-chat"}, SpaceID: "sp1", Path: "chat/sp1/c.webp", URL: "/api/v1/task-spaces/sp1/chat/attachments/att-chat/raw"},
		&domain.DMAttachment{BaseModel: domain.BaseModel{ID: "att-dm"}, ConversationID: "dm1", Path: "dm/dm1/d.webp", URL: "/api/v1/dm/dm1/attachments/att-dm/raw"},
		&domain.PostAttachment{BaseModel: domain.BaseModel{ID: "att-post"}, UploadedBy: "u1", Path: "posts/u1/e.webp"},
		&domain.DocPointMessage{ID: "pm1", OrgID: "o1", DocID: "d1", PageID: "p1", Seq: 1, CreatedAt: time.Now()},
		&domain.DocPointMessageFile{ID: "f1", MessageID: "pm1", DocID: "d1", Path: "docs/d1/responses/f.pdf", CreatedAt: time.Now()},
		&domain.Item{BaseModel: domain.BaseModel{ID: "t1"}, Title: "T", Description: "tasks/t1/body.webp", AcceptanceTest: "tasks/t1/acc.webp"},
		&domain.DocTab{BaseModel: domain.BaseModel{ID: "dt1"}, DocID: "d1", Key: domain.DocOverview, Body: "docs/d1/tab.webp"},
		&domain.DocVersion{BaseModel: domain.BaseModel{ID: "dv1"}, DocID: "d1", Key: domain.DocOverview, Body: "docs/d1/ver.webp"},
		&domain.DocPageVersion{BaseModel: domain.BaseModel{ID: "dpv1"}, PageID: "p1", Body: "docs/d1/pagever.webp"},
		&domain.NoteRevision{BaseModel: domain.BaseModel{ID: "nr1"}, NoteID: "n1", OwnerID: "u1", Body: "notes/n1/rev.webp"},
		&domain.Goal{BaseModel: domain.BaseModel{ID: "g1"}, OrgID: "o1", SpaceID: "sp1", Seq: 1, Title: "G", Objective: "docs/d1/goal.webp", OwnerUserID: "u1"},
		&domain.GoalEntry{BaseModel: domain.BaseModel{ID: "ge1"}, GoalID: "g1", Kind: domain.GoalEntryNote, Body: "docs/d1/goal-entry.webp"},
		&domain.RepoDoc{BaseModel: domain.BaseModel{ID: "rd1"}, OrgID: "o1", RepoID: 1, Path: "README.md", Title: "README", BlobSha: "sha1", Body: "docs/d1/repodoc.webp"},
		&domain.Collection{BaseModel: domain.BaseModel{ID: "c1"}, OwnerID: "u1", Name: "C", Description: "notes/n1/coll.webp"},
		&domain.CollectionNode{ID: "cn1", CollectionID: "c1", Type: domain.CollectionNodeRequest, Name: "N", Body: "tasks/t1/collnode.webp"},
		&domain.ActionRecord{BaseModel: domain.BaseModel{ID: "ar1"}, OrgID: "o1", Action: "a", Surface: "s", Summary: "chat/sp1/action.webp", ByID: "u1"},
		&domain.AuthorityRule{BaseModel: domain.BaseModel{ID: "aur1"}, OrgID: "o1", Action: "a", Surface: "s", OwnerKind: "org", Why: "docs/d1/rule.webp"},
		&domain.SpaceSource{ID: "ss1", OrgID: "o1", SpaceID: "sp1", Role: domain.SourceRules, System: domain.SystemCac, Ref: "docs/d1/source.webp"},
		&domain.ProvisioningRequest{BaseModel: domain.BaseModel{ID: "pr1"}, OrgID: "o1", ServerID: "srv1", Playbook: "pb", Risk: "low", Reason: "tasks/t1/prov.webp", RequestedBy: "u1", Source: "app", Status: "open"},
		&domain.ServerTemplate{BaseModel: domain.BaseModel{ID: "st1"}, OrgID: "o1", Name: "tpl", Description: "docs/d1/tpl.webp", CreatedBy: "u1"},
		&domain.ServerTemplateVersion{BaseModel: domain.BaseModel{ID: "stv1"}, TemplateID: "st1", Seq: 1, CreatedBy: "u1", Source: "app", Note: "docs/d1/tplv.webp"},
		&domain.ServerConfigVersion{BaseModel: domain.BaseModel{ID: "scv1"}, OrgID: "o1", ServerID: "srv1", Seq: 1, CreatedBy: "u1", Source: "app", Note: "docs/d1/cfgv.webp"},
	} {
		if err := db.Create(rec).Error; err != nil {
			t.Fatal(err)
		}
	}

	snap, err := repo.LoadMediaReferences(context.Background())
	if err != nil {
		t.Fatalf("LoadMediaReferences failed: %v", err)
	}

	var liveKeys []string
	for _, a := range snap.LiveAttachments {
		liveKeys = append(liveKeys, a.Key())
	}
	for _, want := range []string{
		"tasks/t1/live.webp",
		"docs/d1/a.webp",
		"notes/n1/b.png",
		"chat/sp1/c.webp",
		"dm/dm1/d.webp",
		"posts/u1/e.webp",
		"docs/d1/responses/f.pdf",
	} {
		if !slices.Contains(liveKeys, want) {
			t.Fatalf("missing live attachment %q in %v", want, liveKeys)
		}
	}
	for _, softDeleted := range []string{"tasks/t1/deleted.webp", "docs/d1/softdel.webp", "notes/n1/softdel.webp"} {
		if slices.Contains(liveKeys, softDeleted) {
			t.Fatalf("soft-deleted attachment %q should not be in LiveAttachments: %v", softDeleted, liveKeys)
		}
	}
	if snap.AllAttachmentsByID["att-del"] != "tasks/t1/deleted.webp" ||
		snap.AllAttachmentsByID["att-doc-del"] != "docs/d1/softdel.webp" ||
		snap.AllAttachmentsByID["att-note-del"] != "notes/n1/softdel.webp" {
		t.Fatalf("soft-deleted attachments missing from AllAttachmentsByID: %v", snap.AllAttachmentsByID)
	}
	for _, want := range []string{
		"tasks/t1/body.webp", "tasks/t1/acc.webp", "docs/d1/tab.webp",
		"docs/d1/goal.webp", "docs/d1/goal-entry.webp", "docs/d1/repodoc.webp",
		"notes/n1/coll.webp", "tasks/t1/collnode.webp", "chat/sp1/action.webp",
		"docs/d1/rule.webp", "docs/d1/source.webp", "tasks/t1/prov.webp",
		"docs/d1/tpl.webp", "docs/d1/tplv.webp", "docs/d1/cfgv.webp",
	} {
		if !slices.Contains(snap.Bodies, want) {
			t.Fatalf("missing body %q in %v", want, snap.Bodies)
		}
	}
	for _, want := range []string{"docs/d1/ver.webp", "docs/d1/pagever.webp", "notes/n1/rev.webp"} {
		if !slices.Contains(snap.RevisionBodies, want) {
			t.Fatalf("missing revision body %q in %v", want, snap.RevisionBodies)
		}
	}
}
