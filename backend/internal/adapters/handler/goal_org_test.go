package handler

import (
	"context"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/go-chi/chi/v5"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

func goalOrgDB(t *testing.T) (*gorm.DB, func()) {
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
	const name = "cac_test_goal_org"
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
		&domain.Organization{}, &domain.OrgMembership{}, &domain.User{}, &domain.TaskSpace{}, &domain.TaskList{},
		&domain.Item{}, &domain.ItemAssignee{}, &domain.ItemBlock{}, &domain.ItemWatcher{}, &domain.Request{},
		&domain.TaskTag{}, &domain.TaskTagLink{}, &domain.ItemComment{}, &domain.ItemAttachment{},
		&domain.TaskGitLink{}, &domain.ReportProject{}, &domain.Goal{}, &domain.GoalEntry{},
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

// Las rutas de una meta, y claim-next por espacio, contestan 404 a quien no es
// de su organización —por el id y por la ref—, igual que el resto de cac. Una
// persona de la organización sí las ve, para que el 404 no salga de otra cosa.
// Rotura que atrapa: quitar `authorizeOrg` de `resolveGoal` (quien no es
// miembro leería la meta por su id, la partiría o tomaría sus piezas), o de
// claim-next por espacio.
func TestGoalRoutesAreNotFoundOutsideTheirOrganization(t *testing.T) {
	db, cleanup := goalOrgDB(t)
	defer cleanup()
	for _, v := range []any{
		&domain.Organization{BaseModel: domain.BaseModel{ID: "org-1"}, Name: "Uno", Slug: "uno"},
		&domain.Organization{BaseModel: domain.BaseModel{ID: "org-2"}, Name: "Dos", Slug: "dos"},
		&domain.TaskSpace{BaseModel: domain.BaseModel{ID: "sp-1"}, OrgID: "org-1", Name: "Uno", Key: "uno", Rank: "0.5"},
		&domain.TaskList{BaseModel: domain.BaseModel{ID: "l-1"}, SpaceID: "sp-1", Name: "Lista", Rank: "0.5"},
		&domain.OrgMembership{OrgID: "org-1", UserID: "u-ana", Role: domain.OrgRoleMember},
	} {
		if err := db.Create(v).Error; err != nil {
			t.Fatal(err)
		}
	}
	tasks := service.NewTaskService(repository.NewTaskRepository(db), repository.NewReportRepository(db),
		repository.NewOrganizationRepository(db), nil)
	goalRepo := repository.NewGoalRepository(db, repository.NewTaskRepository(db))
	g := &domain.Goal{OrgID: "org-1", SpaceID: "sp-1", Title: "Meta", OwnerUserID: "u-ana", Status: domain.GoalActive}
	g.ID = "g-1"
	if err := goalRepo.CreateGoal(g); err != nil {
		t.Fatal(err)
	}
	h := &GoalHandler{goals: service.NewGoalService(goalRepo, tasks), tasks: &taskHandler{svc: tasks}}

	insider := &domain.ClaimsJWT{UserID: "u-ana", Orgs: []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleMember}}}
	outsider := &domain.ClaimsJWT{UserID: "u-out", Orgs: []domain.OrgMembershipClaim{{OrgID: "org-2", Role: domain.OrgRoleAdmin}}}
	call := func(c *domain.ClaimsJWT, fn http.HandlerFunc, method, target, id, body string) int {
		r := httptest.NewRequest(method, target, strings.NewReader(body))
		rctx := chi.NewRouteContext()
		if id != "" {
			rctx.URLParams.Add("id", id)
		}
		ctx := context.WithValue(r.Context(), chi.RouteCtxKey, rctx)
		ctx = context.WithValue(ctx, repository.UserContextKey, c)
		rec := httptest.NewRecorder()
		fn(rec, r.WithContext(ctx))
		return rec.Code
	}

	type route struct {
		name         string
		fn           http.HandlerFunc
		method, path string
		id, body     string
	}
	var routes []route
	for _, key := range []string{"g-1", "uno-g1"} {
		routes = append(routes,
			route{"GET /goals/" + key, h.Get, http.MethodGet, "/api/v1/goals/" + key, key, ""},
			route{"PATCH /goals/" + key, h.Update, http.MethodPatch, "/api/v1/goals/" + key, key, `{"title":"Mía"}`},
			route{"POST /goals/" + key + "/status", h.SetStatus, http.MethodPost, "/api/v1/goals/" + key + "/status", key, `{"status":"abandoned"}`},
			route{"POST /goals/" + key + "/pieces", h.AddPieces, http.MethodPost, "/api/v1/goals/" + key + "/pieces", key,
				`{"listId":"l-1","pieces":[{"title":"Mía","touches":["a"]}]}`},
			route{"POST /goals/" + key + "/entries", h.AddEntry, http.MethodPost, "/api/v1/goals/" + key + "/entries", key, `{"kind":"note","body":"hola"}`},
			route{"POST /goals/" + key + "/claim-next", h.ClaimNext, http.MethodPost, "/api/v1/goals/" + key + "/claim-next", key, `{}`},
		)
	}
	routes = append(routes,
		route{"GET /goals?space=", h.List, http.MethodGet, "/api/v1/goals/?space=sp-1", "", ""},
		route{"POST /task-spaces/{id}/claim-next", h.ClaimNextInSpace, http.MethodPost, "/api/v1/task-spaces/sp-1/claim-next", "sp-1", `{}`},
	)
	for _, rt := range routes {
		if code := call(outsider, rt.fn, rt.method, rt.path, rt.id, rt.body); code != http.StatusNotFound {
			t.Errorf("%s a quien no es de la organización: %d, quería 404", rt.name, code)
		}
	}
	var n int64
	db.Model(&domain.Item{}).Count(&n)
	if got, _ := goalRepo.FindGoal("g-1"); n != 0 || got.Title != "Meta" || got.Status != domain.GoalActive {
		t.Fatalf("quien no es de la organización no cambió nada: %d piezas, %+v", n, got)
	}

	for _, rt := range []route{routes[0], routes[6], routes[len(routes)-2]} {
		if code := call(insider, rt.fn, rt.method, rt.path, rt.id, rt.body); code != http.StatusOK {
			t.Fatalf("%s a quien es de la organización: %d", rt.name, code)
		}
	}
	if code := call(insider, h.ClaimNextInSpace, http.MethodPost, "/api/v1/task-spaces/sp-1/claim-next", "sp-1", `{}`); code != http.StatusConflict {
		t.Fatalf("claim-next por espacio a quien es de la organización contesta (sin piezas, 409): %d", code)
	}
}
