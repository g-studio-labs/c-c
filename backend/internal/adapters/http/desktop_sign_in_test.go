package http

import (
	"encoding/hex"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/go-chi/chi/v5"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/adapters/middleware"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

/*
Entrar en la nativa con el navegador (command-and-control-632), visto desde
fuera: las cuatro rutas públicas sobre una base desechable, con el reloj en la
mano. La app pide (`requests`), la web enseña (`inspect`) y aprueba con la
contraseña (`approve`), y la app canjea el código con su verifier (`token`).

ana entra con «ana-de-siempre»; caro está pendiente (su contraseña la sabemos,
y aun así no entra).
*/

const anaPassword = "ana-de-siempre"

type desktopFixture struct {
	db  *gorm.DB
	r   *chi.Mux
	mu  sync.Mutex
	now time.Time
}

func (f *desktopFixture) clock() time.Time {
	f.mu.Lock()
	defer f.mu.Unlock()
	return f.now
}

func (f *desktopFixture) advance(d time.Duration) {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.now = f.now.Add(d)
}

func desktopSetup(t *testing.T) *desktopFixture {
	t.Helper()
	if repository.GetEnv("DB_HOST", "") == "" {
		t.Skip("no database configured")
	}
	dsn := func(name string) string {
		return fmt.Sprintf("host=%s port=%s user=%s password=%s dbname=%s sslmode=%s",
			repository.GetEnv("DB_HOST", "localhost"), repository.GetEnv("DB_PORT", "5432"),
			repository.GetEnv("DB_USER", "postgres"), repository.GetEnv("DB_PASSWORD", ""),
			name, repository.GetEnv("DB_SSLMODE", "disable"))
	}
	admin, err := gorm.Open(postgres.Open(dsn(repository.GetEnv("DB_NAME", "cac"))), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatalf("DB_HOST is set but the database does not answer (a skipped test is not a green one): %v", err)
	}
	name := fmt.Sprintf("cac_test_desktop_sign_in_%d", time.Now().UnixNano())
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatalf("DB_HOST is set but a throwaway database cannot be created: %v", err)
	}
	db, err := gorm.Open(postgres.Open(dsn(name)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if inner, _ := db.DB(); inner != nil {
			inner.Close()
		}
		admin.Exec("DROP DATABASE IF EXISTS " + name)
		if inner, _ := admin.DB(); inner != nil {
			inner.Close()
		}
	})
	if err := db.AutoMigrate(&domain.User{}, &domain.Organization{}, &domain.OrgMembership{},
		&domain.RefreshSession{}, &domain.PersonalAccessToken{}, &domain.DesktopSignInRequest{}); err != nil {
		t.Fatal(err)
	}
	now := time.Now()
	ana, _ := repository.HashPassword(anaPassword)
	caro, _ := repository.HashPassword("caro-la-sabemos")
	for _, q := range []*gorm.DB{
		db.Exec(`INSERT INTO users (id, username, email, name, password, created_at, updated_at) VALUES
			('u-ana','ana','ana@x.io','Ana',?,?,?)`, ana, now, now),
		db.Exec(`INSERT INTO users (id, username, email, name, password, setup_pending, created_at, updated_at) VALUES
			('u-caro','caro','caro@x.io','Caro',?,true,?,?)`, caro, now, now),
		db.Exec(`INSERT INTO organizations (id, name, slug, created_at, updated_at) VALUES ('org-1','Uno','uno',?,?)`, now, now),
		db.Exec(`INSERT INTO org_memberships (org_id, user_id, role, created_at) VALUES ('org-1','u-ana','admin',?)`, now),
	} {
		if q.Error != nil {
			t.Fatalf("la fixture no se pudo insertar: %v", q.Error)
		}
	}
	f := &desktopFixture{db: db, now: now}
	r := chi.NewRouter()
	initAuthRoutes(db, r, events.NewHub(), f.clock)
	f.r = r
	return f
}

