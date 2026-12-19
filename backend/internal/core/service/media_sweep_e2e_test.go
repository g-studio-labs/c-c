package service

import (
	"context"
	"fmt"
	"slices"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/adapters/mediastore"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"
)

func mediaSweepE2EDB(t *testing.T) *gorm.DB {
	t.Helper()
	if repository.GetEnv("DB_HOST", "") == "" {
		t.Skip("no database configured")
	}
	dsn := func(name string) string {
		return fmt.Sprintf("host=%s port=%s user=%s password=%s dbname=%s sslmode=%s",
			repository.GetEnv("DB_HOST", "localhost"), repository.GetEnv("DB_PORT", "5432"),
			repository.GetEnv("DB_USER", "postgres"), repository.GetEnv("DB_PASSWORD", ""), name, repository.GetEnv("DB_SSLMODE", "disable"))
	}
	admin, err := gorm.Open(postgres.Open(dsn(repository.GetEnv("DB_NAME", "postgres"))), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatalf("DB_HOST is set but the database does not answer (a skipped test is not a green one): %v", err)
	}
	name := fmt.Sprintf("cac_test_mediasweep_e2e_%d", time.Now().UnixNano())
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
		&domain.User{},
		&domain.Item{}, &domain.ItemComment{}, &domain.ItemAttachment{},
		&domain.Doc{}, &domain.DocTab{}, &domain.DocVersion{}, &domain.DocAttachment{},
		&domain.DocPage{}, &domain.DocPageVersion{}, &domain.DocSection{},
		&domain.DocPagePoint{}, &domain.DocPointMessage{}, &domain.DocPointMessageFile{},
		&domain.Decision{}, &domain.DecisionLink{},
		&domain.Note{}, &domain.NoteAttachment{}, &domain.NoteRevision{},
		&domain.ChatMessage{}, &domain.ChatAttachment{},
		&domain.DMMessage{}, &domain.DMAttachment{},
		&domain.CallMessage{},
		&domain.Post{}, &domain.PostComment{}, &domain.PostAttachment{},
		&domain.Incident{}, &domain.Request{}, &domain.RequestVersion{},
		&domain.Goal{}, &domain.GoalEntry{}, &domain.RepoDoc{},
		&domain.Collection{}, &domain.CollectionNode{},
		&domain.ActionRecord{}, &domain.AuthorityRule{},
		&domain.SpaceSource{}, &domain.ProvisioningRequest{},
		&domain.ServerTemplate{}, &domain.ServerTemplateVersion{}, &domain.ServerConfigVersion{},
		&domain.GraphLink{}, &domain.ExternalRef{},
	); err != nil {
		t.Fatal(err)
	}
	return db
}

