package http

import (
	"encoding/base64"
	"net/http"
	"net/http/httptest"
	"strconv"
	"strings"
	"testing"
	"time"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/adapters/middleware"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// The webhook of the knowledge base, mounted as in production: outside the JWT,
// the proof is the signature, and what is not a valid signed notice never
// writes. The secret is set through the authenticated route and is never
// returned.
//
// Breakages it catches: mounting the webhook behind the JWT; answering an
// unknown source with anything but a bare 404; reading a body over 16 KiB;
// letting a viewer or a member of another organization set the secret; letting
// a secret be set for a source of another space; echoing the secret back.
func TestTheCerebroWebhookIsSignedAndTheSecretIsSetByAWriter(t *testing.T) {
	t.Setenv("REPORTS_KEK", base64.StdEncoding.EncodeToString([]byte("0123456789abcdef0123456789abcdef")))
	db, cleanup := githubDB(t)
	defer cleanup()
	if err := db.AutoMigrate(&domain.SpaceSource{}, &domain.CerebroHook{}, &domain.OrgMembership{}, &domain.SpaceMute{},
		&domain.UserEvent{}, &domain.UserEventHead{}); err != nil {
		t.Fatal(err)
	}
	space := &domain.TaskSpace{OrgID: "org-1", Name: "Knowledge", Key: "kb", Rank: "0.5"}
	space.ID = "sp-1"
	if err := db.Create(space).Error; err != nil {
		t.Fatal(err)
	}
	if err := db.Create(&domain.SpaceSource{ID: "src-1", OrgID: "org-1", SpaceID: "sp-1", Role: domain.SourceKnowledge,
		System: domain.SystemCerebro, Ref: "acme-test"}).Error; err != nil {
		t.Fatal(err)
	}
	if err := db.Create(&domain.SpaceSource{ID: "src-elsewhere", OrgID: "org-1", SpaceID: "sp-2", Role: domain.SourceKnowledge,
		System: domain.SystemCerebro, Ref: "other-tenant"}).Error; err != nil {
		t.Fatal(err)
	}
	if err := db.Create(&domain.OrgMembership{OrgID: "org-1", UserID: "u-ana", Role: domain.OrgRoleMember}).Error; err != nil {
		t.Fatal(err)
	}
	service.SetEventJournal(service.NewEventJournal(repository.NewUserEventRepository(db), nil))
	t.Cleanup(func() { service.SetEventJournal(nil) })

	r := chi.NewRouter()
	InitCerebroRoutes(db, r)
	r.With(middleware.AuthMiddleware).Put("/api/v1/task-spaces/{id}/sources/{sourceId}/secret", newCerebroHandler(db).SetSecret)

	const secret = "invented-secret-for-route-tests-0123456789"
	notice := `{"v":1,"tenant":"acme-test","fromCursor":1,"toCursor":4,"counts":{"document":4},"specsApproved":[]}`
	post := func(src, body string, sign func(ts string) string) *httptest.ResponseRecorder {
		ts := strconv.FormatInt(time.Now().Unix(), 10)
		req := httptest.NewRequest(http.MethodPost, "/webhooks/cerebro/"+src, strings.NewReader(body))
		req.Header.Set(domain.CerebroTimestampHeader, ts)
		if sign != nil {
			req.Header.Set(domain.CerebroSignatureHeader, sign(ts))
		}
		rec := httptest.NewRecorder()
		r.ServeHTTP(rec, req)
		return rec
	}
	signed := func(ts string) string { return domain.SignCerebroNotice(secret, ts, []byte(notice)) }

	setSecret := func(userOrg string, role domain.OrgRole, space, src string) *httptest.ResponseRecorder {
		pair, err := repository.GenerateTokens("u-ana", "ana", false, []domain.OrgMembershipClaim{{OrgID: userOrg, Role: role}})
		if err != nil {
			t.Fatal(err)
		}
		req := httptest.NewRequest(http.MethodPut, "/api/v1/task-spaces/"+space+"/sources/"+src+"/secret",
			strings.NewReader(`{"secret":"`+secret+`"}`))
		req.Header.Set("Authorization", "Bearer "+pair.AccessToken)
		req.Header.Set("Content-Type", "application/json")
		rec := httptest.NewRecorder()
		r.ServeHTTP(rec, req)
		return rec
	}

	// No secret yet: the source answers as if it did not exist.
	if rec := post("src-1", notice, signed); rec.Code != http.StatusNotFound || rec.Body.Len() != 0 {
		t.Fatalf("source without a secret: %d %q", rec.Code, rec.Body.String())
	}
	if rec := post("nope", notice, signed); rec.Code != http.StatusNotFound || rec.Body.Len() != 0 {
		t.Fatalf("unknown source: %d %q", rec.Code, rec.Body.String())
	}

	// Who may set the secret: a writer of the org; not a viewer, not another org.
	if rec := setSecret("org-1", domain.OrgRoleViewer, "sp-1", "src-1"); rec.Code != http.StatusForbidden {
		t.Fatalf("a viewer: %d %s", rec.Code, rec.Body.String())
	}
	if rec := setSecret("org-9", domain.OrgRoleAdmin, "sp-1", "src-1"); rec.Code != http.StatusNotFound {
		t.Fatalf("another organization: %d %s", rec.Code, rec.Body.String())
	}
	if rec := setSecret("org-1", domain.OrgRoleMember, "sp-1", "src-missing"); rec.Code != http.StatusNotFound {
		t.Fatalf("a source that does not exist: %d %s", rec.Code, rec.Body.String())
	}
	if rec := setSecret("org-1", domain.OrgRoleMember, "sp-1", "src-elsewhere"); rec.Code != http.StatusNotFound {
		t.Fatalf("a source of another space: %d %s", rec.Code, rec.Body.String())
	}
	rec := setSecret("org-1", domain.OrgRoleMember, "sp-1", "src-1")
	if rec.Code != http.StatusNoContent || strings.Contains(rec.Body.String(), secret) {
		t.Fatalf("a writer: %d %q", rec.Code, rec.Body.String())
	}

	if rec := post("src-1", notice, signed); rec.Code != http.StatusNoContent {
		t.Fatalf("a signed notice, without a JWT: %d %q", rec.Code, rec.Body.String())
	}
	var n int64
	db.Model(&domain.UserEvent{}).Where("type = ?", domain.UserEventCerebroChanged).Count(&n)
	if n != 1 {
		t.Fatalf("events written: %d", n)
	}
	if rec := post("src-1", notice, nil); rec.Code != http.StatusUnauthorized {
		t.Fatalf("no signature: %d", rec.Code)
	}
	if rec := post("src-1", notice, func(ts string) string { return domain.SignCerebroNotice("x"+secret, ts, []byte(notice)) }); rec.Code != http.StatusUnauthorized {
		t.Fatalf("bad signature: %d", rec.Code)
	}
	bad := strings.Replace(notice, "acme-test", "other-tenant", 1)
	if rec := post("src-1", bad, func(ts string) string { return domain.SignCerebroNotice(secret, ts, []byte(bad)) }); rec.Code != http.StatusBadRequest {
		t.Fatalf("signed notice of another tenant: %d", rec.Code)
	}
	big := `{"v":1,"pad":"` + strings.Repeat("x", domain.CerebroNoticeMaxBody) + `"}`
	if rec := post("src-1", big, func(ts string) string { return domain.SignCerebroNotice(secret, ts, []byte(big)) }); rec.Code != http.StatusRequestEntityTooLarge {
		t.Fatalf("a body over the cap: %d", rec.Code)
	}
}