func (f *desktopFixture) post(t *testing.T, path, body, ip, bearer string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(http.MethodPost, "/api/v1/auth/"+path, strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	if ip == "" {
		ip = "203.0.113.7"
	}
	req.RemoteAddr = ip + ":1234"
	if bearer != "" {
		req.Header.Set("Authorization", "Bearer "+bearer)
	}
	rec := httptest.NewRecorder()
	f.r.ServeHTTP(rec, req)
	return rec
}

// Un verifier por flujo: 43 caracteres válidos, distintos en cada prueba.
func verifierFor(tag string) string {
	v := "v-" + tag + "-" + strings.Repeat("x", 43)
	return v[:43]
}

func startBody(verifier string, port int) string {
	return fmt.Sprintf(`{"codeChallenge":%q,"codeChallengeMethod":"S256","state":"state-0123456789-abcdef","port":%d,"deviceName":"portátil de ana","deviceOs":"linux","appVersion":"0.1.14"}`,
		domain.PKCEChallengeS256(verifier), port)
}

func (f *desktopFixture) start(t *testing.T, verifier string) string {
	t.Helper()
	rec := f.post(t, "desktop/requests", startBody(verifier, 51234), "", "")
	var out domain.APIResponse[domain.StartDesktopSignInResponse]
	_ = json.Unmarshal(rec.Body.Bytes(), &out)
	if rec.Code != http.StatusCreated || out.Data.RequestID == "" {
		t.Fatalf("empezar → %d %s", rec.Code, rec.Body.String())
	}
	if out.Data.AuthorizeURL != "https://cac.guz-studio.dev/app/desktop-authorize#"+out.Data.RequestID &&
		!strings.HasSuffix(out.Data.AuthorizeURL, "/app/desktop-authorize#"+out.Data.RequestID) {
		t.Fatalf("la página de autorizar: %s", out.Data.AuthorizeURL)
	}
	return out.Data.RequestID
}

func approveBody(requestID, username, password string) string {
	return fmt.Sprintf(`{"requestId":%q,"username":%q,"password":%q}`, requestID, username, password)
}

// approve: aprueba como ana y devuelve la redirección.
func (f *desktopFixture) approve(t *testing.T, requestID string) string {
	t.Helper()
	rec := f.post(t, "desktop/approve", approveBody(requestID, "ana", anaPassword), "", "")
	var out domain.APIResponse[domain.ApproveDesktopSignInResponse]
	_ = json.Unmarshal(rec.Body.Bytes(), &out)
	if rec.Code != http.StatusOK || out.Data.Redirect == "" {
		t.Fatalf("aprobar → %d %s", rec.Code, rec.Body.String())
	}
	return out.Data.Redirect
}

func codeOf(t *testing.T, redirect string) string {
	t.Helper()
	u, err := url.Parse(redirect)
	if err != nil {
		t.Fatal(err)
	}
	return u.Query().Get("code")
}

func (f *desktopFixture) exchange(t *testing.T, code, verifier string) *httptest.ResponseRecorder {
	t.Helper()
	return f.post(t, "desktop/token", fmt.Sprintf(`{"code":%q,"codeVerifier":%q}`, code, verifier), "", "")
}

func sessionOf(t *testing.T, rec *httptest.ResponseRecorder) domain.AuthResponse {
	t.Helper()
	var out domain.APIResponse[domain.AuthResponse]
	if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil || out.Data.AccessToken == "" {
		t.Fatalf("no hay sesión: %d %s", rec.Code, rec.Body.String())
	}
	return out.Data
}

// signIn: el flujo entero, hasta la sesión.
func (f *desktopFixture) signIn(t *testing.T, tag string) (domain.AuthResponse, string, string) {
	t.Helper()
	v := verifierFor(tag)
	code := codeOf(t, f.approve(t, f.start(t, v)))
	rec := f.exchange(t, code, v)
	if rec.Code != http.StatusOK {
		t.Fatalf("canjear → %d %s", rec.Code, rec.Body.String())
	}
	return sessionOf(t, rec), code, v
}

func errorOf(rec *httptest.ResponseRecorder) string {
	var out domain.APIResponse[any]
	_ = json.Unmarshal(rec.Body.Bytes(), &out)
	return out.Error
}

// Sólo S256: `plain` dejaría el verifier en el navegador. Rotura que atrapa:
// aceptar `plain` o no mirar el método.
func TestOnlyS256IsAccepted(t *testing.T) {
	f := desktopSetup(t)
	v := verifierFor("s256")
	for _, method := range []string{"plain", "", "s256"} {
		body := strings.Replace(startBody(v, 51234), `"S256"`, fmt.Sprintf("%q", method), 1)
		if rec := f.post(t, "desktop/requests", body, "", ""); rec.Code != http.StatusBadRequest || errorOf(rec) != "pkce-method" {
			t.Errorf("método %q → %d %s", method, rec.Code, rec.Body.String())
		}
	}
	// Con `plain`, el «challenge» sería el verifier mismo: tampoco cuela así.
	body := strings.Replace(startBody(v, 51234), domain.PKCEChallengeS256(v), v, 1)
	if rec := f.post(t, "desktop/requests", strings.Replace(body, `"S256"`, `"plain"`, 1), "", ""); rec.Code != http.StatusBadRequest {
		t.Errorf("plain con el verifier como challenge → %d", rec.Code)
	}
	var n int64
	f.db.Model(&domain.DesktopSignInRequest{}).Count(&n)
	if n != 0 {
		t.Errorf("quedaron %d pedidos sin S256", n)
	}
}

// Un código se canjea una vez. Si vuelve, alguien más lo tiene: no da sesión,
// y la que salió de él se cierra. Roturas que atrapa: no marcar el canje; que
// una repetición no revoque la familia.
func TestADesktopCodeIsSingleUseAndAReplayRevokes(t *testing.T) {
	f := desktopSetup(t)
	session, code, v := f.signIn(t, "replay")

	refresh := func() int {
		req := httptest.NewRequest(http.MethodPost, "/api/v1/auth/refresh", nil)
		req.Header.Set("Authorization", "Bearer "+session.RefreshToken)
		rec := httptest.NewRecorder()
		f.r.ServeHTTP(rec, req)
		return rec.Code
	}
	if rec := f.exchange(t, code, v); rec.Code != http.StatusBadRequest || errorOf(rec) != "code-invalid" {
		t.Fatalf("el segundo canje → %d %s", rec.Code, rec.Body.String())
	}
	if code := refresh(); code != http.StatusUnauthorized {
		t.Errorf("el refresh de la sesión del código repetido → %d, se esperaba 401", code)
	}
}

// Dos canjes a la vez del mismo código: una sola sesión. Rotura que atrapa:
// leer y luego escribir, sin bloquear la fila.
func TestTwoExchangesAtOnceMakeOneSession(t *testing.T) {
	f := desktopSetup(t)
	v := verifierFor("race")
	code := codeOf(t, f.approve(t, f.start(t, v)))

	const n = 8
	var wg sync.WaitGroup
	codes := make([]int, n)
	gate := make(chan struct{})
	for i := 0; i < n; i++ {
		wg.Add(1)
		go func(i int) {
			defer wg.Done()
			<-gate
			codes[i] = f.exchange(t, code, v).Code
		}(i)
	}
	close(gate)
	wg.Wait()
	ok := 0
	for _, c := range codes {
		if c == http.StatusOK {
			ok++
		}
	}
	var sessions int64
	f.db.Model(&domain.RefreshSession{}).Where("user_id = 'u-ana'").Count(&sessions)
	if ok != 1 || sessions != 1 {
		t.Fatalf("%d canjes buenos y %d sesiones (%v); se esperaba uno y una", ok, sessions, codes)
	}
}

// Un verifier malo quema el código: después, ni el bueno vale. Roturas que
// atrapa: saltarse PKCE; dejar el código vivo tras un fallo (se podrían probar
// verifiers).
func TestAWrongVerifierBurnsTheCode(t *testing.T) {
	f := desktopSetup(t)
	v := verifierFor("burn")
	code := codeOf(t, f.approve(t, f.start(t, v)))
	if rec := f.exchange(t, code, verifierFor("otro")); rec.Code != http.StatusBadRequest || errorOf(rec) != "code-invalid" {
		t.Fatalf("un verifier malo → %d %s", rec.Code, rec.Body.String())
	}
	if rec := f.exchange(t, code, v); rec.Code != http.StatusBadRequest {
		t.Fatalf("el bueno después del malo → %d %s", rec.Code, rec.Body.String())
	}
	var sessions int64
	f.db.Model(&domain.RefreshSession{}).Count(&sessions)
	if sessions != 0 {
		t.Errorf("salieron %d sesiones", sessions)
	}
}

// El código vale sesenta segundos. Roturas que atrapa: no mirar su
// caducidad; darle más; usar el reloj de pared.
func TestTheCodeLastsSixtySeconds(t *testing.T) {
	f := desktopSetup(t)
	v := verifierFor("59")
	code := codeOf(t, f.approve(t, f.start(t, v)))
	f.advance(59 * time.Second)
	if rec := f.exchange(t, code, v); rec.Code != http.StatusOK {
		t.Fatalf("a los 59 s → %d %s", rec.Code, rec.Body.String())
	}

	v = verifierFor("61")
	code = codeOf(t, f.approve(t, f.start(t, v)))
	f.advance(61 * time.Second)
	if rec := f.exchange(t, code, v); rec.Code != http.StatusBadRequest || errorOf(rec) != "code-invalid" {
		t.Fatalf("a los 61 s → %d %s", rec.Code, rec.Body.String())
	}
}

// El pedido vale diez minutos para aprobarse. Roturas que atrapa: no mirar
// su caducidad (en el servicio o en la sentencia que aprueba); darle más;
// que `inspect` no lo diga.
func TestTheRequestLastsTenMinutes(t *testing.T) {
	f := desktopSetup(t)
	inspect := func(id string) string {
		rec := f.post(t, "desktop/inspect", fmt.Sprintf(`{"requestId":%q}`, id), "", "")
		var out domain.APIResponse[domain.DesktopSignInInfo]
		_ = json.Unmarshal(rec.Body.Bytes(), &out)
		return out.Data.Status
	}

	fresh := f.start(t, verifierFor("fresh"))
	f.advance(9*time.Minute + 59*time.Second)
	if s := inspect(fresh); s != domain.DesktopSignInPending {
		t.Errorf("a los 9:59 inspect dice %q", s)
	}
	f.approve(t, fresh)

	late := f.start(t, verifierFor("late"))
	f.advance(10*time.Minute + time.Second)
	if s := inspect(late); s != domain.DesktopSignInExpired {
		t.Errorf("a los 10:01 inspect dice %q", s)
	}
	// Con la contraseña buena y con una mala, lo mismo: un pedido muerto no
	// dice si se acertó.
	for _, pass := range []string{anaPassword, "no-es-la-suya"} {
		rec := f.post(t, "desktop/approve", approveBody(late, "ana", pass), "", "")
		if rec.Code != http.StatusGone || errorOf(rec) != "request-expired" {
			t.Fatalf("aprobar a los 10:01 → %d %s", rec.Code, rec.Body.String())
		}
	}
}

// Aprobar dos veces no da un segundo código, tampoco a la vez; y uno ya
// aprobado no dice si la contraseña era buena. Roturas que atrapa: reemitir;
// no condicionar la sentencia que aprueba; mirar la contraseña antes.
func TestApprovingTwiceGivesNoSecondCode(t *testing.T) {
	f := desktopSetup(t)
	v := verifierFor("twice")
	id := f.start(t, v)
	code := codeOf(t, f.approve(t, id))
	for _, pass := range []string{anaPassword, "no-es-la-suya"} {
		rec := f.post(t, "desktop/approve", approveBody(id, "ana", pass), "", "")
		if rec.Code != http.StatusConflict || errorOf(rec) != "already-approved" || strings.Contains(rec.Body.String(), "code=") {
			t.Fatalf("la segunda aprobación → %d %s", rec.Code, rec.Body.String())
		}
	}

	race := f.start(t, verifierFor("race-approve"))
	const n = 6
	var wg sync.WaitGroup
	codes := make([]int, n)
	gate := make(chan struct{})
	for i := 0; i < n; i++ {
		wg.Add(1)
		go func(i int) {
			defer wg.Done()
			<-gate
			codes[i] = f.post(t, "desktop/approve", approveBody(race, "ana", anaPassword), fmt.Sprintf("10.9.0.%d", i), "").Code
		}(i)
	}
	close(gate)
	wg.Wait()
	ok := 0
	for _, c := range codes {
		if c == http.StatusOK {
			ok++
		}
	}
	if ok != 1 {
		t.Fatalf("%d aprobaciones a la vez dieron código (%v); se esperaba una", ok, codes)
	}
	if rec := f.exchange(t, code, v); rec.Code != http.StatusOK {
		t.Fatalf("el primer código dejó de valer → %d %s", rec.Code, rec.Body.String())
	}
}

// La redirección es el loopback guardado al empezar, y nada más: ni el puerto
// ni una redirección mandados al aprobar la cambian, y un puerto que no es de
// usuario no entra. Rotura que atrapa: una redirección abierta, que es la
// puerta de pescar la sesión.
func TestTheRedirectIsOnlyTheStoredLoopback(t *testing.T) {
	f := desktopSetup(t)
	for _, port := range []int{0, 80, 1023, 70000} {
		if rec := f.post(t, "desktop/requests", startBody(verifierFor("p"), port), "", ""); rec.Code != http.StatusBadRequest {
			t.Errorf("puerto %d → %d", port, rec.Code)
		}
	}
	id := f.start(t, verifierFor("loop"))
	body := fmt.Sprintf(`{"requestId":%q,"username":"ana","password":%q,"port":443,"redirect":"https://evil.example/cb","redirectUri":"https://evil.example/cb"}`, id, anaPassword)
	rec := f.post(t, "desktop/approve", body, "", "")
	var out domain.APIResponse[domain.ApproveDesktopSignInResponse]
	_ = json.Unmarshal(rec.Body.Bytes(), &out)
	u, err := url.Parse(out.Data.Redirect)
	if rec.Code != http.StatusOK || err != nil {
		t.Fatalf("aprobar → %d %s", rec.Code, rec.Body.String())
	}
	if u.Scheme != "http" || u.Host != "127.0.0.1:51234" || u.Path != "/callback" || u.Fragment != "" || u.User != nil {
		t.Fatalf("la redirección va a otro sitio: %s", out.Data.Redirect)
	}
	q := u.Query()
	if len(q) != 2 || q.Get("state") != "state-0123456789-abcdef" || len(q.Get("code")) != 43 {
		t.Fatalf("la query de la redirección: %s", u.RawQuery)
	}
}

// La sesión que nace es la de la persona en el escritorio: ni web (que no
// llega a servidores ni a tokens) ni un token personal. Roturas que atrapa:
// emitirla como web; emitir un PAT.
func TestTheDesktopSessionIsThePersonNotAToken(t *testing.T) {
	f := desktopSetup(t)
	session, _, _ := f.signIn(t, "person")
	if session.Session.Username != "ana" || strings.HasPrefix(session.AccessToken, repository.PATPrefix) {
		t.Fatalf("la sesión: %+v", session.Session)
	}
	var seen *domain.ClaimsJWT
	h := middleware.AuthMiddleware(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		seen, _ = r.Context().Value(repository.UserContextKey).(*domain.ClaimsJWT)
	}))
	req := httptest.NewRequest(http.MethodGet, "/api/v1/auth/tokens", nil)
	req.Header.Set("Authorization", "Bearer "+session.AccessToken)
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	if rec.Code != http.StatusOK || seen == nil || seen.Web || seen.ViaToken || seen.UserID != "u-ana" {
		t.Fatalf("la sesión canjeada → %d, claims %+v", rec.Code, seen)
	}

	req = httptest.NewRequest(http.MethodGet, "/api/v1/auth/tokens", nil)
	req.Header.Set("Authorization", "Bearer "+session.AccessToken)
	rec = httptest.NewRecorder()
	f.r.ServeHTTP(rec, req)
	if rec.Code != http.StatusOK {
		t.Fatalf("GET /auth/tokens con la sesión canjeada → %d %s", rec.Code, rec.Body.String())
	}
}

