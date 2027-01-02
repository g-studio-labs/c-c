package http

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/adapters/middleware"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// Un agente marca con su token a una persona de Basecamp como «no se espera
// respuesta» (command-and-control-768). Roturas que atrapa: quitar el PUT de
// patWritable, abrirlo sin tasks:manage, saltarse el admin o la pertenencia,
// alcanzar a una persona de otra org y dejar que el token la empareje con un
// usuario por la misma ruta.
func TestATokenWithTasksManageMarksABasecampPerson(t *testing.T) {
	db, cleanup := githubDB(t)
	defer cleanup()
	if err := db.AutoMigrate(&domain.BasecampConnection{}, &domain.BasecampProject{}, &domain.BasecampPerson{},
		&domain.BasecampLink{}, &domain.BasecampEvent{}, &domain.BasecampThread{}, &domain.OrgMembership{}); err != nil {
		t.Fatal(err)
	}
	for _, p := range []domain.BasecampPerson{
		{OrgID: "org-1", PersonID: 700, Name: "Sample Person", UserID: "u-sample", MatchedBy: "manual"},
		{OrgID: "org-2", PersonID: 800, Name: "Other Person"},
	} {
		p.ID = fmt.Sprintf("bp-%d", p.PersonID)
		if err := db.Create(&p).Error; err != nil {
			t.Fatal(err)
		}
	}
	r := chi.NewRouter()
	InitBasecampRoutesWith(r, service.NewBasecampService(repository.NewBasecampRepository(db), service.BasecampConfig{}, nil, nil, nil))

	admin := []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleAdmin}}
	member := []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleMember}}
	other := []domain.OrgMembershipClaim{{OrgID: "org-2", Role: domain.OrgRoleAdmin}}
	manage := []string{domain.ScopeTasksManage}
	tokens := map[string]*domain.ClaimsJWT{
		"cac_pat_manage":  {UserID: "u-1", Orgs: admin, Scopes: manage},
		"cac_pat_write":   {UserID: "u-1", Orgs: admin, Scopes: []string{domain.ScopeTasksWrite}},
		"cac_pat_member":  {UserID: "u-1", Orgs: member, Scopes: manage},
		"cac_pat_outside": {UserID: "u-2", Orgs: other, Scopes: manage},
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

	put := func(path, tok, body string) *httptest.ResponseRecorder {
		req := httptest.NewRequest(http.MethodPut, "/api/v1/organizations/"+path, strings.NewReader(body))
		req.Header.Set("Authorization", "Bearer "+tok)
		req.Header.Set("Content-Type", "application/json")
		rec := httptest.NewRecorder()
		r.ServeHTTP(rec, req)
		return rec
	}
	stored := func(id int64) domain.BasecampPerson {
		var p domain.BasecampPerson
		if err := db.First(&p, "person_id = ?", id).Error; err != nil {
			t.Fatal(err)
		}
		return p
	}
	const mark = `{"noReplyExpected":true}`

	for _, c := range []struct {
		name, path, tok, body string
		want                  int
	}{
		{"without tasks:manage", "org-1/basecamp/people/700", "cac_pat_write", mark, http.StatusForbidden},
		{"not an admin", "org-1/basecamp/people/700", "cac_pat_member", mark, http.StatusForbidden},
		{"another organization", "org-1/basecamp/people/700", "cac_pat_outside", mark, http.StatusNotFound},
		{"a person of another organization", "org-1/basecamp/people/800", "cac_pat_manage", mark, http.StatusNotFound},
		{"matching with a user", "org-1/basecamp/people/700", "cac_pat_manage", `{"userId":"","noReplyExpected":true}`, http.StatusForbidden},
	} {
		if rec := put(c.path, c.tok, c.body); rec.Code != c.want {
			t.Fatalf("%s → %d %s, want %d", c.name, rec.Code, rec.Body.String(), c.want)
		}
		if p := stored(700); p.NoReplyExpected || p.UserID != "u-sample" {
			t.Fatalf("%s changed the person: %+v", c.name, p)
		}
		if stored(800).NoReplyExpected {
			t.Fatalf("%s marked a person of another organization", c.name)
		}
	}

	for _, on := range []bool{true, false} {
		rec := put("org-1/basecamp/people/700", "cac_pat_manage", fmt.Sprintf(`{"noReplyExpected":%t}`, on))
		if rec.Code != http.StatusOK {
			t.Fatalf("with tasks:manage → %d %s, want 200", rec.Code, rec.Body.String())
		}
		if p := stored(700); p.NoReplyExpected != on || p.UserID != "u-sample" {
			t.Fatalf("after %t: %+v", on, p)
		}
	}
}
