package http

import (
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/go-chi/chi/v5"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/adapters/handler"
	"github.com/guz-studio/cac/backend/internal/adapters/middleware"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

func orgSkillRouteDB(t *testing.T) *gorm.DB {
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
	const dbName = "cac_test_org_skill_routes"
	admin.Exec("DROP DATABASE IF EXISTS " + dbName)
	if err := admin.Exec("CREATE DATABASE " + dbName).Error; err != nil {
		t.Fatalf("cannot create test database: %v", err)
	}
	db, err := gorm.Open(postgres.Open(dsn(dbName)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if inner, _ := db.DB(); inner != nil {
			inner.Close()
		}
		admin.Exec("DROP DATABASE IF EXISTS " + dbName)
		if a, _ := admin.DB(); a != nil {
			a.Close()
		}
	})
	if err := db.AutoMigrate(
		&domain.Organization{},
		&domain.User{},
		&domain.TaskSpace{},
		&domain.TaskFolder{},
		&domain.TaskList{},
		&domain.Item{},
		&domain.ItemAssignee{},
		&domain.ItemBlock{},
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
		&domain.GitHubRepo{},
		&domain.RepoDoc{},
		&domain.ReportProject{},
		&domain.OrgSkill{},
		&domain.OrgSkillVersion{},
	); err != nil {
		t.Fatal(err)
	}
	repository.EnsureDecisionLinkIndexes(db)

	org := &domain.Organization{Name: "Acme"}
	org.ID = "org-1"
	if err := db.Create(org).Error; err != nil {
		t.Fatal(err)
	}
	user := &domain.User{Username: "alice", Name: "Alice"}
	user.ID = "u-1"
	if err := db.Create(user).Error; err != nil {
		t.Fatal(err)
	}
	sp := &domain.TaskSpace{OrgID: "org-1", Name: "Core", Key: "ac", Rank: "0.5"}
	sp.ID = "sp-1"
	if err := db.Create(sp).Error; err != nil {
		t.Fatal(err)
	}
	list := &domain.TaskList{SpaceID: "sp-1", Name: "Tasks", Rank: "0.5"}
	list.ID = "list-1"
	if err := db.Create(list).Error; err != nil {
		t.Fatal(err)
	}
	return db
}

func TestOrgSkillRoutesAuthPATVersioningAndContext(t *testing.T) {
	db := orgSkillRouteDB(t)
	r := chi.NewRouter()
	InitOrgSkillRoutes(db, r)

	ctxH := handler.NewContextHandler(service.NewContextService(db))
	r.With(middleware.AuthMiddleware).Get("/api/v1/context", ctxH.Get)

	docSvc := service.NewDocService(repository.NewDocRepository(db))
	dec1, err := docSvc.AddDecision("org-1", domain.DocOwnerList, "list-1", "u-1", "", "", domain.DecisionRequest{
		Title:  "Use strict validation",
		Body:   "Always reject invalid paths.",
		Origin: "doc",
	})
	if err != nil {
		t.Fatal(err)
	}

	adminTok, err := repository.GenerateTokens("u-1", "alice", false, []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleAdmin}})
	if err != nil {
		t.Fatal(err)
	}
	memberTok, err := repository.GenerateTokens("u-2", "bob", false, []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleMember}})
	if err != nil {
		t.Fatal(err)
	}
	viewerTok, err := repository.GenerateTokens("u-3", "carol", false, []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleViewer}})
	if err != nil {
		t.Fatal(err)
	}
	outsiderTok, err := repository.GenerateTokens("u-4", "eve", false, []domain.OrgMembershipClaim{{OrgID: "org-2", Role: domain.OrgRoleAdmin}})
	if err != nil {
		t.Fatal(err)
	}

	patClaims := map[string]*domain.ClaimsJWT{
		"cac_pat_read":  {UserID: "u-1", Orgs: []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleMember}}},
		"cac_pat_write": {UserID: "u-1", Orgs: []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleMember}}, Scopes: []string{domain.ScopeTasksWrite}},
	}
	middleware.UsePATAuthenticator(func(tok string) (*domain.ClaimsJWT, error) {
		c, ok := patClaims[tok]
		if !ok {
			return nil, fmt.Errorf("unknown")
		}
		cp := *c
		return &cp, nil
	})
	defer middleware.UsePATAuthenticator(nil)

	do := func(method, path, tok, body string) *httptest.ResponseRecorder {
		req := httptest.NewRequest(method, path, strings.NewReader(body))
		req.Header.Set("Authorization", "Bearer "+tok)
		req.Header.Set("Content-Type", "application/json")
		rec := httptest.NewRecorder()
		r.ServeHTTP(rec, req)
		return rec
	}

	createBody := fmt.Sprintf(`{"slug":"ux-review","name":"UX Review","description":"Review UI screens.","body":"# Method\n1. Walk flows.","spaceId":"sp-1","decisionIds":[%q],"files":[{"path":"scripts/check.sh","content":"#!/bin/sh\necho ok\n"}]}`, dec1.ID)

	// Viewer cannot create; outsider gets 404.
	if rec := do(http.MethodPost, "/api/v1/orgs/org-1/skills", viewerTok.AccessToken, createBody); rec.Code != http.StatusForbidden {
		t.Fatalf("viewer create -> %d %s, want 403", rec.Code, rec.Body.String())
	}
	if rec := do(http.MethodPost, "/api/v1/orgs/org-1/skills", outsiderTok.AccessToken, createBody); rec.Code != http.StatusNotFound {
		t.Fatalf("outsider create -> %d %s, want 404", rec.Code, rec.Body.String())
	}

	// PAT without tasks:write is rejected with missing-scope:tasks:write.
	if rec := do(http.MethodPost, "/api/v1/orgs/org-1/skills", "cac_pat_read", createBody); rec.Code != http.StatusForbidden || !strings.Contains(rec.Body.String(), "missing-scope:tasks:write") {
		t.Fatalf("pat read create -> %d %s, want 403 missing-scope:tasks:write", rec.Code, rec.Body.String())
	}

	// Built-in slug collision and path traversal are rejected with 400.
	if rec := do(http.MethodPost, "/api/v1/orgs/org-1/skills", memberTok.AccessToken, `{"slug":"cac-work","name":"X","description":"D","body":"B"}`); rec.Code != http.StatusBadRequest {
		t.Fatalf("reserved slug -> %d %s, want 400", rec.Code, rec.Body.String())
	}
	if rec := do(http.MethodPost, "/api/v1/orgs/org-1/skills", memberTok.AccessToken, `{"slug":"safe","name":"X","description":"D","body":"B","files":[{"path":"../oops","content":"x"}]}`); rec.Code != http.StatusBadRequest {
		t.Fatalf("path traversal -> %d %s, want 400", rec.Code, rec.Body.String())
	}

	// PAT with tasks:write creates v1.
	rec := do(http.MethodPost, "/api/v1/orgs/org-1/skills", "cac_pat_write", createBody)
	if rec.Code != http.StatusCreated {
		t.Fatalf("pat write create -> %d %s, want 201", rec.Code, rec.Body.String())
	}
	var created struct {
		Data domain.OrgSkillDetail `json:"data"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &created); err != nil {
		t.Fatal(err)
	}
	if created.Data.Version != 1 || !strings.Contains(created.Data.RenderedMarkdown, "Use strict validation") {
		t.Fatalf("unexpected created skill: %+v", created.Data)
	}

	// Viewer and PAT read can list and inspect; outsider gets 404.
	if rec := do(http.MethodGet, "/api/v1/orgs/org-1/skills", viewerTok.AccessToken, ""); rec.Code != http.StatusOK {
		t.Fatalf("viewer list -> %d %s", rec.Code, rec.Body.String())
	}
	if rec := do(http.MethodGet, "/api/v1/orgs/org-1/skills/ux-review", "cac_pat_read", ""); rec.Code != http.StatusOK {
		t.Fatalf("pat read get -> %d %s", rec.Code, rec.Body.String())
	}
	if rec := do(http.MethodGet, "/api/v1/orgs/org-1/skills/ux-review", outsiderTok.AccessToken, ""); rec.Code != http.StatusNotFound {
		t.Fatalf("outsider get -> %d %s, want 404", rec.Code, rec.Body.String())
	}

	// Context endpoint exposes active org skills with live renderedSha256.
	ctxRec := do(http.MethodGet, "/api/v1/context?spaceId=sp-1", "cac_pat_read", "")
	if ctxRec.Code != http.StatusOK {
		t.Fatalf("context -> %d %s", ctxRec.Code, ctxRec.Body.String())
	}
	var ctxResp struct {
		Data domain.ContextMap `json:"data"`
	}
	if err := json.Unmarshal(ctxRec.Body.Bytes(), &ctxResp); err != nil {
		t.Fatal(err)
	}
	if len(ctxResp.Data.OrgSkills) != 1 || ctxResp.Data.OrgSkills[0].Slug != "ux-review" || ctxResp.Data.OrgSkills[0].RenderedSHA256 != created.Data.RenderedSHA256 {
		t.Fatalf("unexpected context orgSkills: %+v", ctxResp.Data.OrgSkills)
	}

	// PAT with tasks:write can update (appending v2), while DELETE is refused to PATs.
	updRec := do(http.MethodPut, "/api/v1/orgs/org-1/skills/ux-review", "cac_pat_write", `{"body":"# Method\n1. Walk flows.\n2. Check keyboard.","changeNote":"Add keyboard pass"}`)
	if updRec.Code != http.StatusOK {
		t.Fatalf("pat write update -> %d %s", updRec.Code, updRec.Body.String())
	}
	var updated struct {
		Data domain.OrgSkillDetail `json:"data"`
	}
	if err := json.Unmarshal(updRec.Body.Bytes(), &updated); err != nil {
		t.Fatal(err)
	}
	if updated.Data.Version != 2 || len(updated.Data.Versions) != 2 {
		t.Fatalf("expected v2 with 2 versions, got %+v", updated.Data)
	}

	if rec := do(http.MethodDelete, "/api/v1/orgs/org-1/skills/ux-review", "cac_pat_write", ""); rec.Code != http.StatusForbidden {
		t.Fatalf("pat delete -> %d %s, want 403", rec.Code, rec.Body.String())
	}

	// Human admin deletes the skill cleanly.
	if rec := do(http.MethodDelete, "/api/v1/orgs/org-1/skills/ux-review", adminTok.AccessToken, ""); rec.Code != http.StatusOK {
		t.Fatalf("admin delete -> %d %s, want 200", rec.Code, rec.Body.String())
	}
	if rec := do(http.MethodGet, "/api/v1/orgs/org-1/skills/ux-review", adminTok.AccessToken, ""); rec.Code != http.StatusNotFound {
		t.Fatalf("after delete get -> %d %s, want 404", rec.Code, rec.Body.String())
	}
}