// Una sesión web en el navegador no basta para aprobar: hace falta la
// contraseña. Rotura que atrapa: aprobar con el Bearer del navegador.
func TestApprovingNeedsThePasswordEvenWithAWebSession(t *testing.T) {
	f := desktopSetup(t)
	id := f.start(t, verifierFor("web"))
	web, err := repository.GenerateTokensFor("u-ana", "ana", false, nil, true)
	if err != nil {
		t.Fatal(err)
	}
	for _, body := range []string{
		fmt.Sprintf(`{"requestId":%q}`, id),
		fmt.Sprintf(`{"requestId":%q,"username":"ana"}`, id),
		approveBody(id, "ana", "no-es-la-suya"),
	} {
		rec := f.post(t, "desktop/approve", body, "", web.AccessToken)
		if rec.Code == http.StatusOK || strings.Contains(rec.Body.String(), "code=") {
			t.Errorf("con sesión web y sin contraseña buena → %d %s", rec.Code, rec.Body.String())
		}
	}
	var row domain.DesktopSignInRequest
	f.db.First(&row)
	if row.ApprovedAt != nil || row.CodeHash != nil {
		t.Fatalf("el pedido quedó aprobado: %+v", row)
	}
}

// Aprobar rechaza lo mismo que el login, y acepta lo mismo: una cuenta
// pendiente no entra, una contraseña mala tampoco, y el usuario no distingue
// mayúsculas (incidente d4ca965f). Rotura que atrapa: que las dos puertas se
// separen.
func TestApproveRefusesWhatLoginRefuses(t *testing.T) {
	f := desktopSetup(t)
	cases := []struct {
		user, pass string
		ok         bool
	}{
		{"caro", "caro-la-sabemos", false},
		{"ana", "otra-cosa", false},
		{"nadie", anaPassword, false},
		{"ANA", anaPassword, true},
	}
	for _, c := range cases {
		login := f.post(t, "login", fmt.Sprintf(`{"username":%q,"password":%q}`, c.user, c.pass), "198.51.100.1", "")
		approve := f.post(t, "desktop/approve", approveBody(f.start(t, verifierFor(c.user)), c.user, c.pass), "198.51.100.2", "")
		if (login.Code == http.StatusOK) != c.ok || (approve.Code == http.StatusOK) != c.ok {
			t.Errorf("%s/%s: login → %d, aprobar → %d; se esperaba que entrara: %v", c.user, c.pass, login.Code, approve.Code, c.ok)
		}
		if !c.ok && approve.Code != http.StatusUnauthorized {
			t.Errorf("%s: aprobar → %d, se esperaba 401 como el login", c.user, approve.Code)
		}
	}
}

