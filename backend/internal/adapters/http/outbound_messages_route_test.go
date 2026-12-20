package http

import (
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"strings"
	"testing"
	"time"

	"github.com/go-chi/chi/v5"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

func TestOutboundMessagesHTTPAndGuards(t *testing.T) {
	if repository.GetEnv("DB_HOST", "") == "" {
		t.Skip("no database configured")
	}
	if os.Getenv("JWT_SECRET") == "" {
		t.Setenv("JWT_SECRET", "test-secret-for-outbound-messages")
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
	name := fmt.Sprintf("cac_test_outbound_http_%d", time.Now().UnixNano()%1_000_000)
	admin.Exec("DROP DATABASE IF EXISTS " + name)
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatal(err)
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
		if inner, _ := admin.DB(); inner != nil {
			inner.Close()
		}
	})

	if err := db.AutoMigrate(
		&domain.Organization{}, &domain.User{}, &domain.OrgMembership{},
		&domain.TaskSpace{}, &domain.TaskFolder{}, &domain.TaskList{}, &domain.TaskStatus{},
		&domain.Item{}, &domain.ItemAssignee{}, &domain.ItemBlock{}, &domain.ItemWatcher{},
		&domain.TaskTag{}, &domain.TaskTagLink{}, &domain.ItemComment{}, &domain.ItemAttachment{},
		&domain.TaskGitLink{}, &domain.TaskExternalKey{}, &domain.ExternalRef{},
		&domain.Doc{}, &domain.DocTab{}, &domain.DocPage{}, &domain.DocPagePoint{}, &domain.DocPointMessage{}, &domain.DocPointMessageFile{}, &domain.DocShareResponder{}, &domain.Decision{},
		&domain.PersonalAccessToken{}, &domain.ReportProject{}, &domain.SpaceKeyAlias{},
		&domain.Request{}, &domain.RequestVersion{}, &domain.AuthorityRule{}, &domain.ActionRecord{},
		&domain.GitHubRepo{}, &domain.RepoDoc{},
	); err != nil {
		t.Fatal(err)
	}

	sp := &domain.TaskSpace{OrgID: "org-1", Name: "Ops", Key: "ops", Rank: "0.5"}
	sp.ID = "sp-1"
	li := &domain.TaskList{SpaceID: "sp-1", Name: "tasks", Rank: "0.5"}
	li.ID = "li-1"
	it := &domain.Item{OrgID: "org-1", SpaceID: "sp-1", ListID: "li-1", Seq: 7, Title: "Send client update", Status: domain.ReportInProgress, Priority: domain.ItemPriorityMedium}
	it.ID = "it-1"
	for _, r := range []any{
		sp, li, it,
		&domain.User{BaseModel: domain.BaseModel{ID: "u-ana"}, Username: "ana", Name: "Ana Ruiz", Password: "x"},
		&domain.User{BaseModel: domain.BaseModel{ID: "u-bea"}, Username: "bea", Name: "Bea Gil", Password: "x"},
		&domain.User{BaseModel: domain.BaseModel{ID: "u-viewer"}, Username: "vera", Name: "Vera View", Password: "x"},
		&domain.User{BaseModel: domain.BaseModel{ID: "u-other"}, Username: "otto", Name: "Otto Other", Password: "x"},
		&domain.OrgMembership{OrgID: "org-1", UserID: "u-ana", Role: domain.OrgRoleMember},
		&domain.OrgMembership{OrgID: "org-1", UserID: "u-bea", Role: domain.OrgRoleMember},
		&domain.OrgMembership{OrgID: "org-1", UserID: "u-viewer", Role: domain.OrgRoleViewer},
		&domain.OrgMembership{OrgID: "org-2", UserID: "u-other", Role: domain.OrgRoleAdmin},
	} {
		if err := db.Create(r).Error; err != nil {
			t.Fatal(err)
		}
	}

	r := chi.NewRouter()
	hub := events.NewHub()
	InitTaskRoutes(db, r, hub, nil, nil)

	jwtFor := func(userID, orgID string, role domain.OrgRole) string {
		pair, err := repository.GenerateTokens(userID, userID, false,
			[]domain.OrgMembershipClaim{{OrgID: orgID, Role: role}})
		if err != nil {
			t.Fatal(err)
		}
		return pair.AccessToken
	}
	anaTok := jwtFor("u-ana", "org-1", domain.OrgRoleMember)
	beaTok := jwtFor("u-bea", "org-1", domain.OrgRoleMember)
	viewerTok := jwtFor("u-viewer", "org-1", domain.OrgRoleViewer)
	otherTok := jwtFor("u-other", "org-2", domain.OrgRoleAdmin)

	call := func(tok, method, path, body string) *httptest.ResponseRecorder {
		req := httptest.NewRequest(method, path, strings.NewReader(body))
		req.Header.Set("Authorization", "Bearer "+tok)
		req.Header.Set("Content-Type", "application/json")
		rec := httptest.NewRecorder()
		r.ServeHTTP(rec, req)
		return rec
	}

	// Create an approve_message request.
	rec := call(anaTok, http.MethodPost, "/api/v1/requests/", `{
		"taskId":"it-1",
		"kind":"approve_message",
		"summary":"Approve client update",
		"requestedOf":"bea",
		"body":{"draft":"Hello client","destination":"Basecamp","destinationUrl":"https://3.basecamp.com/1/buckets/2/messages/5"}
	}`)
	if rec.Code != http.StatusCreated {
		t.Fatalf("create request: %d %s", rec.Code, rec.Body.String())
	}
	var created struct {
		Data domain.RequestView `json:"data"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &created); err != nil {
		t.Fatal(err)
	}
	code := created.Data.Code

	// Unapproved request -> 409 request-not-publishable.
	if rec := call(anaTok, http.MethodPost, "/api/v1/requests/"+code+"/published", `{"sentUrl":"https://3.basecamp.com/1/buckets/2/messages/5#__recording_1"}`); rec.Code != http.StatusConflict {
		t.Fatalf("unapproved publish want 409, got %d %s", rec.Code, rec.Body.String())
	}

	// Approve the draft.
	if rec := call(beaTok, http.MethodPost, "/api/v1/requests/"+code+"/answer", `{"approved":true,"finalText":"Hello client (final)"}`); rec.Code != http.StatusOK {
		t.Fatalf("answer request: %d %s", rec.Code, rec.Body.String())
	}

	// Cross-org caller -> 404 anti-IDOR.
	if rec := call(otherTok, http.MethodPost, "/api/v1/requests/"+code+"/published", `{"sentUrl":"https://3.basecamp.com/1/buckets/2/messages/5#__recording_1"}`); rec.Code != http.StatusNotFound {
		t.Fatalf("cross-org publish want 404, got %d %s", rec.Code, rec.Body.String())
	}

	// Viewer -> 403 Forbidden.
	if rec := call(viewerTok, http.MethodPost, "/api/v1/requests/"+code+"/published", `{"sentUrl":"https://3.basecamp.com/1/buckets/2/messages/5#__recording_1"}`); rec.Code != http.StatusForbidden {
		t.Fatalf("viewer publish want 403, got %d %s", rec.Code, rec.Body.String())
	}

	// Blank URL -> 400 Bad Request.
	if rec := call(anaTok, http.MethodPost, "/api/v1/requests/"+code+"/published", `{"sentUrl":"   "}`); rec.Code != http.StatusBadRequest {
		t.Fatalf("blank sentUrl want 400, got %d %s", rec.Code, rec.Body.String())
	}

	// Valid publish -> 200 OK with publishedUrl & publishedAt.
	rec = call(anaTok, http.MethodPost, "/api/v1/requests/"+code+"/published", `{"sentUrl":"https://3.basecamp.com/1/buckets/2/messages/5#__recording_1"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("publish want 200, got %d %s", rec.Code, rec.Body.String())
	}
	var published struct {
		Data domain.RequestView `json:"data"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &published); err != nil {
		t.Fatal(err)
	}
	if published.Data.Published != "https://3.basecamp.com/1/buckets/2/messages/5#__recording_1" || published.Data.PublishedAt == nil {
		t.Fatalf("unexpected published response: %+v", published.Data)
	}

	// Task detail surfaces the recorded outbound message.
	taskRec := call(anaTok, http.MethodGet, "/api/v1/tasks/it-1", "")
	if taskRec.Code != http.StatusOK {
		t.Fatalf("get task want 200, got %d %s", taskRec.Code, taskRec.Body.String())
	}
	var taskResp struct {
		Data domain.TaskDetail `json:"data"`
	}
	if err := json.Unmarshal(taskRec.Body.Bytes(), &taskResp); err != nil {
		t.Fatal(err)
	}
	if len(taskResp.Data.OutboundMessages) != 1 {
		t.Fatalf("want 1 outbound message on task detail, got %+v", taskResp.Data.OutboundMessages)
	}
	got := taskResp.Data.OutboundMessages[0]
	if got.RequestCode != code || got.FinalText != "Hello client (final)" || got.Destination != "Basecamp" ||
		got.ApprovedBy != "Bea Gil" || got.SentURL != "https://3.basecamp.com/1/buckets/2/messages/5#__recording_1" || got.SentAt == nil {
		t.Fatalf("unexpected outbound message on task detail: %+v", got)
	}
}
