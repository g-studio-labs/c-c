package http

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/adapters/middleware"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// «Pedir cambios» por la ruta de verdad (command-and-control-616): lo da una
// persona en su sesión, nunca un token, tampoco el de un superadmin, que es el
// caso que se abrió con la firma (#84). Y sin nota no hay veredicto.
//
// Roturas que atrapa: quitar la puerta del handler (el token de un superadmin
// pediría cambios: su claim copia `Superadmin`); dejar que lo pida quien no
// puede firmar; aceptar una nota vacía; que la respuesta no traiga los cambios
// pedidos con su nota.
func TestOnlyAPersonInTheAppRequestsChanges(t *testing.T) {
	db := docReaderDB(t)
	r := chi.NewRouter()
	InitTaskRoutes(db, r, events.NewHub(), nil, nil)

	// Un token personal de un superadmin, con todos los scopes de docs.
	middleware.UsePATAuthenticator(func(string) (*domain.ClaimsJWT, error) {
		return &domain.ClaimsJWT{UserID: "u-super", Superadmin: true,
			Scopes: []string{domain.ScopeDocsWrite, domain.ScopeDocsManage}}, nil
	})
	t.Cleanup(func() { middleware.UsePATAuthenticator(nil) })

	jwt := func(user string, superadmin bool, role domain.OrgRole) string {
		pair, err := repository.GenerateTokens(user, user, superadmin,
			[]domain.OrgMembershipClaim{{OrgID: "org-1", Role: role}})
		if err != nil {
			t.Fatal(err)
		}
		return pair.AccessToken
	}
	super, member := jwt("u-super", true, domain.OrgRoleMember), jwt("u-member", false, domain.OrgRoleMember)
	do := func(token, body string, path string) *httptest.ResponseRecorder {
		req := httptest.NewRequest(http.MethodPost, path, strings.NewReader(body))
		req.Header.Set("Authorization", "Bearer "+token)
		req.Header.Set("Content-Type", "application/json")
		rec := httptest.NewRecorder()
		r.ServeHTTP(rec, req)
		return rec
	}

	sp := &domain.TaskSpace{OrgID: "org-1", Name: "Proteus"}
	if err := db.Create(sp).Error; err != nil {
		t.Fatal(err)
	}
	l := &domain.TaskList{SpaceID: sp.ID, Name: "Apps"}
	if err := db.Create(l).Error; err != nil {
		t.Fatal(err)
	}
	path := "/api/v1/docs/list/" + l.ID + "/changes-request"
	note := `{"note":"Falta el paso del DNS."}`

	refusedWith := func(rec *httptest.ResponseRecorder, code string) bool {
		return rec.Code == http.StatusForbidden && strings.Contains(rec.Body.String(), `"`+code+`"`)
	}
	if rec := do(repository.PATPrefix+"super", note, path); !refusedWith(rec, "changes-needs-a-person") {
		t.Errorf("el token de un superadmin pide cambios → %d %s", rec.Code, rec.Body.String())
	}
	if rec := do(member, note, path); !refusedWith(rec, "changes-needs-superadmin") {
		t.Errorf("un miembro que no firma pide cambios → %d %s", rec.Code, rec.Body.String())
	}
	if rec := do(super, `{"note":""}`, path); rec.Code != http.StatusBadRequest || !strings.Contains(rec.Body.String(), "changes-need-a-note") {
		t.Errorf("sin nota → %d %s", rec.Code, rec.Body.String())
	}
	if rec := do(super, `{"note":"   "}`, path); rec.Code != http.StatusBadRequest || !strings.Contains(rec.Body.String(), "changes-need-a-note") {
		t.Errorf("con una nota de espacios → %d %s", rec.Code, rec.Body.String())
	}

	rec := do(super, note, path)
	if rec.Code != http.StatusOK {
		t.Fatalf("un superadmin en su sesión no pide cambios → %d %s", rec.Code, rec.Body.String())
	}
	var out struct {
		Data domain.Doc `json:"data"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil {
		t.Fatal(err)
	}
	if out.Data.ChangesRequestedAt == nil || out.Data.ChangesRequestNote != "Falta el paso del DNS." || out.Data.ChangesRequestedBy != "u-super" {
		t.Errorf("la respuesta no trae los cambios pedidos: %+v", out.Data)
	}
}
