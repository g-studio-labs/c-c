package http

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

func TestProvisioningPackageRoutesAreMounted(t *testing.T) {
	db := backupDB(t)
	if err := db.AutoMigrate(&domain.ProvisioningPackage{}, &domain.ProvisioningPackageVersion{}); err != nil {
		t.Fatal(err)
	}
	prevClock := startBackupClockFn
	startBackupClockFn = func(*service.BackupService) {}
	t.Cleanup(func() { startBackupClockFn = prevClock })
	r := chi.NewRouter()
	InitServerRoutes(db, r, events.NewHub())
	pair, err := repository.GenerateTokens("u-ana", "ana", false, []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleAdmin}})
	if err != nil {
		t.Fatal(err)
	}
	do := func(tok, method, path, body string) *httptest.ResponseRecorder {
		req := httptest.NewRequest(method, "/api/v1/organizations/org-1/provisioning-packages"+path, strings.NewReader(body))
		if tok != "" {
			req.Header.Set("Authorization", "Bearer "+tok)
		}
		rec := httptest.NewRecorder()
		r.ServeHTTP(rec, req)
		return rec
	}
	if rec := do("", "GET", "/", ""); rec.Code != http.StatusUnauthorized {
		t.Errorf("without a session → %d", rec.Code)
	}
	rec := do(pair.AccessToken, "POST", "/", `{"name":"infra"}`)
	if rec.Code != http.StatusCreated {
		t.Fatalf("create → %d %s", rec.Code, rec.Body)
	}
	var p domain.ProvisioningPackage
	if err := db.First(&p).Error; err != nil {
		t.Fatal(err)
	}
	for path, want := range map[string]int{
		"/": 200, "/" + p.ID: 200, "/" + p.ID + "/versions/1": 404, "/" + p.ID + "/versions/1/archive": 404,
	} {
		rec := do(pair.AccessToken, "GET", path, "")
		if rec.Code != want {
			t.Errorf("GET %s → %d, want %d", path, rec.Code, want)
		}
		if want == 404 && !strings.Contains(rec.Body.String(), "provisioning-package-version-not-found") {
			t.Errorf("GET %s is not mounted: %s", path, rec.Body)
		}
	}
	if rec := do(pair.AccessToken, "POST", "/"+p.ID+"/versions", `{"archive":""}`); rec.Code != http.StatusBadRequest {
		t.Errorf("publish → %d %s", rec.Code, rec.Body)
	}
}