// Un solo limitador para el login y para aprobar, y los canjes fallidos
// cuentan en la IP: un intruso no tiene dos presupuestos. Rotura que atrapa:
// un limitador aparte, o claves distintas.
func TestApproveAndLoginShareOneLimiter(t *testing.T) {
	f := desktopSetup(t)
	id := f.start(t, verifierFor("limit"))
	for i := 0; i < 8; i++ {
		f.post(t, "desktop/approve", approveBody(id, "ana", "mala"), fmt.Sprintf("10.0.0.%d", i), "")
	}
	if rec := f.post(t, "login", `{"username":"ana","password":"`+anaPassword+`"}`, "10.0.1.1", ""); rec.Code != http.StatusTooManyRequests {
		t.Errorf("login tras 8 fallos al aprobar → %d, se esperaba 429", rec.Code)
	}

	for i := 0; i < 8; i++ {
		f.post(t, "login", `{"username":"bea","password":"mala-mala-123"}`, fmt.Sprintf("10.0.2.%d", i), "")
	}
	if rec := f.post(t, "desktop/approve", approveBody(id, "bea", "mala-mala-123"), "10.0.3.1", ""); rec.Code != http.StatusTooManyRequests {
		t.Errorf("aprobar tras 8 fallos de login → %d, se esperaba 429", rec.Code)
	}

	for i := 0; i < 30; i++ {
		f.post(t, "desktop/token", fmt.Sprintf(`{"code":"no-existe-%d","codeVerifier":%q}`, i, verifierFor("x")), "192.0.2.9", "")
	}
	// Una cuenta que no se ha tocado: sin la cuenta por IP contestaría 401.
	if rec := f.post(t, "login", `{"username":"dora","password":"`+anaPassword+`"}`, "192.0.2.9", ""); rec.Code != http.StatusTooManyRequests {
		t.Errorf("login desde la IP de 30 canjes fallidos → %d, se esperaba 429", rec.Code)
	}
}

