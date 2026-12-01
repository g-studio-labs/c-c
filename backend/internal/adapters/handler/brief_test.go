package handler

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// fakeBriefs guarda un brief por persona y dice por quién le preguntaron.
type fakeBriefs struct {
	byUser   map[string]*domain.BriefView
	askedFor []string
	orgs     map[string]bool
	unseen   map[string]bool
}

func (f *fakeBriefs) Get(userID, day string, orgs map[string]bool) (*domain.BriefView, error) {
	f.askedFor = append(f.askedFor, userID)
	f.orgs = orgs
	return f.byUser[userID], nil
}

func (f *fakeBriefs) Seen(userID, day string) (bool, error) {
	f.askedFor = append(f.askedFor, userID)
	return f.byUser[userID] != nil, nil
}

func (f *fakeBriefs) TodayUnseen(userID string, orgs map[string]bool) *domain.BriefSummary {
	f.askedFor = append(f.askedFor, userID)
	if v := f.byUser[userID]; v != nil && f.unseen[userID] {
		return &domain.BriefSummary{ID: v.ID, Day: v.Day, Counts: v.Counts}
	}
	return nil
}

func briefReq(t *testing.T, h *BriefHandler, method, query string, claims *domain.ClaimsJWT) *httptest.ResponseRecorder {
	t.Helper()
	r := httptest.NewRequest(method, "/api/v1/me/brief?"+query, nil)
	r = r.WithContext(context.WithValue(r.Context(), repository.UserContextKey, claims))
	rec := httptest.NewRecorder()
	if method == http.MethodGet {
		h.Get(rec, r)
	} else {
		h.Seen(rec, r)
	}
	return rec
}

// Nadie lee el brief de otra persona: ni un superadmin, ni con un token, ni
// nombrándola en la petición. Y lo que se lee se filtra con las membresías de
// quien pregunta. Roturas que atrapa: aceptar `?user=` (o cualquier forma de
// elegir a la persona), servir algo a una llave de proyecto, o no pasar las
// organizaciones de quien pregunta.
func TestNobodyReadsSomeoneElsesBrief(t *testing.T) {
	f := &fakeBriefs{byUser: map[string]*domain.BriefView{
		"u-ana": {ID: "brief-ana", Day: "2026-12-01", Counts: domain.BriefCounts{AwaitingMe: 3}},
	}}
	h := &BriefHandler{svc: f}
	root := &domain.ClaimsJWT{UserID: "u-root", Superadmin: true,
		Orgs: []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleAdmin}}}
	tokenOfBea := &domain.ClaimsJWT{UserID: "u-bea", ViaToken: true,
		Orgs: []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleMember}}}

	for _, c := range []*domain.ClaimsJWT{root, tokenOfBea} {
		for _, q := range []string{"", "user=u-ana", "userId=u-ana", "user_id=u-ana"} {
			f.askedFor = nil
			rec := briefReq(t, h, http.MethodGet, q, c)
			if rec.Code != http.StatusOK {
				t.Fatalf("%s ?%s: %d", c.UserID, q, rec.Code)
			}
			var body struct{ Data *domain.BriefView }
			if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
				t.Fatal(err)
			}
			if body.Data != nil || len(f.askedFor) != 1 || f.askedFor[0] != c.UserID {
				t.Fatalf("%s ?%s leyó el brief de otra persona: %+v (se preguntó por %v)", c.UserID, q, body.Data, f.askedFor)
			}
			f.askedFor = nil
			briefReq(t, h, http.MethodPost, q, c)
			if len(f.askedFor) != 1 || f.askedFor[0] != c.UserID {
				t.Fatalf("%s ?%s marcó visto el brief de otra persona (%v)", c.UserID, q, f.askedFor)
			}
		}
	}

	ana := &domain.ClaimsJWT{UserID: "u-ana", Orgs: []domain.OrgMembershipClaim{{OrgID: "org-1"}, {OrgID: "org-2"}}}
	rec := briefReq(t, h, http.MethodGet, "", ana)
	var body struct{ Data *domain.BriefView }
	_ = json.Unmarshal(rec.Body.Bytes(), &body)
	if body.Data == nil || body.Data.ID != "brief-ana" {
		t.Fatalf("Ana no lee el suyo: %d %s", rec.Code, rec.Body.String())
	}
	if len(f.orgs) != 2 || !f.orgs["org-1"] || !f.orgs["org-2"] {
		t.Fatalf("se filtra con las membresías de quien pregunta: %v", f.orgs)
	}

	key := &domain.ClaimsJWT{UserID: "u-ana", ProjectID: "proj-1", ProjectOrgID: "org-1"}
	if rec := briefReq(t, h, http.MethodGet, "", key); rec.Code != http.StatusUnauthorized {
		t.Fatalf("una llave de proyecto no es una persona: %d", rec.Code)
	}
}

// /context?only=inProgress lleva las cuentas del brief de hoy sin ver, de
// quien pregunta, en la misma respuesta; sin inProgress, no. Roturas que
// atrapa: no ponerlo (el hook tendría que hacer otra petición), ponerlo
// siempre, o pedirlo por otra persona.
func TestTheContextCarriesTodaysUnseenBrief(t *testing.T) {
	f := &fakeBriefs{
		byUser: map[string]*domain.BriefView{"u-ana": {ID: "brief-ana", Day: "2026-12-01", Counts: domain.BriefCounts{Due: 2}}},
		unseen: map[string]bool{"u-ana": true},
	}
	h := &ContextHandler{svc: &fakeContext{}, briefs: f}
	ana := &domain.ClaimsJWT{UserID: "u-ana", Orgs: []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleMember}}}

	read := func(query string) *domain.BriefSummary {
		rec := contextReq(t, h, query, ana)
		if rec.Code != http.StatusOK {
			t.Fatalf("%s: %d %s", query, rec.Code, rec.Body.String())
		}
		var body struct{ Data domain.ContextMap }
		if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
			t.Fatal(err)
		}
		return body.Data.Brief
	}
	if b := read("repo=guz-studio/cac&only=inProgress"); b == nil || b.ID != "brief-ana" || b.Counts.Due != 2 {
		t.Fatalf("con inProgress va el brief de hoy: %+v", b)
	}
	if f.askedFor[len(f.askedFor)-1] != "u-ana" {
		t.Fatalf("se pidió el brief de %v", f.askedFor)
	}
	if b := read("repo=guz-studio/cac&only=tree"); b != nil {
		t.Fatalf("sin inProgress no va: %+v", b)
	}
	f.unseen["u-ana"] = false
	if b := read("repo=guz-studio/cac&only=inProgress"); b != nil {
		t.Fatalf("visto, ya no va: %+v", b)
	}
}

// PATCH /auth/me con una zona que no existe contesta 400 y dice por qué, sin
// llegar a la base. Rotura que atrapa: tragarse el error como un 500.
func TestABadTimezoneIsABadRequest(t *testing.T) {
	h := &authHandler{authService: service.NewAuthService(nil)}
	r := httptest.NewRequest(http.MethodPatch, "/api/v1/auth/me", strings.NewReader(`{"timezone":"Marte/Olympus"}`))
	r.Header.Set("Content-Type", "application/json")
	r = r.WithContext(context.WithValue(r.Context(), repository.UserContextKey, &domain.ClaimsJWT{UserID: "u-ana"}))
	rec := httptest.NewRecorder()
	h.UpdateMe(rec, r)
	if rec.Code != http.StatusBadRequest || !strings.Contains(rec.Body.String(), "timezone-invalid") {
		t.Fatalf("%d %s", rec.Code, rec.Body.String())
	}
}
