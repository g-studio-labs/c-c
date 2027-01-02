package http_test

import (
	"io"
	"log"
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
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// Every route that takes a task id, with a body that reaches the lookup. A new
// route fails the test until it is listed here and answers the same.
var taskIDRouteBodies = map[string]string{
	"GET /api/v1/tasks/{id}":                                      "",
	"PATCH /api/v1/tasks/{id}":                                    `{"title":"z"}`,
	"DELETE /api/v1/tasks/{id}":                                   "",
	"GET /api/v1/tasks/{id}/sources":                              "",
	"PUT /api/v1/tasks/{id}/links":                                `{"rel":"satisfies","pageId":"x"}`,
	"DELETE /api/v1/tasks/{id}/links/{linkId}":                    "",
	"POST /api/v1/tasks/{id}/links/{linkId}/review":               `{}`,
	"GET /api/v1/tasks/{id}/git":                                  "",
	"POST /api/v1/tasks/{id}/git/prs":                             `{"url":"https://github.com/o/r/pull/1"}`,
	"POST /api/v1/tasks/{id}/move":                                `{"statusId":"x"}`,
	"POST /api/v1/tasks/{id}/claim":                               `{"session":"s"}`,
	"POST /api/v1/tasks/{id}/release":                             `{"session":"s"}`,
	"POST /api/v1/tasks/{id}/watch":                               "",
	"DELETE /api/v1/tasks/{id}/watch":                             "",
	"POST /api/v1/tasks/{id}/comments":                            `{"body":"z"}`,
	"PATCH /api/v1/tasks/{id}/comments/{commentId}":               `{"body":"z"}`,
	"DELETE /api/v1/tasks/{id}/comments/{commentId}":              "",
	"POST /api/v1/tasks/{id}/attachments":                         "",
	"DELETE /api/v1/tasks/{id}/attachments/{attachmentId}":        "",
	"GET /api/v1/tasks/{id}/attachments/{attachmentId}/raw":       "",
	"GET /api/v1/tasks/{id}/attachments/{attachmentId}/zip":       "",
	"GET /api/v1/tasks/{id}/attachments/{attachmentId}/zip/entry": "",
	"GET /api/v1/tasks/{id}/basecamp/":                            "",
	"POST /api/v1/tasks/{id}/basecamp/":                           `{"url":"https://3.basecamp.com/1/buckets/2/todos/3"}`,
	"DELETE /api/v1/tasks/{id}/basecamp/{recordingId}":            "",
	"GET /api/v1/graph/{kind}/{id}":                               "",
	"GET /api/v1/graph/{kind}/{id}/similar":                       "",
}

// registeredTaskRoutes reads the whole router, over a database that does not
// answer: mounting queries nothing.
func registeredTaskRoutes(t *testing.T) []string {
	t.Helper()
	db, err := gorm.Open(postgres.New(postgres.Config{
		DSN: "host=127.0.0.1 port=1 user=x dbname=x sslmode=disable connect_timeout=1",
	}), &gorm.Config{DisableAutomaticPing: true, Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	log.SetOutput(io.Discard)
	t.Cleanup(func() { log.SetOutput(os.Stderr) })
	var out []string
	if err := chi.Walk(adapterhttp.InitRoutes(db), func(method, route string, _ http.Handler, _ ...func(http.Handler) http.Handler) error {
		if strings.HasPrefix(route, "/api/v1/tasks/{id}") || strings.HasPrefix(route, "/api/v1/graph/{kind}/{id}") {
			out = append(out, method+" "+route)
		}
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	return out
}

func TestTaskRoutesShareOneNotFoundAnswer(t *testing.T) {
	routes := registeredTaskRoutes(t)
	r := newLinkRig(t)

	mux := chi.NewRouter()
	hub := events.NewHub()
	adapterhttp.InitTaskRoutes(r.db, mux, hub, nil, nil)
	adapterhttp.InitBasecampRoutesWith(mux, adapterhttp.NewBasecampServiceFor(r.db, hub, service.BasecampConfig{}))
	adapterhttp.InitGitHubRoutesWith(mux, service.NewGitHubService(repository.NewGitHubRepository(r.db), service.GitHubConfig{}, hub))
	srv := httptest.NewServer(mux)
	t.Cleanup(srv.Close)
	r.url = srv.URL

	task := r.task("Theirs", nil)
	comment := &domain.TaskComment{ItemID: task.ID, Body: "c"}
	comment.ID = uuid.NewString()
	r.create(comment)
	attachment := &domain.TaskAttachment{ItemID: task.ID, Path: "k", FileName: "f.txt"}
	attachment.ID = uuid.NewString()
	r.create(attachment)
	missing := uuid.NewString()

	same := func(name, method, foreignPath, missingPath, body string) {
		t.Helper()
		foreignCode, foreignBody := r.call(method, foreignPath, r.other, body)
		missingCode, missingBody := r.call(method, missingPath, r.other, body)
		if foreignCode != http.StatusNotFound || foreignCode != missingCode || foreignBody != missingBody {
			t.Errorf("%s\n  foreign: %d %s\n  missing: %d %s", name, foreignCode, foreignBody, missingCode, missingBody)
		}
	}

	seen := map[string]bool{}
	for _, route := range routes {
		body, listed := taskIDRouteBodies[route]
		if !listed {
			t.Errorf("%s takes a task id and is not covered here", route)
			continue
		}
		seen[route] = true
		method, pattern, _ := strings.Cut(route, " ")
		path := strings.NewReplacer("{kind}", "task", "{commentId}", comment.ID, "{attachmentId}", attachment.ID,
			"{linkId}", uuid.NewString(), "{recordingId}", "1").Replace(pattern)
		if strings.HasSuffix(path, "/zip/entry") {
			path += "?path=a"
		}
		same(route, method, strings.Replace(path, "{id}", task.ID, 1), strings.Replace(path, "{id}", missing, 1), body)
	}
	for route := range taskIDRouteBodies {
		if !seen[route] {
			t.Errorf("%s is listed but no longer registered", route)
		}
	}

	// Comments are found by their own id, whatever task the path names.
	base := "/api/v1/tasks/" + missing + "/comments/"
	same("PATCH a comment", http.MethodPatch, base+comment.ID, base+uuid.NewString(), `{"body":"z"}`)
	same("DELETE a comment", http.MethodDelete, base+comment.ID, base+uuid.NewString(), "")

	// A parent is the other way a task id is looked up.
	theirs := &domain.Organization{Name: "Org Three", Slug: "org-" + uuid.NewString()[:8]}
	theirs.ID = uuid.NewString()
	r.create(theirs)
	space := &domain.TaskSpace{OrgID: theirs.ID, Name: "Other", Key: "other"}
	space.ID = uuid.NewString()
	r.create(space)
	list := &domain.TaskList{SpaceID: space.ID, Name: "Other"}
	list.ID = uuid.NewString()
	r.create(list)
	pair, err := repository.GenerateTokens(uuid.NewString(), "carol", false,
		[]domain.OrgMembershipClaim{{OrgID: theirs.ID, Role: domain.OrgRoleMember}})
	if err != nil {
		t.Fatal(err)
	}
	r.other = pair.AccessToken
	create := "/api/v1/task-lists/" + list.ID + "/tasks"
	foreignCode, foreignBody := r.call(http.MethodPost, create, r.other, `{"title":"c","parentId":"`+task.ID+`"}`)
	missingCode, missingBody := r.call(http.MethodPost, create, r.other, `{"title":"c","parentId":"`+missing+`"}`)
	if foreignCode != http.StatusNotFound || foreignCode != missingCode || foreignBody != missingBody {
		t.Errorf("POST with a parent\n  foreign: %d %s\n  missing: %d %s", foreignCode, foreignBody, missingCode, missingBody)
	}
}
