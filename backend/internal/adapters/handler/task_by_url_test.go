package handler

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"
	"time"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// `GET /tasks/by-url?url=…` contesta la tarea que es (o cita) lo que hay en
// una URL de Basecamp o GitHub (command-and-control-595). Ids y repos
// inventados.
//
// Roturas que atrapa: aceptar algo que no es una URL de un proveedor conocido
// (un id suelto, una URL de otro sitio), contestar la de una organización de
// la que no se es miembro, elegir una cuando varias la citan igual, o un 500
// cuando nadie la cita.
func TestATaskIsFoundByTheURLItCites(t *testing.T) {
	db, cleanup := docOrgDB(t)
	defer cleanup()
	if err := db.AutoMigrate(&domain.User{}, &domain.TaskList{}, &domain.TaskFolder{}, &domain.Item{}, &domain.ItemAssignee{},
		&domain.ItemBlock{}, &domain.ItemComment{}, &domain.ItemAttachment{}, &domain.TaskTag{}, &domain.TaskTagLink{},
		&domain.ReportProject{}, &domain.SpaceKeyAlias{}, &domain.Decision{}, &domain.DecisionLink{}, &domain.DocSection{},
		&domain.TaskGitLink{}, &domain.GitHubRepo{}, &domain.GraphLink{}, &domain.TaskExternalKey{},
		&domain.ExternalRef{}, &domain.BasecampLink{}); err != nil {
		t.Fatal(err)
	}
	now := time.Now()
	db.Exec(`UPDATE task_spaces SET key = 'widget' WHERE id = 'esp-1'`)
	db.Exec(`UPDATE task_spaces SET key = 'otro' WHERE id = 'esp-2'`)
	db.Exec(`INSERT INTO task_lists (id, space_id, name, rank, created_at, updated_at)
		VALUES ('l-1','esp-1','Lista','0.5',?,?), ('l-2','esp-2','Ajena','0.5',?,?)`, now, now, now, now)
	tasks := repository.NewTaskRepository(db)
	create := func(org, list, space, title, description string) *domain.Task {
		it := &domain.Task{OrgID: org, ListID: list, Title: title, Description: description, Status: domain.ReportPending}
		if err := tasks.CreateTask(it, space); err != nil {
			t.Fatal(err)
		}
		return it
	}
	const todo = "https://3.basecamp.com/1111111/buckets/2222222/todos/90000001"
	const pr = "https://github.com/acme-labs/widget/pull/12"
	const shared = "https://github.com/acme-labs/widget/issues/7"
	cites := create("org-1", "l-1", "esp-1", "Sincronizar fechas", "**Basecamp:** "+todo)
	byPR := create("org-1", "l-1", "esp-1", "La PR", "Sale en "+pr)
	create("org-1", "l-1", "esp-1", "Una", shared)
	create("org-1", "l-1", "esp-1", "Otra", shared)
	create("org-2", "l-2", "esp-2", "De otra organización", "https://3.basecamp.com/1111111/buckets/2222222/todos/90000077")

	h := &taskHandler{svc: service.NewTaskService(tasks, nil, nil, nil)}
	r := chi.NewRouter()
	r.Get("/by-url", h.GetTaskByURL)
	ask := func(u string) (int, string) {
		req := httptest.NewRequest(http.MethodGet, "/by-url?url="+url.QueryEscape(u), nil)
		claims := &domain.ClaimsJWT{Orgs: []domain.OrgMembershipClaim{{OrgID: "org-1"}}}
		rec := httptest.NewRecorder()
		r.ServeHTTP(rec, req.WithContext(context.WithValue(req.Context(), repository.UserContextKey, claims)))
		return rec.Code, rec.Body.String()
	}
	id := func(body string) string {
		var res struct {
			Data struct {
				Task struct{ ID string } `json:"task"`
			} `json:"data"`
		}
		_ = json.Unmarshal([]byte(body), &res)
		return res.Data.Task.ID
	}

	if code, body := ask(todo + "/?foo=1"); code != http.StatusOK || id(body) != cites.ID {
		t.Errorf("el to-do → %d %q; quiero %s", code, id(body), cites.ID)
	}
	if code, body := ask(pr); code != http.StatusOK || id(body) != byPR.ID {
		t.Errorf("la PR → %d %q; quiero %s", code, id(body), byPR.ID)
	}
	if code, body := ask(shared); code != http.StatusConflict || !strings.Contains(body, "Una") || !strings.Contains(body, "Otra") {
		t.Errorf("dos la citan → %d %s; quiero un 409 que diga cuáles", code, body)
	}
	if code, _ := ask("https://3.basecamp.com/1111111/buckets/2222222/todos/90000077"); code != http.StatusNotFound {
		t.Errorf("sólo la cita otra organización → %d; quiero 404", code)
	}
	for _, bad := range []string{"90000001", "https://example.com/todos/90000001", todo + " " + pr} {
		if code, _ := ask(bad); code != http.StatusBadRequest {
			t.Errorf("%q no es una URL de Basecamp o GitHub → %d; quiero 400", bad, code)
		}
	}
}
