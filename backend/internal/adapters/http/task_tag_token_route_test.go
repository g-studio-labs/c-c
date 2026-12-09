package http

import (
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

// An agent creates the tag it was told to put on a task (command-and-control-699).
// Breakages it catches: dropping POST /task-tags from patWritable (the token
// gets 403 endpoint-not-scoped), opening it without asking for tasks:write, and
// skipping the membership check (a token of another org creates the tag).
func TestATokenWithTasksWriteCreatesATag(t *testing.T) {
	db := taskTagDB(t)
	svc := service.NewTaskService(repository.NewTaskRepository(db), nil, nil, nil)
	h := handler.NewTaskHandler(svc, nil, nil, nil, nil, nil, nil, nil, nil)
	r := chi.NewRouter()
	r.Route("/api/v1/task-tags", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		r.Post("/", h.CreateTag)
		r.Patch("/{id}", h.UpdateTag)
	})

	member := []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleMember}}
	other := []domain.OrgMembershipClaim{{OrgID: "org-2", Role: domain.OrgRoleMember}}
	tokens := map[string]*domain.ClaimsJWT{
		"cac_pat_write":   {UserID: "u-1", Orgs: member, Scopes: []string{domain.ScopeTasksWrite}},
		"cac_pat_none":    {UserID: "u-1", Orgs: member, Scopes: nil},
		"cac_pat_outside": {UserID: "u-2", Orgs: other, Scopes: []string{domain.ScopeTasksWrite}},
	}
	middleware.UsePATAuthenticator(func(tok string) (*domain.ClaimsJWT, error) {
		c, ok := tokens[tok]
		if !ok {
			return nil, fmt.Errorf("unknown")
		}
		copied := *c
		return &copied, nil
	})
	defer middleware.UsePATAuthenticator(nil)

	send := func(method, path, tok, body string) *httptest.ResponseRecorder {
		req := httptest.NewRequest(method, path, strings.NewReader(body))
		req.Header.Set("Authorization", "Bearer "+tok)
		req.Header.Set("Content-Type", "application/json")
		rec := httptest.NewRecorder()
		r.ServeHTTP(rec, req)
		return rec
	}
	count := func(name string) int64 {
		var n int64
		db.Model(&domain.TaskTag{}).Where("name = ?", name).Count(&n)
		return n
	}

	if rec := send(http.MethodPost, "/api/v1/task-tags", "cac_pat_none", `{"orgId":"org-1","name":"no-scope"}`); rec.Code != http.StatusForbidden {
		t.Fatalf("without tasks:write → %d %s, want 403", rec.Code, rec.Body.String())
	}
	if count("no-scope") != 0 {
		t.Fatal("a token without tasks:write created a tag")
	}

	// authorizeOrg answers 404, not 403, so it does not confirm the org exists.
	if rec := send(http.MethodPost, "/api/v1/task-tags", "cac_pat_outside", `{"orgId":"org-1","name":"outsider"}`); rec.Code != http.StatusNotFound {
		t.Fatalf("a non-member → %d %s, want 404", rec.Code, rec.Body.String())
	}
	if count("outsider") != 0 {
		t.Fatal("a non-member created a tag in someone else's org")
	}

	rec := send(http.MethodPost, "/api/v1/task-tags", "cac_pat_write", `{"orgId":"org-1","name":"factory:task"}`)
	if rec.Code != http.StatusCreated {
		t.Fatalf("with tasks:write → %d %s, want 201", rec.Code, rec.Body.String())
	}
	if count("factory:task") != 1 {
		t.Fatal("the tag was not stored")
	}

	var tag domain.TaskTag
	db.Where("name = ?", "factory:task").First(&tag)

	// The same name again hands back the stored tag instead of a 500 or a twin.
	again := send(http.MethodPost, "/api/v1/task-tags", "cac_pat_write", `{"orgId":"org-1","name":"factory:task"}`)
	if again.Code != http.StatusOK || !strings.Contains(again.Body.String(), `"id":"`+tag.ID+`"`) {
		t.Fatalf("an existing name → %d %s, want 200 with id %s", again.Code, again.Body.String(), tag.ID)
	}
	if count("factory:task") != 1 {
		t.Fatal("creating an existing name stored a second tag")
	}
	if rec := send(http.MethodPatch, "/api/v1/task-tags/"+tag.ID, "cac_pat_write", `{"name":"renamed"}`); rec.Code != http.StatusForbidden {
		t.Fatalf("renaming with a token → %d %s, want 403", rec.Code, rec.Body.String())
	}
}

func taskTagDB(t *testing.T) *gorm.DB {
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
		t.Fatalf("DB_HOST is set but the database does not answer (a skipped test is not a green one): %v", err)
	}
	const name = "cac_test_task_tag_token"
	admin.Exec("DROP DATABASE IF EXISTS " + name)
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatalf("DB_HOST is set but a throwaway database cannot be created: %v", err)
	}
	db, err := gorm.Open(postgres.Open(dsn(name)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	if err := db.AutoMigrate(&domain.Organization{}, &domain.TaskTag{}); err != nil {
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
	return db
}