// End-to-end guarantee for Decision 0528aa76 #3:
// Upload doc/page/note attachments -> edit bodies removing inline citations so
// old bodies move into DocVersion/DocPageVersion/NoteRevision and trigger
// pruneUncited/dropRemovedAttachments -> advance clock >30d -> Sweep(Delete:true)
// preserves every blob cited in retained history, and restoring a doc/page
// version un-deletes the attachment row so serving works again.
func TestMediaSweeperEndToEndPreservesDocAndNoteRevisionProxyAttachments(t *testing.T) {
	db := mediaSweepE2EDB(t)
	docRepo := repository.NewDocRepository(db)
	noteRepo := repository.NewNoteRepository(db)
	docSvc := NewDocService(docRepo)
	noteSvc := NewNoteService(noteRepo)

	for _, u := range []domain.User{
		{BaseModel: domain.BaseModel{ID: "u-1"}, Username: "ana", Password: "x"},
		{BaseModel: domain.BaseModel{ID: "u-2"}, Username: "bea", Password: "x"},
	} {
		if err := db.Create(&u).Error; err != nil {
			t.Fatal(err)
		}
	}

	// 1. Doc tab attachment -> u-1 saves with image -> u-2 edits removing image (creates DocVersion with image + pruneUncited).
	tabDoc, err := docSvc.SaveTab("org-1", domain.DocOwnerSpace, "sp-1", domain.DocOverview, "initial", "u-1", nil)
	if err != nil {
		t.Fatal(err)
	}
	tabAtt := &domain.DocAttachment{
		BaseModel: domain.BaseModel{ID: "att-tab-1"},
		DocID:     tabDoc.ID,
		Path:      "docs/" + tabDoc.ID + "/tab.webp",
	}
	tabAtt.URL = domain.DocAttachmentRef(tabDoc.ID, tabAtt.ID)
	if err := docSvc.AddAttachment(tabAtt); err != nil {
		t.Fatal(err)
	}
	tabHash := func() *string {
		tabs, err := docSvc.Tabs(tabDoc.ID)
		if err != nil {
			t.Fatal(err)
		}
		for _, tb := range tabs {
			if tb.Key == domain.DocOverview {
				h := tb.BodyHash
				return &h
			}
		}
		t.Fatal("overview tab not found")
		return nil
	}
	if _, err := docSvc.SaveTab("org-1", domain.DocOwnerSpace, "sp-1", domain.DocOverview, "![tab]("+tabAtt.URL+")", "u-1", tabHash()); err != nil {
		t.Fatal(err)
	}
	// A different author (or >10m session gap) ensures DocVersion records the image-bearing body instead of merging into "initial".
	if _, err := docSvc.SaveTab("org-1", domain.DocOwnerSpace, "sp-1", domain.DocOverview, "image removed", "u-2", tabHash()); err != nil {
		t.Fatal(err)
	}
	// Soft-deleted from current attachment list, while DocVersion keeps the proxy URL.
	if atts, err := docSvc.Attachments(tabDoc.ID); err != nil || len(atts) != 0 {
		t.Fatalf("expected 0 live doc attachments after pruneUncited, got %d (%v)", len(atts), err)
	}

	// 2. Doc page attachment -> u-1 saves page with image -> u-2 edits removing image (creates DocPageVersion + pruneUncited).
	page, err := docSvc.CreatePage("org-1", domain.DocOwnerSpace, "sp-1", domain.CreateDocPageRequest{Title: "Runbook", Body: "start"}, "u-1")
	if err != nil {
		t.Fatal(err)
	}
	pageAtt := &domain.DocAttachment{
		BaseModel: domain.BaseModel{ID: "att-page-1"},
		DocID:     tabDoc.ID,
		Path:      "docs/" + tabDoc.ID + "/page.webp",
	}
	pageAtt.URL = domain.DocAttachmentRef(tabDoc.ID, pageAtt.ID)
	if err := docSvc.AddAttachment(pageAtt); err != nil {
		t.Fatal(err)
	}
	withImg := "![page](" + pageAtt.URL + ")"
	savedPage, err := docSvc.SavePage(domain.DocOwnerSpace, "sp-1", page.ID, domain.SaveDocPageRequest{Body: &withImg, BaseHash: &page.BodyHash}, "u-1")
	if err != nil {
		t.Fatal(err)
	}
	withoutImg := "page image removed"
	if _, err := docSvc.SavePage(domain.DocOwnerSpace, "sp-1", page.ID, domain.SaveDocPageRequest{Body: &withoutImg, BaseHash: &savedPage.BodyHash}, "u-2"); err != nil {
		t.Fatal(err)
	}

	// 3. Note attachment -> save note with image -> update removing image (creates NoteRevision + dropRemovedAttachments).
	note, err := noteSvc.Create("u-1", domain.CreateNoteRequest{Title: "Scratch"})
	if err != nil {
		t.Fatal(err)
	}
	noteAtt := &domain.NoteAttachment{
		NoteID: note.ID,
		Path:   "notes/" + note.ID + "/pic.webp",
	}
	if err := noteSvc.AddAttachment(noteAtt); err != nil {
		t.Fatal(err)
	}
	noteAtt.URL = domain.NoteAttachmentRef(note.ID, noteAtt.ID)
	noteWithImg := "![note](" + noteAtt.URL + ")"
	res1, err := noteSvc.Update(note.ID, "u-1", domain.UpdateNoteRequest{Body: &noteWithImg})
	if err != nil {
		t.Fatal(err)
	}
	noteWithoutImg := "note image removed"
	if _, err := noteSvc.Update(note.ID, "u-1", domain.UpdateNoteRequest{Body: &noteWithoutImg, BaseHash: &res1.Note.BodyHash}); err != nil {
		t.Fatal(err)
	}
	if atts, err := noteSvc.Attachments(note.ID); err != nil || len(atts) != 0 {
		t.Fatalf("expected 0 live note attachments after dropRemovedAttachments, got %d (%v)", len(atts), err)
	}

	// 4. Advance clock >30 days and run Sweep(Delete: true).
	now := time.Now().Add(45 * 24 * time.Hour)
	oldTime := now.Add(-40 * 24 * time.Hour)
	store := &fakeMediaObjectStore{
		enabled: true,
		objects: map[string]mediastore.ObjectInfo{
			tabAtt.Path:            {Key: tabAtt.Path, LastModified: oldTime, Size: 1000},
			pageAtt.Path:           {Key: pageAtt.Path, LastModified: oldTime, Size: 2000},
			noteAtt.Path:           {Key: noteAtt.Path, LastModified: oldTime, Size: 3000},
			"docs/d-x/orphan.webp": {Key: "docs/d-x/orphan.webp", LastModified: oldTime, Size: 4000},
		},
	}

	sweeper := NewMediaSweeperService(store, repository.NewMediaSweepRepository(db))
	report, err := sweeper.Sweep(context.Background(), MediaSweepOptions{
		Delete: true,
		Now:    func() time.Time { return now },
	})
	if err != nil {
		t.Fatalf("Sweep failed: %v", err)
	}
	if report.DeletedCount != 1 || report.DeletedBytes != 4000 || !slices.Equal(store.deleted, []string{"docs/d-x/orphan.webp"}) {
		t.Fatalf("unexpected sweep deletions: report=%+v deleted=%v", report, store.deleted)
	}
	for _, kept := range []string{tabAtt.Path, pageAtt.Path, noteAtt.Path} {
		if _, ok := store.objects[kept]; !ok {
			t.Fatalf("blob %q cited in revision history was deleted!", kept)
		}
	}

	// 5. Restoring the historical DocVersion and DocPageVersion restores FindAttachment (no 404).
	tabVers, err := docSvc.Versions(tabDoc.ID, domain.DocOverview)
	if err != nil || len(tabVers) == 0 {
		t.Fatalf("expected DocVersion entries, got %d (%v)", len(tabVers), err)
	}
	if _, err := docSvc.Restore("org-1", domain.DocOwnerSpace, "sp-1", tabDoc.ID, tabVers[0].ID, "u-1"); err != nil {
		t.Fatalf("Restore doc version failed: %v", err)
	}
	if _, err := docSvc.FindAttachment(tabAtt.ID); err != nil {
		t.Fatalf("FindAttachment after DocVersion restore failed (would 404): %v", err)
	}

	pageVers, err := docSvc.PageVersions(domain.DocOwnerSpace, "sp-1", page.ID)
	if err != nil || len(pageVers) == 0 {
		t.Fatalf("expected DocPageVersion entries, got %d (%v)", len(pageVers), err)
	}
	if _, err := docSvc.RestorePageVersion(domain.DocOwnerSpace, "sp-1", page.ID, pageVers[0].ID, "u-1"); err != nil {
		t.Fatalf("RestorePageVersion failed: %v", err)
	}
	if _, err := docSvc.FindAttachment(pageAtt.ID); err != nil {
		t.Fatalf("FindAttachment after DocPageVersion restore failed (would 404): %v", err)
	}

	// 6. Manual re-citation via SaveTab and SavePage (e.g. Cmd+Z undo or copy-paste from diff)
	// un-deletes soft-deleted DocAttachments without calling Restore.
	if _, err := docSvc.SaveTab("org-1", domain.DocOwnerSpace, "sp-1", domain.DocOverview, "removed again", "u-1", tabHash()); err != nil {
		t.Fatal(err)
	}
	if atts, err := docSvc.Attachments(tabDoc.ID); err != nil || len(atts) != 1 {
		// pageAtt is still live on the page; tabAtt should now be soft-deleted again.
		t.Fatalf("expected 1 live attachment (pageAtt) after removing tabAtt again, got %d (%v)", len(atts), err)
	}
	if _, err := docSvc.SaveTab("org-1", domain.DocOwnerSpace, "sp-1", domain.DocOverview, "undo: !["+tabAtt.URL+"]("+tabAtt.URL+")", "u-1", tabHash()); err != nil {
		t.Fatal(err)
	}
	if _, err := docSvc.FindAttachment(tabAtt.ID); err != nil {
		t.Fatalf("FindAttachment after SaveTab re-citation failed (would 404): %v", err)
	}
	pageAfterRestore, err := docSvc.GetPage(domain.DocOwnerSpace, "sp-1", page.ID)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := docSvc.SavePage(domain.DocOwnerSpace, "sp-1", page.ID, domain.SaveDocPageRequest{Body: &withoutImg, BaseHash: &pageAfterRestore.Page.BodyHash}, "u-1"); err != nil {
		t.Fatal(err)
	}
	pageAfterDrop, err := docSvc.GetPage(domain.DocOwnerSpace, "sp-1", page.ID)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := docSvc.SavePage(domain.DocOwnerSpace, "sp-1", page.ID, domain.SaveDocPageRequest{Body: &withImg, BaseHash: &pageAfterDrop.Page.BodyHash}, "u-1"); err != nil {
		t.Fatal(err)
	}
	if _, err := docSvc.FindAttachment(pageAtt.ID); err != nil {
		t.Fatalf("FindAttachment after SavePage re-citation failed (would 404): %v", err)
	}

	// 7. Restoring a NoteRevision body via NoteService.Update (the only restore path for notes)
	// un-deletes the soft-deleted NoteAttachment so RawAttachment serves it again.
	var noteRev domain.NoteRevision
	if err := db.Where("note_id = ? AND body LIKE ?", note.ID, "%"+noteAtt.ID+"%").First(&noteRev).Error; err != nil {
		t.Fatalf("expected NoteRevision citing noteAtt: %v", err)
	}
	curNote, err := noteSvc.Get(note.ID, "u-1")
	if err != nil {
		t.Fatal(err)
	}
	if _, err := noteSvc.Update(note.ID, "u-1", domain.UpdateNoteRequest{Body: &noteRev.Body, BaseHash: &curNote.BodyHash}); err != nil {
		t.Fatalf("Update restoring NoteRevision failed: %v", err)
	}
	if _, err := noteSvc.FindAttachment(noteAtt.ID); err != nil {
		t.Fatalf("FindAttachment after NoteRevision restore via Update failed (would 404): %v", err)
	}

	// 8. Conflict edit on a Note re-citing a soft-deleted attachment also un-deletes it on prev.ID.
	curNote, err = noteSvc.Get(note.ID, "u-1")
	if err != nil {
		t.Fatal(err)
	}
	if _, err := noteSvc.Update(note.ID, "u-1", domain.UpdateNoteRequest{Body: &noteWithoutImg, BaseHash: &curNote.BodyHash}); err != nil {
		t.Fatal(err)
	}
	if atts, err := noteSvc.Attachments(note.ID); err != nil || len(atts) != 0 {
		t.Fatalf("expected 0 live note attachments after second removal, got %d (%v)", len(atts), err)
	}
	staleHash := "stale-hash"
	conflictRes, err := noteSvc.Update(note.ID, "u-1", domain.UpdateNoteRequest{Body: &noteWithImg, BaseHash: &staleHash})
	if err != nil || conflictRes.Conflict == nil {
		t.Fatalf("expected conflict note creation, got res=%+v err=%v", conflictRes, err)
	}
	if _, err := noteSvc.FindAttachment(noteAtt.ID); err != nil {
		t.Fatalf("FindAttachment after conflict note re-citation failed (would 404): %v", err)
	}
}
