package http

import (
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"testing"
	"time"

	"github.com/go-chi/chi/v5"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/adapters/handler"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// Verifies router-mounted DM and post zip endpoints are registered and reject missing or invalid credentials with 404.
func TestZipDMAndPostRoutesReturn404WithoutValidMediaAuth(t *testing.T) {
	t.Setenv("JWT_SECRET_ACCESS", "a-test")
	t.Setenv("JWT_SECRET_REFRESH", "r-test")

	claims := &domain.ClaimsJWT{
		UserID:   "u-ana",
		Username: "ana",
		Orgs:     []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleMember}},
	}
	pair, err := repository.GenerateTokens(claims.UserID, claims.Username, false, claims.Orgs)
	if err != nil {
		t.Fatal(err)
	}
	eventsTicket, _, err := repository.SignURLTicket(claims, repository.URLScopeEvents, time.Now())
	if err != nil {
		t.Fatal(err)
	}

	r := chi.NewRouter()
	taskH := handler.NewTaskHandler(nil, nil, nil, nil, nil, nil, nil, nil, nil)
	postH := handler.NewPostHandler(nil, nil, nil)
	r.Get("/api/v1/dm/{id}/attachments/{attachmentId}/zip", taskH.ZipDMAttachment)
	r.Get("/api/v1/dm/{id}/attachments/{attachmentId}/zip/entry", taskH.ZipDMAttachmentEntry)
	mountPostRoutes(r, postH)

	for _, path := range []string{
		"/api/v1/dm/c1/attachments/a1/zip",
		"/api/v1/dm/c1/attachments/a1/zip/entry?index=0",
		"/api/v1/posts/attachments/a1/zip",
		"/api/v1/posts/attachments/a1/zip/entry?index=0",
	} {
		routePath := path
		if q := len(path) - len("?index=0"); q > 0 && path[q:] == "?index=0" {
			routePath = path[:q]
		}
		if !r.Match(chi.NewRouteContext(), http.MethodGet, routePath) {
			t.Fatalf("expected route %s to be registered", routePath)
		}
		// Unauthenticated
		rec := httptest.NewRecorder()
		r.ServeHTTP(rec, httptest.NewRequest(http.MethodGet, path, nil))
		if rec.Code != http.StatusNotFound {
			t.Errorf("%s unauthenticated → %d, want 404", path, rec.Code)
		}

		// Access token in query string is rejected
		sep := "?"
		if path[len(path)-1] == '0' {
			sep = "&"
		}
		recTok := httptest.NewRecorder()
		r.ServeHTTP(recTok, httptest.NewRequest(http.MethodGet, path+sep+"token="+pair.AccessToken, nil))
		if recTok.Code != http.StatusNotFound {
			t.Errorf("%s access token in query → %d, want 404", path, recTok.Code)
		}

		// Wrong URL ticket scope (events instead of media) is rejected
		recScope := httptest.NewRecorder()
		r.ServeHTTP(recScope, httptest.NewRequest(http.MethodGet, path+sep+"token="+eventsTicket, nil))
		if recScope.Code != http.StatusNotFound {
			t.Errorf("%s events ticket → %d, want 404", path, recScope.Code)
		}
	}
}

