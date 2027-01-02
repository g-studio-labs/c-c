package http_test

import (
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"strings"
	"testing"

	"github.com/go-chi/chi/v5"
	"github.com/google/uuid"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	adapterhttp "github.com/guz-studio/cac/backend/internal/adapters/http"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

func taskDocPagesDB(t *testing.T) *gorm.DB {
	t.Helper()
	return namedTaskDB(t, "cac_test_task_doc_pages")
}

func namedTaskDB(t *testing.T, name string) *gorm.DB {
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
		t.Fatalf("DB_HOST is set but database does not answer: %v", err)
	}
	admin.Exec("DROP DATABASE IF EXISTS " + name)
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatalf("cannot create throwaway database: %v", err)
	}
	db, err := gorm.Open(postgres.Open(dsn(name)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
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
	if err := db.AutoMigrate(
		&domain.Organization{}, &domain.OrgMembership{}, &domain.User{},
		&domain.TaskSpace{}, &domain.TaskFolder{}, &domain.TaskList{},
		&domain.ReportProject{}, &domain.Item{}, &domain.ItemComment{},
		&domain.ItemAssignee{}, &domain.ItemAgentAssignee{}, &domain.TaskTag{}, &domain.TaskTagLink{},
		&domain.ItemAttachment{}, &domain.ItemBlock{}, &domain.ItemWatcher{}, &domain.TaskAgent{},
		&domain.PersonalAccessToken{}, &domain.GraphLink{}, &domain.ExternalRef{},
		&domain.TaskExternalKey{}, &domain.ReportImage{}, &domain.TelemetryEvent{}, &domain.TelemetryDevice{},
		&domain.GitHubRepo{}, &domain.TaskGitLink{}, &domain.Release{}, &domain.ReleaseCommit{}, &domain.CommitDirs{},
		&domain.Notification{}, &domain.NotificationPrefs{}, &domain.Server{},
		&domain.Doc{}, &domain.DocTab{}, &domain.DocVersion{}, &domain.Decision{}, &domain.DecisionLink{},
		&domain.DocAttachment{}, &domain.DocPage{}, &domain.DocPagePoint{}, &domain.DocPointMessage{},
		&domain.DocPointMessageFile{}, &domain.DocShareResponder{}, &domain.DocPageVersion{}, &domain.DocSection{},
		&domain.DocShare{}, &domain.Request{}, &domain.Incident{}, &domain.IncidentServer{},
		&domain.IncidentArea{}, &domain.IncidentCommit{}, &domain.IncidentGuard{},
	); err != nil {
		t.Fatal(err)
	}
	if err := repository.EnsureSearchIndexes(db); err != nil {
		t.Fatal(err)
	}
	if os.Getenv("INGEST_KEY_SECRET") == "" {
		os.Setenv("INGEST_KEY_SECRET", "e2e-fixed-secret")
	}
	return db
}

func TestTaskDocPageEndpointsAndBoundaries(t *testing.T) {
	db := taskDocPagesDB(t)
	r := chi.NewRouter()
	hub := events.NewHub()
	adapterhttp.InitTaskRoutes(db, r, hub, nil, nil)
	adapterhttp.InitReportRoutes(db, r, hub)
	srv := httptest.NewServer(r)
	defer srv.Close()

	org1 := &domain.Organization{Name: "Org One", Slug: "org-one"}
	org1.ID = uuid.NewString()
	org2 := &domain.Organization{Name: "Org Two", Slug: "org-two"}
	org2.ID = uuid.NewString()
	if err := db.Create([]*domain.Organization{org1, org2}).Error; err != nil {
		t.Fatal(err)
	}

	u1 := &domain.User{Username: "alice", Name: "Alice", Email: "alice@org1.test", Password: "x"}
	u1.ID = uuid.NewString()
	u2 := &domain.User{Username: "bob", Name: "Bob", Email: "bob@org2.test", Password: "x"}
	u2.ID = uuid.NewString()
	if err := db.Create([]*domain.User{u1, u2}).Error; err != nil {
		t.Fatal(err)
	}
	if err := db.Create([]*domain.OrgMembership{
		{OrgID: org1.ID, UserID: u1.ID, Role: domain.OrgRoleMember},
		{OrgID: org2.ID, UserID: u2.ID, Role: domain.OrgRoleMember},
	}).Error; err != nil {
		t.Fatal(err)
	}

	sp1 := &domain.TaskSpace{OrgID: org1.ID, Name: "Platform"}
	sp1.ID = uuid.NewString()
	sp2 := &domain.TaskSpace{OrgID: org2.ID, Name: "Secret Space"}
	sp2.ID = uuid.NewString()
	if err := db.Create([]*domain.TaskSpace{sp1, sp2}).Error; err != nil {
		t.Fatal(err)
	}
	l1 := &domain.TaskList{SpaceID: sp1.ID, Name: "Backend"}
	l1.ID = uuid.NewString()
	l2 := &domain.TaskList{SpaceID: sp2.ID, Name: "Secret List"}
	l2.ID = uuid.NewString()
	if err := db.Create([]*domain.TaskList{l1, l2}).Error; err != nil {
		t.Fatal(err)
	}

	docRepo := repository.NewDocRepository(db)
	parent, err := docRepo.CreatePage(org1.ID, domain.DocOwnerSpace, sp1.ID, domain.CreateDocPageRequest{
		Title: "Guides",
	}, u1.ID)
	if err != nil {
		t.Fatal(err)
	}
	child, err := docRepo.CreatePage(org1.ID, domain.DocOwnerSpace, sp1.ID, domain.CreateDocPageRequest{
		Title:    "Deploy Runbook v1",
		ParentID: &parent.ID,
	}, u1.ID)
	if err != nil {
		t.Fatal(err)
	}
	foreignPage, err := docRepo.CreatePage(org2.ID, domain.DocOwnerSpace, sp2.ID, domain.CreateDocPageRequest{
		Title: "Org2 Secret Blueprint",
	}, u2.ID)
	if err != nil {
		t.Fatal(err)
	}

	// Task in org1 referencing own page AND trying to reference org2's page.
	tr := repository.NewTaskRepository(db)
	task1 := &domain.Task{
		OrgID:       org1.ID,
		ListID:      l1.ID,
		SpaceID:     sp1.ID,
		Title:       "Deploy service",
		Description: "Follow [Deploy Runbook v1](/tasks?doc=space:" + sp1.ID + "&page=" + child.ID + ") and [Foreign](/tasks?doc=space:" + sp2.ID + "&page=" + foreignPage.ID + ")",
		Status:      domain.ReportPending,
		Visibility:  domain.VisibilityInternal,
	}
	task1.ID = uuid.NewString()
	if err := tr.CreateTask(task1, sp1.ID); err != nil {
		t.Fatal(err)
	}

	// Rename org1's page; task detail must return the live title.
	newTitle := "Deploy Runbook v2"
	if err := docRepo.SavePage(child, &newTitle, nil, u1.ID); err != nil {
		t.Fatal(err)
	}

	pair1, err := repository.GenerateTokens(u1.ID, u1.Username, false, []domain.OrgMembershipClaim{{OrgID: org1.ID, Role: domain.OrgRoleMember}})
	if err != nil {
		t.Fatal(err)
	}
	// Superadmin who is NOT a member of org1 must still receive nothing from org1.
	pair2, err := repository.GenerateTokens(u2.ID, u2.Username, true, []domain.OrgMembershipClaim{{OrgID: org2.ID, Role: domain.OrgRoleMember}})
	if err != nil {
		t.Fatal(err)
	}

	getJSON := func(path, bearer, ingestKey string) (int, string) {
		t.Helper()
		req, _ := http.NewRequest(http.MethodGet, srv.URL+path, nil)
		if bearer != "" {
			req.Header.Set("Authorization", "Bearer "+bearer)
		}
		if ingestKey != "" {
			req.Header.Set("X-Ingest-Key", ingestKey)
		}
		resp, err := http.DefaultClient.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		defer resp.Body.Close()
		b, _ := io.ReadAll(resp.Body)
		return resp.StatusCode, string(b)
	}

	// 1. Org-scoped page picker endpoint returns org1 pages with live title & path.
	code, body := getJSON("/api/v1/docs/pages?orgId="+org1.ID+"&q=Runbook", pair1.AccessToken, "")
	if code != http.StatusOK {
		t.Fatalf("GET /docs/pages → %d: %s", code, body)
	}
	var pagesResp struct {
		Data []domain.DocPageHit `json:"data"`
	}
	if err := json.Unmarshal([]byte(body), &pagesResp); err != nil {
		t.Fatal(err)
	}
	if len(pagesResp.Data) != 1 || pagesResp.Data[0].ID != child.ID || pagesResp.Data[0].Title != "Deploy Runbook v2" || pagesResp.Data[0].Path != "Platform › Guides" {
		t.Fatalf("unexpected /docs/pages result: %+v", pagesResp.Data)
	}

	// Cross-org caller (even superadmin) gets empty list for org1.
	code, body = getJSON("/api/v1/docs/pages?orgId="+org1.ID+"&ids="+child.ID, pair2.AccessToken, "")
	if code != http.StatusOK {
		t.Fatalf("cross-org /docs/pages → %d: %s", code, body)
	}
	if strings.Contains(body, child.ID) || strings.Contains(body, "Deploy Runbook") {
		t.Fatalf("cross-org superadmin leaked org1 page: %s", body)
	}

	// 2. GET /api/v1/tasks/{id} returns live renamed title for org1 page and omits org2 page.
	code, body = getJSON("/api/v1/tasks/"+task1.ID, pair1.AccessToken, "")
	if code != http.StatusOK {
		t.Fatalf("GET /tasks/{id} → %d: %s", code, body)
	}
	var taskResp struct {
		Data domain.TaskDetail `json:"data"`
	}
	if err := json.Unmarshal([]byte(body), &taskResp); err != nil {
		t.Fatal(err)
	}
	if len(taskResp.Data.Pages) != 1 || taskResp.Data.Pages[0].PageID != child.ID || taskResp.Data.Pages[0].Title != "Deploy Runbook v2" {
		t.Fatalf("unexpected TaskDetail.Pages: %+v", taskResp.Data.Pages)
	}
	if strings.Contains(body, "Org2 Secret Blueprint") {
		t.Fatalf("task detail leaked cross-org page title: %s", body)
	}

	// 3. Client-visible task redaction (project key & reporter view).
	const projKey = "pk_client_redact_test"
	proj := &domain.ReportProject{
		OrgID:         org1.ID,
		Name:          "Client Portal",
		Slug:          "portal",
		IngestKeyHash: repository.HashIngestKey(projKey),
		IsActive:      true,
	}
	proj.ID = uuid.NewString()
	if err := db.Create(proj).Error; err != nil {
		t.Fatal(err)
	}
	clientTask := &domain.Task{
		OrgID:       org1.ID,
		ListID:      l1.ID,
		SpaceID:     sp1.ID,
		ProjectID:   proj.ID,
		Seq:         1,
		Title:       "Login fails",
		Description: `Check [Internal \[Prod\] Secret](/tasks?doc=space:` + sp1.ID + `&page=` + child.ID + ` "Private Hint") and [Docs Route](/docs?doc=space:` + sp1.ID + `&page=` + parent.ID + `)`,
		Status:      domain.ReportPending,
		Visibility:  domain.VisibilityPublic,
		ReporterID:  "ext-user-1",
	}
	clientTask.ID = uuid.NewString()
	if err := tr.CreateTask(clientTask, sp1.ID); err != nil {
		t.Fatal(err)
	}
	pubCmt := &domain.TaskComment{
		ItemID:       clientTask.ID,
		AuthorUserID: &u1.ID,
		Kind:         domain.CommentKindUser,
		Visibility:   domain.VisibilityPublic,
		Body:         `See [Public](https://example.com) and [Escaped \[Ops\] Title](/tasks?page=` + child.ID + `) plus /app/docs?doc=space:` + sp1.ID + `&page=` + parent.ID,
	}
	pubCmt.ID = uuid.NewString()
	intCmt := &domain.TaskComment{
		ItemID:       clientTask.ID,
		AuthorUserID: &u1.ID,
		Kind:         domain.CommentKindUser,
		Visibility:   domain.VisibilityInternal,
		Body:         "Internal note referencing [Deploy Runbook v2](/tasks?doc=space:" + sp1.ID + "&page=" + child.ID + ")",
	}
	intCmt.ID = uuid.NewString()
	if err := tr.CreateComment(pubCmt); err != nil {
		t.Fatal(err)
	}
	if err := tr.CreateComment(intCmt); err != nil {
		t.Fatal(err)
	}

	// Client project-key view (/api/v1/reports/{id}): never leaks internal doc title or IDs.
	code, clientBody := getJSON("/api/v1/reports/"+clientTask.ID, "", projKey)
	if code != http.StatusOK {
		t.Fatalf("GET /reports/{id} with project key → %d: %s", code, clientBody)
	}
	for _, secret := range []string{"Internal", "Prod", "Private Hint", "Docs Route", "Escaped", "Ops", "Deploy Runbook v2", child.ID, parent.ID, "/tasks?doc=", "/docs?doc=", "/app/docs"} {
		if strings.Contains(clientBody, secret) {
			t.Fatalf("client view leaked %q: %s", secret, clientBody)
		}
	}
	if !strings.Contains(clientBody, "[Public](https://example.com)") {
		t.Fatalf("client view dropped external link: %s", clientBody)
	}

	// Reporter token view (/ingest/v1/reports/{id}): never leaks internal doc title or IDs.
	repToken := repository.MintReportToken(clientTask.ID)
	code, reporterBody := getJSON("/ingest/v1/reports/"+clientTask.ID+"?token="+repToken, "", "")
	if code != http.StatusOK {
		t.Fatalf("GET /ingest/v1/reports/{id} → %d: %s", code, reporterBody)
	}
	for _, secret := range []string{"Internal", "Prod", "Private Hint", "Docs Route", "Escaped", "Ops", "Deploy Runbook v2", child.ID, parent.ID, "/tasks?doc=", "/docs?doc=", "/app/docs"} {
		if strings.Contains(reporterBody, secret) {
			t.Fatalf("reporter view leaked %q: %s", secret, reporterBody)
		}
	}
	if !strings.Contains(reporterBody, "[Public](https://example.com)") {
		t.Fatalf("reporter view dropped external link: %s", reporterBody)
	}
}
