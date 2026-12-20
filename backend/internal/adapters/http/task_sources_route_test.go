package http

import (
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"net/url"
	"testing"
	"time"

	"github.com/go-chi/chi/v5"
	"github.com/google/uuid"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/adapters/handler"
	"github.com/guz-studio/cac/backend/internal/adapters/middleware"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

func taskSourcesRouteDB(t *testing.T) *gorm.DB {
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
	const name = "cac_test_task_sources_route"
	admin.Exec("DROP DATABASE IF EXISTS " + name)
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatalf("DB_HOST is set but a throwaway database cannot be created: %v", err)
	}
	adminSQL, _ := admin.DB()
	db, err := gorm.Open(postgres.Open(dsn(name)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if inner, _ := db.DB(); inner != nil {
			inner.Close()
		}
		admin.Exec("DROP DATABASE IF EXISTS " + name)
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

func TestTaskSourcesRouteWithPATAuth(t *testing.T) {
	db := taskSourcesRouteDB(t)
	taskRepo := repository.NewTaskRepository(db)
	docRepo := repository.NewDocRepository(db)
	svc := service.NewTaskService(taskRepo, nil, nil, nil)
	h := handler.NewTaskHandler(svc, nil, nil, nil, taskRepo, nil, nil, nil, nil)

	r := chi.NewRouter()
	r.Route("/api/v1/tasks", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Get("/{id}/sources", h.TaskSources)
	})

	sp := &domain.TaskSpace{BaseModel: domain.BaseModel{ID: uuid.NewString()}, OrgID: "org-1", Name: "Proteus", Key: "PROT"}
	db.Create(sp)
	l := &domain.TaskList{BaseModel: domain.BaseModel{ID: uuid.NewString()}, SpaceID: sp.ID, Name: "Specs"}
	db.Create(l)
	page, err := docRepo.CreatePage("org-1", domain.DocOwnerList, l.ID, domain.CreateDocPageRequest{
		Title: "Requirements",
		Body:  "# Scope\nMust support SSO.",
	}, "u-1")
	if err != nil {
		t.Fatal(err)
	}
	task := &domain.Item{
		BaseModel:   domain.BaseModel{ID: uuid.NewString()},
		OrgID:       "org-1",
		SpaceID:     sp.ID,
		ListID:      l.ID,
		Seq:         12,
		Title:       "Wire SSO",
		Description: "[Reqs](/tasks?doc=list:" + l.ID + "&page=" + page.ID + "#scope)",
		Status:      domain.ReportPending,
	}
	db.Create(task)

	tokens := map[string]*domain.ClaimsJWT{
		"cac_pat_org1": {UserID: "u-1", Orgs: []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleMember}}},
		"cac_pat_org2": {UserID: "u-2", Orgs: []domain.OrgMembershipClaim{{OrgID: "org-2", Role: domain.OrgRoleMember}}},
	}
	middleware.UsePATAuthenticator(func(tok string) (*domain.ClaimsJWT, error) {
		c, ok := tokens[tok]
		if !ok {
			return nil, fmt.Errorf("unknown token")
		}
		copied := *c
		return &copied, nil
	})
	defer middleware.UsePATAuthenticator(nil)

	get := func(path, tok string) *httptest.ResponseRecorder {
		req := httptest.NewRequest(http.MethodGet, path, nil)
		if tok != "" {
			req.Header.Set("Authorization", "Bearer "+tok)
		}
		rec := httptest.NewRecorder()
		r.ServeHTTP(rec, req)
		return rec
	}

	if rec := get("/api/v1/tasks/"+task.ID+"/sources", ""); rec.Code != http.StatusUnauthorized {
		t.Fatalf("unauthenticated → %d, want 401", rec.Code)
	}
	if rec := get("/api/v1/tasks/"+task.ID+"/sources", "cac_pat_org2"); rec.Code != http.StatusNotFound {
		t.Fatalf("other org PAT → %d, want 404", rec.Code)
	}
	if rec := get("/api/v1/tasks/"+task.ID+"/sources?since=bad-date", "cac_pat_org1"); rec.Code != http.StatusBadRequest {
		t.Fatalf("bad since → %d, want 400", rec.Code)
	}

	// Valid read-only PAT succeeds and returns the cited page.
	rec := get("/api/v1/tasks/"+task.ID+"/sources", "cac_pat_org1")
	if rec.Code != http.StatusOK {
		t.Fatalf("org-1 PAT → %d %s, want 200", rec.Code, rec.Body.String())
	}
	var payload struct {
		Success bool                       `json:"success"`
		Data    domain.TaskSourcesResponse `json:"data"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &payload); err != nil {
		t.Fatalf("decode response: %v", err)
	}
	if !payload.Success || len(payload.Data.Sources) != 1 || payload.Data.Sources[0].ID != page.ID {
		t.Fatalf("unexpected payload: %+v", payload)
	}

	// Check versions query parameter (both JSON map and id:ver form).
	staleVersions := url.QueryEscape(`{"` + page.ID + `":"old-hash"}`)
	staleRec := get("/api/v1/tasks/"+task.ID+"/sources?versions="+staleVersions, "cac_pat_org1")
	if staleRec.Code != http.StatusOK {
		t.Fatalf("stale versions check → %d", staleRec.Code)
	}
	if err := json.Unmarshal(staleRec.Body.Bytes(), &payload); err != nil {
		t.Fatal(err)
	}
	if !payload.Data.AnyChanged || !payload.Data.Sources[0].Changed {
		t.Fatalf("expected changed=true for stale hash, got %+v", payload.Data)
	}

	freshRec := get("/api/v1/tasks/"+task.ID+"/sources?since="+url.QueryEscape(time.Now().Add(time.Minute).UTC().Format(time.RFC3339))+"&version="+page.ID+":"+payload.Data.Sources[0].BodyHash, "cac_pat_org1")
	if freshRec.Code != http.StatusOK {
		t.Fatalf("fresh check → %d", freshRec.Code)
	}
	if err := json.Unmarshal(freshRec.Body.Bytes(), &payload); err != nil {
		t.Fatal(err)
	}
	if payload.Data.AnyChanged || payload.Data.Sources[0].Changed {
		t.Fatalf("expected changed=false for matching hash & future since, got %+v", payload.Data)
	}
}
