package http

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"
)

// Las cuatro rutas de entrar con el navegador son públicas: quien las llama
// todavía no tiene sesión. Con el router entero y una base que no contesta,
// cada una llega a su handler (un cuerpo vacío da 400, no 401). Y pedir está
// frenado por IP: la llamada 21 da 429. Roturas que atrapa: colgarlas detrás
// de AuthMiddleware; quitar el freno de pedir.
func TestTheDesktopSignInRoutesArePublic(t *testing.T) {
	db, err := gorm.Open(postgres.New(postgres.Config{
		DSN: "host=127.0.0.1 port=1 user=x dbname=x sslmode=disable connect_timeout=1",
	}), &gorm.Config{DisableAutomaticPing: true, Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	r := InitRoutes(db)
	call := func(path, ip string) int {
		req := httptest.NewRequest(http.MethodPost, "/api/v1/auth/desktop/"+path, strings.NewReader(`{}`))
		req.Header.Set("Content-Type", "application/json")
		req.RemoteAddr = ip + ":1234"
		rec := httptest.NewRecorder()
		r.ServeHTTP(rec, req)
		return rec.Code
	}
	for _, p := range []string{"requests", "inspect", "approve", "token"} {
		if code := call(p, "198.51.100.9"); code != http.StatusBadRequest {
			t.Errorf("%s sin sesión → %d, se esperaba 400 del handler", p, code)
		}
	}
	for i := 0; i < desktopStartMax; i++ {
		call("requests", "198.51.100.10")
	}
	if code := call("requests", "198.51.100.10"); code != http.StatusTooManyRequests {
		t.Errorf("la llamada %d a pedir desde una IP → %d, se esperaba 429", desktopStartMax+1, code)
	}
}

// desktopStartMax: el tope de pedir por IP en 15 min (handler.desktopStartMaxPerIP).
const desktopStartMax = 20
