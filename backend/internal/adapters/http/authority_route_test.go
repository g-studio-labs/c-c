package http

import (
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/go-chi/chi/v5"

	"github.com/guz-studio/cac/backend/internal/adapters/handler"
)

// Ninguna ruta del mapa de autoridad ni del registro de acciones se abre sin
// sesión (command-and-control-605).
//
// Roturas que atrapa: una ruta montada fuera del grupo con AuthMiddleware;
// una ruta que se cae del enrutado.
func TestEveryAuthorityRouteNeedsASession(t *testing.T) {
	r := chi.NewRouter()
	mountAuthorityRoutes(r, handler.NewAuthorityHandler(nil))
	want := map[string]bool{
		"GET /api/v1/authority/classify": true, "GET /api/v1/authority/rules": true, "GET /api/v1/authority/mode": true,
		"POST /api/v1/authority/rules": true, "GET /api/v1/actions/": true, "POST /api/v1/actions/": true,
	}
	seen := 0
	err := chi.Walk(r, func(method, route string, _ http.Handler, _ ...func(http.Handler) http.Handler) error {
		key := method + " " + route
		if !want[key] {
			t.Errorf("unexpected route %s", key)
			return nil
		}
		seen++
		rec := httptest.NewRecorder()
		r.ServeHTTP(rec, httptest.NewRequest(method, route, nil))
		if rec.Code != http.StatusUnauthorized {
			t.Errorf("%s without a session → %d, want 401", key, rec.Code)
		}
		return nil
	})
	if err != nil {
		t.Fatal(err)
	}
	if seen != len(want) {
		t.Fatalf("saw %d of %d routes", seen, len(want))
	}
}
