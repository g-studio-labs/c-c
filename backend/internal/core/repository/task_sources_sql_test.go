package repository

import (
	"fmt"
	"strings"
	"testing"
	"time"

	"github.com/google/uuid"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

func taskSourcesSQLDB(t *testing.T, dbName string) *gorm.DB {
	t.Helper()
	if GetEnv("DB_HOST", "") == "" {
		t.Skip("no database configured")
	}
	dsn := func(name string) string {
		return fmt.Sprintf("host=%s port=%s user=%s password=%s dbname=%s sslmode=%s",
			GetEnv("DB_HOST", "localhost"), GetEnv("DB_PORT", "5432"),
			GetEnv("DB_USER", "postgres"), GetEnv("DB_PASSWORD", ""),
			name, GetEnv("DB_SSLMODE", "disable"))
	}
	admin, err := gorm.Open(postgres.Open(dsn(GetEnv("DB_NAME", "cac"))), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatalf("DB_HOST is set but the database does not answer: %v", err)
	}
	admin.Exec("DROP DATABASE IF EXISTS " + dbName)
	if err := admin.Exec("CREATE DATABASE " + dbName).Error; err != nil {
		t.Fatalf("DB_HOST is set but a throwaway database cannot be created: %v", err)
	}
	adminSQL, _ := admin.DB()
	db, err := gorm.Open(postgres.Open(dsn(dbName)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if inner, _ := db.DB(); inner != nil {
			inner.Close()
		}
		admin.Exec("DROP DATABASE IF EXISTS " + dbName)
		adminSQL.Close()
	})
	if err := db.AutoMigrate(
		&domain.User{}, &domain.OrgMembership{}, &domain.ReportProject{},
		&domain.TaskSpace{}, &domain.TaskFolder{}, &domain.TaskList{},
		&domain.Item{}, &domain.ItemComment{}, &domain.ItemAttachment{},
		&domain.Doc{}, &domain.DocTab{}, &domain.DocVersion{}, &domain.DocAttachment{},
		&domain.DocPage{}, &domain.DocPagePoint{}, &domain.DocPointMessage{}, &domain.DocPointMessageFile{}, &domain.DocShareResponder{}, &domain.DocPageVersion{}, &domain.DocSection{},
		&domain.Decision{}, &domain.DecisionLink{}, &domain.GraphLink{}, &domain.ExternalRef{},
		&domain.GitHubRepo{}, &domain.RepoDoc{},
	); err != nil {
		t.Fatal(err)
	}
	return db
}

func TestLoadTaskSourcesCollectsPagesTabsRepoDocsDecisionsAndAttachments(t *testing.T) {
	db := taskSourcesSQLDB(t, "cac_test_task_sources_all")
	docRepo := NewDocRepository(db)
	taskRepo := NewTaskRepository(db)

	user := &domain.User{BaseModel: domain.BaseModel{ID: "u-1"}, Username: "ada", Name: "Ada Lovelace"}
	mustCreate(t, db, user)

	sp := &domain.TaskSpace{BaseModel: domain.BaseModel{ID: uuid.NewString()}, OrgID: "org-1", Name: "Platform", Key: "plat"}
	mustCreate(t, db, sp)
	folder := &domain.TaskFolder{BaseModel: domain.BaseModel{ID: uuid.NewString()}, SpaceID: sp.ID, Name: "Core"}
	mustCreate(t, db, folder)
	list := &domain.TaskList{BaseModel: domain.BaseModel{ID: uuid.NewString()}, SpaceID: sp.ID, FolderID: &folder.ID, Name: "API"}
	mustCreate(t, db, list)

	// Linked doc page with a cited attachment and multiple sections.
	listDoc, err := docRepo.Patch("org-1", domain.DocOwnerList, list.ID, nil)
	if err != nil {
		t.Fatal(err)
	}
	pageAtt := &domain.DocAttachment{
		BaseModel:   domain.BaseModel{ID: uuid.NewString()},
		DocID:       listDoc.ID,
		URL:         "/api/v1/docs/" + listDoc.ID + "/attachments/placeholder/raw",
		Path:        "docs/spec.pdf",
		FileName:    "spec.pdf",
		ContentType: "application/pdf",
		Bytes:       2048,
		UploadedBy:  user.ID,
	}
	pageAtt.URL = domain.DocAttachmentRef(listDoc.ID, pageAtt.ID)
	mustCreate(t, db, pageAtt)

	pageBody := "# Auth Spec\nOverview text.\n## Token Refresh\nRotate refresh tokens every hour.\nSee ![spec](" + pageAtt.URL + ").\n## Rate Limits\n100 req/min."
	page, err := docRepo.CreatePage("org-1", domain.DocOwnerList, list.ID, domain.CreateDocPageRequest{
		Title: "Auth Architecture",
		Body:  pageBody,
	}, user.ID)
	if err != nil {
		t.Fatal(err)
	}

	// Linked space runbook tab.
	if _, err := docRepo.SaveTabRenaming("org-1", domain.DocOwnerSpace, sp.ID, domain.DocRunbook, "## Deploy\nRun helm upgrade.\n## Rollback\nHelm rollback.", user.ID, nil); err != nil {
		t.Fatal(err)
	}

	// Linked repo doc.
	ghRepo := &domain.GitHubRepo{
		BaseModel:  domain.BaseModel{ID: uuid.NewString()},
		OrgID:      "org-1",
		SpaceID:    sp.ID,
		RepoID:     42,
		FullName:   "acme/platform",
		DocsBranch: "main",
		ShowDocs:   true,
	}
	mustCreate(t, db, ghRepo)
	rd := &domain.RepoDoc{
		BaseModel: domain.BaseModel{ID: uuid.NewString()},
		OrgID:     "org-1",
		RepoID:    42,
		Path:      "docs/oauth.md",
		Title:     "OAuth Flow",
		BlobSha:   "sha-oauth-1",
		Body:      "# OAuth Flow\n## Scopes\nUse least privilege.",
	}
	mustCreate(t, db, rd)

	// Decisions: one superseded + replacement on list doc, one linked directly to task.
	oldDec, err := docRepo.AddDecision(&domain.Decision{
		DocID:     listDoc.ID,
		Title:     "Old auth scheme",
		Body:      "Deprecated",
		Origin:    domain.DecisionFromDoc,
		AuthorID:  user.ID,
		DecidedAt: time.Now().Add(-2 * time.Hour),
	})
	if err != nil {
		t.Fatal(err)
	}
	newDec, err := docRepo.AddDecision(&domain.Decision{
		DocID:        listDoc.ID,
		Title:        "Use OAuth2 PKCE",
		Body:         "Public clients cannot hold secrets.",
		Origin:       domain.DecisionFromDoc,
		AuthorID:     user.ID,
		DecidedAt:    time.Now().Add(-time.Hour),
		SupersedesID: oldDec.ID,
	})
	if err != nil {
		t.Fatal(err)
	}

	// Task citing page (#token-refresh), tab (runbook#deploy), and repoDoc (#scopes).
	task := &domain.Item{
		BaseModel: domain.BaseModel{ID: uuid.NewString()},
		OrgID:     "org-1",
		SpaceID:   sp.ID,
		ListID:    list.ID,
		Seq:       7,
		Title:     "Implement token refresh",
		Description: "Follow [Auth](/tasks?doc=list:" + list.ID + "&page=" + page.ID + "#token-refresh) and " +
			"[Repo](/docs?repoDoc=" + rd.ID + "#scopes).",
		Status: domain.ReportInProgress,
	}
	mustCreate(t, db, task)
	mustCreate(t, db, &domain.ItemComment{
		BaseModel: domain.BaseModel{ID: uuid.NewString()},
		ItemID:    task.ID,
		Body:      "Check [Runbook](/tasks?doc=space:" + sp.ID + "&tab=runbook&section=Deploy).",
	})
	mustCreate(t, db, &domain.DecisionLink{
		BaseModel:  domain.BaseModel{ID: uuid.NewString()},
		OrgID:      "org-1",
		DecisionID: oldDec.ID,
		TaskID:     &task.ID,
	})
	taskAtt := &domain.ItemAttachment{
		BaseModel:   domain.BaseModel{ID: uuid.NewString()},
		ItemID:      task.ID,
		Path:        "tasks/trace.log",
		FileName:    "trace.log",
		ContentType: "text/plain",
		Bytes:       512,
		UploadedBy:  user.ID,
	}
	mustCreate(t, db, taskAtt)

	res, err := taskRepo.LoadTaskSources(task.ID, domain.TaskSourceOptions{
		IncludeParent: true,
		IncludeBodies: true,
	})
	if err != nil {
		t.Fatalf("LoadTaskSources: %v", err)
	}
	if res.Ref != "plat-7" {
		t.Fatalf("ref = %q, want plat-7", res.Ref)
	}
	if len(res.Sources) != 3 {
		t.Fatalf("want 3 sources (page, tab, repoDoc), got %d: %+v", len(res.Sources), res.Sources)
	}

	byID := map[string]domain.TaskSourceItem{}
	for _, s := range res.Sources {
		byID[s.ID] = s
	}
	gotPage, ok := byID[page.ID]
	if !ok || gotPage.Kind != domain.TaskSourceDocPage || gotPage.CitedSection != "Token Refresh" {
		t.Fatalf("unexpected page source: %+v", gotPage)
	}
	if !strings.Contains(gotPage.RelevantText, "Rotate refresh tokens every hour") || gotPage.Version != 1 || gotPage.BodyHash == "" {
		t.Fatalf("unexpected page details: %+v", gotPage)
	}
	gotRepo, ok := byID[rd.ID]
	if !ok || gotRepo.Kind != domain.TaskSourceRepoDoc || gotRepo.CitedSection != "Scopes" || gotRepo.BodyHash != "sha-oauth-1" {
		t.Fatalf("unexpected repo source: %+v", gotRepo)
	}

	// Only active non-superseded decision should be present.
	if len(res.Decisions) != 1 || res.Decisions[0].ID != newDec.ID {
		t.Fatalf("want only active replacement decision %s, got %+v", newDec.ID, res.Decisions)
	}

	// Both task attachment and linked-page attachment should be present with proxy URLs.
	attIDs := map[string]domain.TaskSourceAttachment{}
	for _, a := range res.Attachments {
		attIDs[a.ID] = a
	}
	if len(attIDs) != 2 || attIDs[taskAtt.ID].DownloadURL == "" || attIDs[pageAtt.ID].DownloadURL == "" {
		t.Fatalf("unexpected attachments: %+v", res.Attachments)
	}
	if !strings.HasPrefix(attIDs[taskAtt.ID].DownloadURL, "/api/v1/tasks/") || !strings.HasPrefix(attIDs[pageAtt.ID].DownloadURL, "/api/v1/docs/") {
		t.Fatalf("expected relative proxy downloadUrls, got %+v", res.Attachments)
	}

	// includeBodies=false omits body & relevantText while keeping version/hash/sections.
	metaOnly, err := taskRepo.LoadTaskSources(task.ID, domain.TaskSourceOptions{
		IncludeParent: true,
		IncludeBodies: false,
	})
	if err != nil {
		t.Fatal(err)
	}
	for _, s := range metaOnly.Sources {
		if s.Body != "" || s.RelevantText != "" || s.BodyHash == "" {
			t.Fatalf("includeBodies=false leaked body or dropped hash: %+v", s)
		}
	}
}

func TestLoadTaskSourcesInheritsFromParentTask(t *testing.T) {
	db := taskSourcesSQLDB(t, "cac_test_task_sources_parent")
	docRepo := NewDocRepository(db)
	taskRepo := NewTaskRepository(db)

	sp := &domain.TaskSpace{BaseModel: domain.BaseModel{ID: uuid.NewString()}, OrgID: "org-1", Name: "Proteus", Key: "PROT"}
	mustCreate(t, db, sp)
	list := &domain.TaskList{BaseModel: domain.BaseModel{ID: uuid.NewString()}, SpaceID: sp.ID, Name: "Client"}
	mustCreate(t, db, list)

	parentPage, err := docRepo.CreatePage("org-1", domain.DocOwnerList, list.ID, domain.CreateDocPageRequest{
		Title: "Client Requirements",
		Body:  "# Billing\nInvoice weekly.",
	}, "u-1")
	if err != nil {
		t.Fatal(err)
	}
	childPage, err := docRepo.CreatePage("org-1", domain.DocOwnerList, list.ID, domain.CreateDocPageRequest{
		Title: "Invoice PDF Layout",
		Body:  "# Header\nShow tax ID.",
	}, "u-1")
	if err != nil {
		t.Fatal(err)
	}

	parent := &domain.Item{
		BaseModel:   domain.BaseModel{ID: uuid.NewString()},
		OrgID:       "org-1",
		SpaceID:     sp.ID,
		ListID:      list.ID,
		Seq:         1,
		Title:       "Billing Deliverable",
		Description: "Governing doc: [Reqs](/tasks?doc=list:" + list.ID + "&page=" + parentPage.ID + ")",
		Status:      domain.ReportInProgress,
	}
	mustCreate(t, db, parent)
	parentAtt := &domain.ItemAttachment{
		BaseModel: domain.BaseModel{ID: uuid.NewString()},
		ItemID:    parent.ID,
		Path:      "tasks/contract.pdf",
		FileName:  "contract.pdf",
	}
	mustCreate(t, db, parentAtt)

	child := &domain.Item{
		BaseModel:   domain.BaseModel{ID: uuid.NewString()},
		OrgID:       "org-1",
		SpaceID:     sp.ID,
		ListID:      list.ID,
		ParentID:    &parent.ID,
		Seq:         2,
		Title:       "Build invoice PDF",
		Description: "Layout: [Layout](/tasks?doc=list:" + list.ID + "&page=" + childPage.ID + ")",
		Status:      domain.ReportPending,
	}
	mustCreate(t, db, child)

	withParent, err := taskRepo.LoadTaskSources(child.ID, domain.TaskSourceOptions{IncludeParent: true, IncludeBodies: true})
	if err != nil {
		t.Fatal(err)
	}
	if withParent.ParentTaskID != parent.ID {
		t.Fatalf("parentTaskId = %q, want %q", withParent.ParentTaskID, parent.ID)
	}
	if len(withParent.Sources) != 2 {
		t.Fatalf("want 2 sources (child + inherited parent), got %d", len(withParent.Sources))
	}
	if withParent.Sources[0].ID != childPage.ID || withParent.Sources[0].Inherited {
		t.Fatalf("first source should be direct child page: %+v", withParent.Sources[0])
	}
	if withParent.Sources[1].ID != parentPage.ID || !withParent.Sources[1].Inherited || withParent.Sources[1].FromTaskID != parent.ID {
		t.Fatalf("second source should be inherited parent page: %+v", withParent.Sources[1])
	}
	if len(withParent.Attachments) != 1 || !withParent.Attachments[0].Inherited {
		t.Fatalf("expected inherited parent attachment, got %+v", withParent.Attachments)
	}

	withoutParent, err := taskRepo.LoadTaskSources(child.ID, domain.TaskSourceOptions{IncludeParent: false, IncludeBodies: true})
	if err != nil {
		t.Fatal(err)
	}
	if len(withoutParent.Sources) != 1 || withoutParent.Sources[0].ID != childPage.ID || len(withoutParent.Attachments) != 0 {
		t.Fatalf("includeParent=false should exclude parent sources/attachments: %+v", withoutParent)
	}
}

func TestLoadTaskSourcesDetectsChangedSources(t *testing.T) {
	db := taskSourcesSQLDB(t, "cac_test_task_sources_changed")
	docRepo := NewDocRepository(db)
	taskRepo := NewTaskRepository(db)

	sp := &domain.TaskSpace{BaseModel: domain.BaseModel{ID: uuid.NewString()}, OrgID: "org-1", Name: "Space"}
	mustCreate(t, db, sp)
	list := &domain.TaskList{BaseModel: domain.BaseModel{ID: uuid.NewString()}, SpaceID: sp.ID, Name: "List"}
	mustCreate(t, db, list)

	page, err := docRepo.CreatePage("org-1", domain.DocOwnerList, list.ID, domain.CreateDocPageRequest{
		Title: "API Contract",
		Body:  "# V1\nInitial body",
	}, "u-1")
	if err != nil {
		t.Fatal(err)
	}
	if _, err := docRepo.SaveTabRenaming("org-1", domain.DocOwnerSpace, sp.ID, domain.DocOverview, "# Overview\nStable", "u-1", nil); err != nil {
		t.Fatal(err)
	}

	task := &domain.Item{
		BaseModel:   domain.BaseModel{ID: uuid.NewString()},
		OrgID:       "org-1",
		SpaceID:     sp.ID,
		ListID:      list.ID,
		Title:       "Implement API",
		Description: "[Contract](/tasks?doc=list:" + list.ID + "&page=" + page.ID + ") and [Overview](/tasks?doc=space:" + sp.ID + "&tab=overview)",
		Status:      domain.ReportPending,
	}
	mustCreate(t, db, task)

	// Baseline read.
	initial, err := taskRepo.LoadTaskSources(task.ID, domain.TaskSourceOptions{IncludeParent: true, IncludeBodies: true})
	if err != nil {
		t.Fatal(err)
	}
	readAt := time.Now().Add(10 * time.Millisecond)
	known := map[string]string{}
	for _, s := range initial.Sources {
		known[s.ID] = s.BodyHash
	}

	// Unchanged when checked against readAt or known hashes.
	unchanged, err := taskRepo.LoadTaskSources(task.ID, domain.TaskSourceOptions{
		Since:         &readAt,
		KnownVersions: known,
		IncludeParent: true,
		IncludeBodies: true,
	})
	if err != nil {
		t.Fatal(err)
	}
	if unchanged.AnyChanged {
		t.Fatalf("expected anyChanged=false before edits, got true: %+v", unchanged.Sources)
	}

	// Edit page body (bump updated_at strictly after readAt).
	time.Sleep(25 * time.Millisecond)
	reloaded, err := docRepo.FindPage(page.DocID, page.ID)
	if err != nil {
		t.Fatal(err)
	}
	newBody := "# V2\nBreaking change"
	if err := docRepo.SavePage(reloaded, nil, &newBody, "u-2"); err != nil {
		t.Fatal(err)
	}

	// 1) Detected via since timestamp.
	bySince, err := taskRepo.LoadTaskSources(task.ID, domain.TaskSourceOptions{
		Since:         &readAt,
		IncludeParent: true,
		IncludeBodies: true,
	})
	if err != nil {
		t.Fatal(err)
	}
	if !bySince.AnyChanged {
		t.Fatal("expected anyChanged=true after page edit with since")
	}
	for _, s := range bySince.Sources {
		if s.ID == page.ID && !s.Changed {
			t.Fatal("edited page should have changed=true")
		}
		if s.ID != page.ID && s.Changed {
			t.Fatalf("unedited source %s should have changed=false", s.ID)
		}
	}

	// 2) Detected via knownVersions (old bodyHash).
	byHash, err := taskRepo.LoadTaskSources(task.ID, domain.TaskSourceOptions{
		KnownVersions: known,
		IncludeParent: true,
		IncludeBodies: true,
	})
	if err != nil {
		t.Fatal(err)
	}
	if !byHash.AnyChanged {
		t.Fatal("expected anyChanged=true after page edit with knownVersions")
	}
	for _, s := range byHash.Sources {
		if s.ID == page.ID && (!s.Changed || s.Version != 2) {
			t.Fatalf("edited page should have changed=true and version=2, got %+v", s)
		}
		if s.ID != page.ID && s.Changed {
			t.Fatalf("unedited source %s should have changed=false", s.ID)
		}
	}
}

func TestLoadTaskSourcesEnforcesCrossOrgIsolation(t *testing.T) {
	db := taskSourcesSQLDB(t, "cac_test_task_sources_isolation")
	docRepo := NewDocRepository(db)
	taskRepo := NewTaskRepository(db)

	sp1 := &domain.TaskSpace{BaseModel: domain.BaseModel{ID: uuid.NewString()}, OrgID: "org-1", Name: "Org1"}
	sp2 := &domain.TaskSpace{BaseModel: domain.BaseModel{ID: uuid.NewString()}, OrgID: "org-2", Name: "Org2"}
	mustCreate(t, db, sp1)
	mustCreate(t, db, sp2)
	l1 := &domain.TaskList{BaseModel: domain.BaseModel{ID: uuid.NewString()}, SpaceID: sp1.ID, Name: "L1"}
	l2 := &domain.TaskList{BaseModel: domain.BaseModel{ID: uuid.NewString()}, SpaceID: sp2.ID, Name: "L2"}
	mustCreate(t, db, l1)
	mustCreate(t, db, l2)

	foreignPage, err := docRepo.CreatePage("org-2", domain.DocOwnerList, l2.ID, domain.CreateDocPageRequest{
		Title: "Secret Org2 Page",
		Body:  "Confidential client secret",
	}, "u-2")
	if err != nil {
		t.Fatal(err)
	}
	if _, err := docRepo.SaveTabRenaming("org-2", domain.DocOwnerSpace, sp2.ID, domain.DocRunbook, "Secret runbook", "u-2", nil); err != nil {
		t.Fatal(err)
	}
	foreignDoc, _ := docRepo.Find(domain.DocOwnerList, l2.ID)
	foreignDec, err := docRepo.AddDecision(&domain.Decision{
		DocID:     foreignDoc.ID,
		Title:     "Secret Org2 Decision",
		Body:      "Never leak",
		Origin:    domain.DecisionFromDoc,
		AuthorID:  "u-2",
		DecidedAt: time.Now(),
	})
	if err != nil {
		t.Fatal(err)
	}
	foreignRD := &domain.RepoDoc{
		BaseModel: domain.BaseModel{ID: uuid.NewString()},
		OrgID:     "org-2",
		RepoID:    999,
		Path:      "SECRET.md",
		Title:     "Secret RepoDoc",
		BlobSha:   "sha-secret",
		Body:      "Secret repo body",
	}
	mustCreate(t, db, foreignRD)

	foreignParent := &domain.Item{
		BaseModel:   domain.BaseModel{ID: uuid.NewString()},
		OrgID:       "org-2",
		SpaceID:     sp2.ID,
		ListID:      l2.ID,
		Title:       "Foreign Parent",
		Description: "[Foreign](/tasks?doc=list:" + l2.ID + "&page=" + foreignPage.ID + ")",
		Status:      domain.ReportPending,
	}
	mustCreate(t, db, foreignParent)

	task := &domain.Item{
		BaseModel: domain.BaseModel{ID: uuid.NewString()},
		OrgID:     "org-1",
		SpaceID:   sp1.ID,
		ListID:    l1.ID,
		ParentID:  &foreignParent.ID,
		Title:     "Org1 task with forged cross-org links",
		Description: "[Page](/tasks?doc=list:" + l2.ID + "&page=" + foreignPage.ID + ") " +
			"[Tab](/tasks?doc=space:" + sp2.ID + "&tab=runbook) " +
			"[Repo](/docs?repoDoc=" + foreignRD.ID + ") " +
			"[Dec](/tasks?decision=" + foreignDec.ID + ")",
		Status: domain.ReportPending,
	}
	mustCreate(t, db, task)

	// Forged graph_links rows stamped with org-1 pointing to org-2 entities.
	mustCreate(t, db, &domain.GraphLink{
		ID:       uuid.NewString(),
		OrgID:    "org-1",
		FromKind: domain.EntityTask,
		FromID:   task.ID,
		Rel:      domain.RelMentions,
		ToKind:   domain.EntityPage,
		ToID:     foreignPage.ID,
		Source:   domain.LinkSourceManual,
	})
	mustCreate(t, db, &domain.GraphLink{
		ID:       uuid.NewString(),
		OrgID:    "org-1",
		FromKind: domain.EntityTask,
		FromID:   task.ID,
		Rel:      domain.RelRelatesTo,
		ToKind:   domain.EntityDecision,
		ToID:     foreignDec.ID,
		Source:   domain.LinkSourceManual,
	})

	res, err := taskRepo.LoadTaskSources(task.ID, domain.TaskSourceOptions{IncludeParent: true, IncludeBodies: true})
	if err != nil {
		t.Fatal(err)
	}
	if res.ParentTaskID != "" {
		t.Fatalf("foreign parent leaked into parentTaskId: %q", res.ParentTaskID)
	}
	if len(res.Sources) != 0 {
		t.Fatalf("cross-org source leaked: %+v", res.Sources)
	}
	if len(res.Decisions) != 0 {
		t.Fatalf("cross-org decision leaked: %+v", res.Decisions)
	}
	if len(res.Attachments) != 0 {
		t.Fatalf("cross-org attachment leaked: %+v", res.Attachments)
	}
}

func mustCreate(t *testing.T, db *gorm.DB, v any) {
	t.Helper()
	if err := db.Create(v).Error; err != nil {
		t.Fatal(err)
	}
}