// La base sólo guarda hashes: ni el id del pedido ni el código en claro.
// Rotura que atrapa: guardar cualquiera de los dos tal cual.
func TestOnlyHashesAreStored(t *testing.T) {
	f := desktopSetup(t)
	id := f.start(t, verifierFor("hash"))
	code := codeOf(t, f.approve(t, id))
	var row string
	if err := f.db.Raw(`SELECT row_to_json(d)::text FROM desktop_sign_in_requests d`).Scan(&row).Error; err != nil || row == "" {
		t.Fatalf("no se pudo leer la fila: %v", err)
	}
	for name, plain := range map[string]string{"el id del pedido": id, "el código": code} {
		if strings.Contains(row, plain) || strings.Contains(row, hex.EncodeToString([]byte(plain))) {
			t.Errorf("la fila guarda %s en claro: %s", name, row)
		}
	}
}

// Lo que la app dice de su equipo llega limpio a la página: sin caracteres de
// control ni de dirección, y como mucho 64 runas. Rotura que atrapa: guardar
// el nombre tal cual.
func TestTheDeviceNameIsCleaned(t *testing.T) {
	f := desktopSetup(t)
	v := verifierFor("name")
	name := "equipo‮\nde\tana" + strings.Repeat("ñ", 100)
	body := strings.Replace(startBody(v, 51234), `"portátil de ana"`, fmt.Sprintf("%q", name), 1)
	rec := f.post(t, "desktop/requests", body, "", "")
	var started domain.APIResponse[domain.StartDesktopSignInResponse]
	_ = json.Unmarshal(rec.Body.Bytes(), &started)
	if rec.Code != http.StatusCreated {
		t.Fatalf("empezar → %d %s", rec.Code, rec.Body.String())
	}
	rec = f.post(t, "desktop/inspect", fmt.Sprintf(`{"requestId":%q}`, started.Data.RequestID), "", "")
	var info domain.APIResponse[domain.DesktopSignInInfo]
	_ = json.Unmarshal(rec.Body.Bytes(), &info)
	got := info.Data.DeviceName
	if !strings.HasPrefix(got, "equipodeana") || strings.ContainsAny(got, "‮\n\t") || len([]rune(got)) > 64 || len([]rune(got)) < 60 {
		t.Fatalf("el nombre que enseña la página: %q (%d runas)", got, len([]rune(got)))
	}
	if info.Data.DeviceOS != "linux" || info.Data.AppVersion != "0.1.14" {
		t.Fatalf("lo demás: %+v", info.Data)
	}
}