// Verifies all 12 mounted zip routes pass positive control (503 store-disabled for authorized owner/member) and return 404 anti-IDOR otherwise.
func TestZipRoutesEnforceOrgAndOwnerAntiIDOR(t *testing.T) {
	if repository.GetEnv("DB_HOST", "") == "" {
		t.Skip("no database configured")
	}
	t.Setenv("JWT_SECRET_ACCESS", "a-test")
	t.Setenv("JWT_SECRET_REFRESH", "r-test")

	dsn := func(name string) string {
		return fmt.Sprintf("host=%s port=%s user=%s password=%s dbname=%s sslmode=%s",
			repository.GetEnv("DB_HOST", "localhost"), repository.GetEnv("DB_PORT", "5432"),
			repository.GetEnv("DB_USER", "postgres"), repository.GetEnv("DB_PASSWORD", ""),
			name, repository.GetEnv("DB_SSLMODE", "disable"))
	}
	admin, err := gorm.Open(postgres.Open(dsn(repository.GetEnv("DB_NAME", "cac"))), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatalf("DB_HOST is set but unreachable: %v", err)
	}
	const dbName = "cac_test_zip_routes"
	admin.Exec("DROP DATABASE IF EXISTS " + dbName)
	if err := admin.Exec("CREATE DATABASE " + dbName).Error; err != nil {
		t.Fatal(err)
	}
	db, err := gorm.Open(postgres.Open(dsn(dbName)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	if err := db.AutoMigrate(
		&domain.Organization{}, &domain.OrgMembership{}, &domain.User{}, &domain.TaskSpace{}, &domain.TaskList{},
		&domain.Item{}, &domain.ItemAttachment{}, &domain.ChatAttachment{},
		&domain.DMConversation{}, &domain.DMAttachment{},
		&domain.Doc{}, &domain.DocAttachment{},
		&domain.Note{}, &domain.NoteAttachment{},
		&domain.Post{}, &domain.PostComment{}, &domain.PostAttachment{},
	); err != nil {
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

	org1 := &domain.Organization{Name: "Org One", Slug: "org-one"}
	org1.ID = "org-1"
	org2 := &domain.Organization{Name: "Org Two", Slug: "org-two"}
	org2.ID = "org-2"
	u1 := &domain.User{Username: "u1", Email: "u1@example.com", Password: "x"}
	u1.ID = "u-1"
	u2 := &domain.User{Username: "u2", Email: "u2@example.com", Password: "x"}
	u2.ID = "u-2"
	uOut := &domain.User{Username: "outsider", Email: "out@example.com", Password: "x"}
	uOut.ID = "u-outsider"
	m1 := &domain.OrgMembership{OrgID: "org-1", UserID: "u-1", Role: domain.OrgRoleMember}
	mOut := &domain.OrgMembership{OrgID: "org-2", UserID: "u-outsider", Role: domain.OrgRoleMember}

	sp := &domain.TaskSpace{OrgID: "org-1", Name: "Space"}
	sp.ID = "sp-1"
	list := &domain.TaskList{SpaceID: "sp-1", Name: "List"}
	list.ID = "li-1"
	item := &domain.Item{OrgID: "org-1", ListID: "li-1", Title: "Task", Status: domain.ReportPending, Visibility: domain.VisibilityInternal}
	item.ID = "task-1"
	taskAtt := &domain.ItemAttachment{ItemID: "task-1", Path: "k.zip", FileName: "a.zip", URL: "/api/v1/tasks/task-1/attachments/att-t/raw"}
	taskAtt.ID = "att-t"
	chatAtt := &domain.ChatAttachment{SpaceID: "sp-1", Path: "k.zip", FileName: "a.zip", URL: "/api/v1/task-spaces/sp-1/chat/attachments/att-c/raw"}
	chatAtt.ID = "att-c"
	dmConv := &domain.DMConversation{OrgID: "org-1", UserLoID: "u-1", UserHiID: "u-2"}
	dmConv.ID = "dm-1"
	dmAtt := &domain.DMAttachment{ConversationID: "dm-1", Path: "k.zip", FileName: "a.zip", URL: "/api/v1/dm/dm-1/attachments/att-dm/raw"}
	dmAtt.ID = "att-dm"
	doc := &domain.Doc{OrgID: "org-1", OwnerKind: domain.DocOwnerSpace, OwnerID: "sp-1", Body: "Doc"}
	doc.ID = "doc-1"
	docAtt := &domain.DocAttachment{DocID: "doc-1", Path: "k.zip", FileName: "a.zip", URL: "/api/v1/docs/doc-1/attachments/att-d/raw"}
	docAtt.ID = "att-d"
	note := &domain.Note{OwnerID: "u-1", Title: "Private"}
	note.ID = "note-1"
	noteAtt := &domain.NoteAttachment{NoteID: "note-1", Path: "k.zip", FileName: "a.zip", URL: "/api/v1/notes/note-1/attachments/att-n/raw"}
	noteAtt.ID = "att-n"
	post := &domain.Post{OrgID: "org-1", AuthorID: "u-1", Kind: "feedback", Audience: "org", Body: "hi"}
	post.ID = "post-1"
	postAtt := &domain.PostAttachment{PostID: post.ID, OrgID: "org-1", UploadedBy: "u-1", Path: "k.zip", FileName: "a.zip", URL: "/api/v1/posts/attachments/att-p/raw"}
	postAtt.ID = "att-p"

	for _, rec := range []any{
		org1, org2, u1, u2, uOut, m1, mOut,
		sp, list, item, taskAtt, chatAtt, dmConv, dmAtt, doc, docAtt, note, noteAtt, post, postAtt,
	} {
		if err := db.Create(rec).Error; err != nil {
			t.Fatal(err)
		}
	}

	r := chi.NewRouter()
	InitTaskRoutes(db, r, events.NewHub(), nil, nil)
	InitPostRoutes(db, r, events.NewHub())

	owner, err := repository.GenerateTokens("u-1", "u1", false, []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleMember}})
	if err != nil {
		t.Fatal(err)
	}
	outsider, err := repository.GenerateTokens("u-outsider", "outsider", false, []domain.OrgMembershipClaim{{OrgID: "org-2", Role: domain.OrgRoleMember}})
	if err != nil {
		t.Fatal(err)
	}
	superadmin, err := repository.GenerateTokens("u-admin", "admin", true, []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleAdmin}})
	if err != nil {
		t.Fatal(err)
	}

	requestWith := func(token, path string) *httptest.ResponseRecorder {
		req := httptest.NewRequest(http.MethodGet, path, nil)
		if token != "" {
			req.Header.Set("Authorization", "Bearer "+token)
		}
		rec := httptest.NewRecorder()
		r.ServeHTTP(rec, req)
		return rec
	}

	check404 := func(token, path string) {
		t.Helper()
		rec := requestWith(token, path)
		if rec.Code != http.StatusNotFound {
			t.Errorf("%s → %d, want 404 (body=%s)", path, rec.Code, rec.Body.String())
		}
	}

	checkAuthorizedReachedHandler := func(token, path string) {
		t.Helper()
		rec := requestWith(token, path)
		// Store is disabled in unit setup, so reaching store-disabled (503) proves the route exists and authorization passed.
		if rec.Code != http.StatusServiceUnavailable {
			t.Fatalf("%s authorized → %d, want 503 store-disabled (body=%s)", path, rec.Code, rec.Body.String())
		}
		var body domain.APIResponse[any]
		if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil || body.Error != "store-disabled" {
			t.Fatalf("%s authorized body = %s, want error=store-disabled", path, rec.Body.String())
		}
	}

	for _, path := range []string{
		"/api/v1/tasks/task-1/attachments/att-t/zip",
		"/api/v1/tasks/task-1/attachments/att-t/zip/entry?index=0",
		"/api/v1/task-spaces/sp-1/chat/attachments/att-c/zip",
		"/api/v1/task-spaces/sp-1/chat/attachments/att-c/zip/entry?index=0",
		"/api/v1/dm/dm-1/attachments/att-dm/zip",
		"/api/v1/dm/dm-1/attachments/att-dm/zip/entry?index=0",
		"/api/v1/docs/doc-1/attachments/att-d/zip",
		"/api/v1/docs/doc-1/attachments/att-d/zip/entry?index=0",
		"/api/v1/notes/note-1/attachments/att-n/zip",
		"/api/v1/notes/note-1/attachments/att-n/zip/entry?index=0",
		"/api/v1/posts/attachments/att-p/zip",
		"/api/v1/posts/attachments/att-p/zip/entry?index=0",
	} {
		checkAuthorizedReachedHandler(owner.AccessToken, path)
		check404("", path)
		check404(outsider.AccessToken, path)
	}

	// Superadmin must still get 404 on someone else's private note zip.
	check404(superadmin.AccessToken, "/api/v1/notes/note-1/attachments/att-n/zip")
	check404(superadmin.AccessToken, "/api/v1/notes/note-1/attachments/att-n/zip/entry?index=0")
}
