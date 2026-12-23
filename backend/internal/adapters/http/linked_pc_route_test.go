package http

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"regexp"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/go-chi/chi/v5"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

/*
«Mi PC» (command-and-control-738) visto desde fuera, sobre una base desechable
con la migración de verdad y el reloj en la mano.

ana es la dueña; bea es superadmin y no tiene por qué ver nada de ana.
*/

type pcFixture struct {
	db     *gorm.DB
	r      *chi.Mux
	mu     sync.Mutex
	now    time.Time
	ana    string // sesión de escritorio
	anaWeb string // sesión de teléfono o navegador
	bea    string
	hub    *events.Hub
}

func (f *pcFixture) clock() time.Time { f.mu.Lock(); defer f.mu.Unlock(); return f.now }

func (f *pcFixture) advance(d time.Duration) { f.mu.Lock(); defer f.mu.Unlock(); f.now = f.now.Add(d) }

func pcSetup(t *testing.T) *pcFixture {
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
		t.Fatalf("DB_HOST is set but the database does not answer: %v", err)
	}
	name := fmt.Sprintf("cac_test_linked_pc_%d", time.Now().UnixNano())
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatalf("a throwaway database cannot be created: %v", err)
	}
	t.Setenv("DATABASE_URL", dsn(name))
	// Dos veces: la migración tiene que poder repetirse.
	repository.DBConnection()
	first := repository.DATABASE
	repository.DBConnection()
	// A connection of its own: DBConnection leaves goroutines querying the shared
	// one, and `interleave` registers callbacks, which -race catches.
	migrated := repository.DATABASE
	db, err := gorm.Open(postgres.Open(dsn(name)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		for _, g := range []*gorm.DB{first, migrated, db} {
			if inner, _ := g.DB(); inner != nil {
				inner.Close()
			}
		}
		admin.Exec("DROP DATABASE IF EXISTS " + name + " WITH (FORCE)")
		if inner, _ := admin.DB(); inner != nil {
			inner.Close()
		}
	})

	f := &pcFixture{db: db, now: time.Now().UTC().Truncate(time.Millisecond), r: chi.NewRouter()}
	hub := events.NewHub()
	f.hub = hub
	InitAuthRoutes(db, f.r, hub)
	initLinkedPCRoutes(db, f.r, hub, f.clock)

	for _, q := range []*gorm.DB{
		db.Exec(`INSERT INTO users (id, username, email, name, password, created_at, updated_at) VALUES ('u-ana','ana','ana@x.io','Ana','x',now(),now())`),
		db.Exec(`INSERT INTO users (id, username, email, name, password, is_superadmin, created_at, updated_at) VALUES ('u-bea','bea','bea@x.io','Bea','x',true,now(),now())`),
	} {
		if q.Error != nil {
			t.Fatal(q.Error)
		}
	}
	session := func(id, name string, super, web bool) string {
		tokens, err := repository.GenerateTokensFor(id, name, super, nil, web)
		if err != nil {
			t.Fatal(err)
		}
		return tokens.AccessToken
	}
	f.ana, f.anaWeb, f.bea = session("u-ana", "ana", false, false), session("u-ana", "ana", false, true), session("u-bea", "bea", true, false)
	return f
}

// call manda una petición y devuelve el estado y el `data` de la respuesta.
func (f *pcFixture) call(method, path, token, key string, body any) (int, map[string]any, string) {
	raw := ""
	if body != nil {
		b, _ := json.Marshal(body)
		raw = string(b)
	}
	req := httptest.NewRequest(method, path, strings.NewReader(raw))
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+token)
	}
	if key != "" {
		req.Header.Set("X-Pc-Session-Key", key)
	}
	w := httptest.NewRecorder()
	f.r.ServeHTTP(w, req)
	var out struct {
		Data any `json:"data"`
	}
	_ = json.Unmarshal(w.Body.Bytes(), &out)
	data, ok := out.Data.(map[string]any)
	if !ok {
		data = map[string]any{"list": out.Data}
	}
	return w.Code, data, w.Body.String()
}

func (f *pcFixture) must(t *testing.T, want int, method, path, token, key string, body any) map[string]any {
	t.Helper()
	code, data, raw := f.call(method, path, token, key, body)
	if code != want {
		t.Fatalf("%s %s: got %d, want %d: %s", method, path, code, want, raw)
	}
	return data
}

func str(m map[string]any, k string) string { s, _ := m[k].(string); return s }

type testPC struct{ id, token string }

func (f *pcFixture) connect(t *testing.T) testPC {
	t.Helper()
	out := f.must(t, 200, "POST", "/api/v1/linked-pc", f.ana, "", map[string]any{"name": "portatil", "os": "linux"})
	pc, _ := out["pc"].(map[string]any)
	return testPC{id: str(pc, "id"), token: str(out, "token")}
}

type testSession struct{ id, key string }

func (f *pcFixture) listen(t *testing.T, pc testPC, id, name, topic string) testSession {
	t.Helper()
	out := f.must(t, 200, "POST", "/api/v1/linked-pc-agent/sessions", pc.token, "",
		map[string]any{"sessionId": id, "name": name, "topic": topic})
	return testSession{id: id, key: str(out, "key")}
}

func (f *pcFixture) next(t *testing.T, pc testPC, s testSession) []string {
	t.Helper()
	out := f.must(t, 200, "GET", "/api/v1/linked-pc-agent/sessions/"+s.id+"/next", pc.token, s.key, nil)
	list, _ := out["messages"].([]any)
	got := []string{}
	for _, m := range list {
		got = append(got, str(m.(map[string]any), "body"))
	}
	return got
}

func (f *pcFixture) say(t *testing.T, pc testPC, body string) string {
	t.Helper()
	return str(f.must(t, 200, "POST", "/api/v1/linked-pc/"+pc.id+"/messages", f.anaWeb, "", map[string]any{"body": body}), "id")
}

func (f *pcFixture) message(t *testing.T, pc testPC, id string) map[string]any {
	t.Helper()
	out := f.must(t, 200, "GET", "/api/v1/linked-pc/"+pc.id+"/messages", f.ana, "", nil)
	for _, m := range out["list"].([]any) {
		if x := m.(map[string]any); str(x, "id") == id {
			return x
		}
	}
	t.Fatalf("message %s is not in the conversation", id)
	return nil
}

func (f *pcFixture) take(pc testPC, s testSession, msg string) int {
	code, _, _ := f.call("POST", "/api/v1/linked-pc-agent/sessions/"+s.id+"/messages/"+msg+"/take", pc.token, s.key, nil)
	return code
}

func TestWhatThePersonWritesReachesOneSessionAndTheReplyComesBack(t *testing.T) {
	f := pcSetup(t)
	pc := f.connect(t)

	early := f.say(t, pc, "antes de que nadie escuche")
	if got := str(f.message(t, pc, early), "state"); got != domain.PCStatePending {
		t.Fatalf("state with nobody listening: %q", got)
	}

	a := f.listen(t, pc, "s-a", "Backend", "migraciones")
	if got := f.next(t, pc, a); len(got) != 1 || got[0] != "antes de que nadie escuche" {
		t.Fatalf("what was waiting did not reach the first session: %v", got)
	}
	b := f.listen(t, pc, "s-b", "android", "pantallas")
	if got := f.next(t, pc, b); len(got) != 0 {
		t.Fatalf("a second session got a message that was already someone's: %v", got)
	}
	if code := f.take(pc, b, early); code != 409 {
		t.Fatalf("another session took it: %d", code)
	}
	if code := f.take(pc, a, early); code != 200 {
		t.Fatalf("its session could not take it: %d", code)
	}
	if got := f.next(t, pc, a); len(got) != 0 {
		t.Fatalf("a taken message is delivered again: %v", got)
	}

	f.must(t, 409, "POST", "/api/v1/linked-pc-agent/sessions/s-b/messages", pc.token, b.key,
		map[string]any{"body": "yo contesto", "replyTo": early})
	reply := f.must(t, 200, "POST", "/api/v1/linked-pc-agent/sessions/s-a/messages", pc.token, a.key,
		map[string]any{"body": "listo", "replyTo": early})
	if got := str(f.message(t, pc, early), "state"); got != domain.PCStateAnswered {
		t.Fatalf("state after the reply: %q", got)
	}
	if m := f.message(t, pc, str(reply, "id")); m["fromPc"] != true || str(m, "sessionName") != "backend" {
		t.Fatalf("the reply is not the PC speaking: %v", m)
	}
	// Lo que habla la PC no vuelve a ninguna sesión.
	if got := append(f.next(t, pc, a), f.next(t, pc, b)...); len(got) != 0 {
		t.Fatalf("the PC's own words were delivered back to a session: %v", got)
	}
}

func TestAMessageNobodyTakesMovesToTheNextSession(t *testing.T) {
	f := pcSetup(t)
	pc := f.connect(t)
	a := f.listen(t, pc, "s-a", "a", "")
	msg := f.say(t, pc, "hola")

	// Sola y lenta, se queda con ella.
	for range 4 {
		f.advance(40 * time.Second)
		f.next(t, pc, a)
	}
	if got := f.next(t, pc, a); len(got) != 1 {
		t.Fatalf("the only session lost its message for being slow: %v", got)
	}

	b := f.listen(t, pc, "s-b", "b", "")
	if got := f.next(t, pc, b); len(got) != 1 {
		t.Fatalf("after the deadline the next session did not get it: %v", got)
	}
	if got := f.next(t, pc, a); len(got) != 0 {
		t.Fatalf("both sessions have it: %v", got)
	}
	if code := f.take(pc, a, msg); code != 409 {
		t.Fatalf("the late session still took it: %d", code)
	}
}

func TestAMessageWhoseSessionClosedBeforeTakingItMoves(t *testing.T) {
	f := pcSetup(t)
	pc := f.connect(t)
	f.listen(t, pc, "s-a", "a", "")
	msg := f.say(t, pc, "hola")
	f.advance(domain.PCSessionLive + time.Second)
	if got := str(f.message(t, pc, msg), "state"); got != domain.PCStatePending {
		t.Fatalf("state once its session is gone: %q", got)
	}
	b := f.listen(t, pc, "s-b", "b", "")
	if got := f.next(t, pc, b); len(got) != 1 {
		t.Fatalf("the message was lost: %v", got)
	}
	// Tomado y luego cerrada: no se reparte solo, lo elige la persona.
	f.take(pc, b, msg)
	f.advance(domain.PCSessionLive + time.Second)
	c := f.listen(t, pc, "s-c", "c", "")
	if got := f.next(t, pc, c); len(got) != 0 {
		t.Fatalf("work already started was handed out again: %v", got)
	}
	if got := str(f.message(t, pc, msg), "state"); got != domain.PCStateOrphaned {
		t.Fatalf("state: %q", got)
	}
	f.must(t, 200, "POST", "/api/v1/linked-pc/"+pc.id+"/messages/"+msg+"/assign", f.anaWeb, "", map[string]any{"sessionId": "s-c"})
	if got := f.next(t, pc, c); len(got) != 1 {
		t.Fatalf("the chosen session did not get it: %v", got)
	}
}

func TestTheHolderOfTheMentionedTaskGetsTheMessage(t *testing.T) {
	f := pcSetup(t)
	pc := f.connect(t)
	f.listen(t, pc, "s-a", "a", "")
	b := f.listen(t, pc, "s-b", "b", "")
	for _, q := range []*gorm.DB{
		f.db.Exec(`INSERT INTO organizations (id, name, slug, created_at, updated_at) VALUES ('org-1','Uno','uno',now(),now())`),
		f.db.Exec(`INSERT INTO org_memberships (org_id, user_id, role, created_at) VALUES ('org-1','u-ana','admin',now())`),
		f.db.Exec(`INSERT INTO task_spaces (id, org_id, name, key, created_at, updated_at) VALUES ('sp-1','org-1','Demo','demo',now(),now())`),
		f.db.Exec(`INSERT INTO items (id, org_id, space_id, project_id, seq, title, claim_user_id, claim_session, claim_lease_until, created_at, updated_at)
			VALUES ('it-1','org-1','sp-1','',7,'algo','u-ana','s-b',?,now(),now())`, f.clock().Add(time.Hour)),
	} {
		if q.Error != nil {
			t.Fatal(q.Error)
		}
	}
	f.say(t, pc, "¿cómo va demo-7?")
	if got := f.next(t, pc, b); len(got) != 1 {
		t.Fatalf("the session holding demo-7 did not get it: %v", got)
	}
}

func TestOnlyItsOwnerSeesTheConversationAndOnlyInPerson(t *testing.T) {
	f := pcSetup(t)
	pc := f.connect(t)
	base := "/api/v1/linked-pc/" + pc.id

	// Superadmin incluido.
	f.must(t, 404, "GET", base+"/messages", f.bea, "", nil)
	f.must(t, 404, "POST", base+"/messages", f.bea, "", map[string]any{"body": "hola"})
	f.must(t, 404, "DELETE", base, f.bea, "", nil)
	f.must(t, 404, "POST", base+"/links", f.bea, "", nil)
	f.must(t, 404, "GET", base+"/phones", f.bea, "", nil)
	if out := f.must(t, 200, "GET", "/api/v1/linked-pc", f.bea, "", nil); out["list"] != nil {
		t.Fatalf("bea sees ana's computers: %v", out)
	}

	// Un token personal de ana, con todos los permisos, no es ana en persona.
	minted := f.must(t, 201, "POST", "/api/v1/auth/tokens", f.ana, "", map[string]any{"name": "agente", "scopes": domain.AllScopes})
	pat := str(minted, "value")
	f.must(t, 403, "GET", base+"/messages", pat, "", nil)
	f.must(t, 403, "GET", "/api/v1/linked-pc", pat, "", nil)
	f.must(t, 403, "POST", base+"/messages", pat, "", map[string]any{"body": "yo soy ana"})

	// Desde la web o el teléfono no se conecta una PC ni se deja entrar a nadie.
	f.must(t, 403, "POST", "/api/v1/linked-pc", f.anaWeb, "", map[string]any{"name": "otra", "os": "linux"})
	f.must(t, 403, "POST", base+"/links", f.anaWeb, "", nil)

	// El acceso de la PC no vale como sesión.
	f.must(t, 401, "GET", base+"/messages", pc.token, "", nil)
}

func TestTheAccessOfAComputerOpensNothingElseInCac(t *testing.T) {
	f := pcSetup(t)
	pc := f.connect(t)
	router := InitRoutes(f.db)
	param := regexp.MustCompile(`\{[^}]+\}`)
	status := func(method, path, token string) int {
		ctx, cancel := context.WithTimeout(context.Background(), 200*time.Millisecond)
		defer cancel()
		req := httptest.NewRequest(method, path, strings.NewReader("{}")).WithContext(ctx)
		if token != "" {
			req.Header.Set("Authorization", "Bearer "+token)
		}
		w := httptest.NewRecorder()
		router.ServeHTTP(w, req)
		return w.Code
	}
	closed := 0
	err := chi.Walk(router, func(method, route string, _ http.Handler, _ ...func(http.Handler) http.Handler) error {
		if strings.HasPrefix(route, "/api/v1/linked-pc-agent") {
			return nil
		}
		path := strings.TrimSuffix(param.ReplaceAllString(route, "x"), "/*")
		if status(method, path, "") != http.StatusUnauthorized {
			return nil
		}
		closed++
		if got := status(method, path, pc.token); got != http.StatusUnauthorized {
			t.Errorf("%s %s answers %d to a computer's access", method, route, got)
		}
		return nil
	})
	if err != nil {
		t.Fatal(err)
	}
	if closed < 200 {
		t.Fatalf("only %d routes were checked", closed)
	}
}

func TestASessionCannotPassForAnother(t *testing.T) {
	f := pcSetup(t)
	pc := f.connect(t)
	a := f.listen(t, pc, "s-a", "a", "")
	again := map[string]any{"sessionId": "s-a", "name": "a"}

	f.must(t, 409, "POST", "/api/v1/linked-pc-agent/sessions", pc.token, "", again)
	f.must(t, 409, "POST", "/api/v1/linked-pc-agent/sessions", pc.token, "otra-llave", again)
	f.must(t, 403, "GET", "/api/v1/linked-pc-agent/sessions/s-a/next", pc.token, "otra-llave", nil)
	f.must(t, 403, "POST", "/api/v1/linked-pc-agent/sessions/s-a/messages", pc.token, "", map[string]any{"body": "hola"})
	// Con su llave vuelve a armar la escucha.
	f.must(t, 200, "POST", "/api/v1/linked-pc-agent/sessions", pc.token, a.key, again)
}

func TestReconnectingOrDisconnectingCutsTheOldAccess(t *testing.T) {
	f := pcSetup(t)
	old := f.connect(t)
	f.say(t, old, "se queda")
	renewed := f.connect(t)
	if renewed.id != old.id {
		t.Fatal("the same machine lost its conversation")
	}
	f.must(t, 401, "GET", "/api/v1/linked-pc-agent/me", old.token, "", nil)
	f.must(t, 200, "GET", "/api/v1/linked-pc-agent/me", renewed.token, "", nil)
	f.must(t, 200, "DELETE", "/api/v1/linked-pc/"+old.id, f.anaWeb, "", nil)
	f.must(t, 401, "GET", "/api/v1/linked-pc-agent/me", renewed.token, "", nil)
}

const testVerifier = "verificador-inventado-de-cuarenta-y-tres-car"

type testLink struct{ id, code string }

func (f *pcFixture) link(t *testing.T, pc testPC) testLink {
	t.Helper()
	out := f.must(t, 200, "POST", "/api/v1/linked-pc/"+pc.id+"/links", f.ana, "", nil)
	if strings.Contains(str(out, "qr"), pc.token) {
		t.Fatal("the QR carries the computer's access")
	}
	return testLink{id: str(out, "linkId"), code: str(out, "code")}
}

func (f *pcFixture) claim(code string) (int, map[string]any) {
	status, data, _ := f.call("POST", "/api/v1/auth/pc-link/claim", "", "", map[string]any{
		"code": code, "codeChallenge": domain.PKCEChallengeS256(testVerifier), "deviceName": "Pixel", "deviceOs": "android"})
	return status, data
}

func (f *pcFixture) exchange(code, verifier string) (int, map[string]any) {
	status, data, _ := f.call("POST", "/api/v1/auth/pc-link/token", "", "", map[string]any{"code": code, "codeVerifier": verifier})
	return status, data
}

func (f *pcFixture) refresh(token string) int {
	status, _, _ := f.call("POST", "/api/v1/auth/refresh", token, "", nil)
	return status
}

func TestAPhoneEntersOnlyOnceAndOnlyWhenTheDesktopSaysSo(t *testing.T) {
	f := pcSetup(t)
	pc := f.connect(t)
	l := f.link(t, pc)
	linkPath := "/api/v1/linked-pc/" + pc.id + "/links/" + l.id

	f.must(t, 409, "POST", linkPath+"/confirm", f.ana, "", nil) // nadie lo ha reclamado
	status, claimed := f.claim(l.code)
	if status != 200 || str(claimed, "account") != "ana" || str(claimed, "pcName") != "portatil" || len(str(claimed, "check")) != 4 {
		t.Fatalf("claim: %d %v", status, claimed)
	}
	if status, _ := f.claim(l.code); status != 409 {
		t.Fatalf("a second phone claimed the same code: %d", status)
	}
	if status, _ := f.exchange(l.code, testVerifier); status != 202 {
		t.Fatalf("a session before the desktop confirmed: %d", status)
	}
	shown := f.must(t, 200, "GET", linkPath, f.ana, "", nil)
	if str(shown, "status") != domain.PCLinkClaimed || str(shown, "deviceName") != "Pixel" || str(shown, "check") != str(claimed, "check") {
		t.Fatalf("the desktop sees: %v", shown)
	}
	f.must(t, 403, "POST", linkPath+"/confirm", f.anaWeb, "", nil)
	f.must(t, 200, "POST", linkPath+"/confirm", f.ana, "", nil)
	if status, _ := f.exchange(l.code, "otro-verificador-inventado-de-43-caracteres"); status != 409 {
		t.Fatalf("whoever photographed the QR got in: %d", status)
	}
	status, session := f.exchange(l.code, testVerifier)
	if status != 200 {
		t.Fatalf("the phone could not enter: %d %v", status, session)
	}
	claims, err := repository.ValidateAccessToken(str(session, "accessToken"))
	if err != nil || claims.UserID != "u-ana" || !claims.Web {
		t.Fatalf("the phone's session is not ana's web session: %+v %v", claims, err)
	}
	refresh := str(session, "refreshToken")
	if phones := f.must(t, 200, "GET", "/api/v1/linked-pc/"+pc.id+"/phones", f.ana, "", nil); len(phones["list"].([]any)) != 1 {
		t.Fatalf("phones: %v", phones)
	}
	// El mismo código otra vez: alguien más lo tiene, y la sesión se cierra.
	if status, _ := f.exchange(l.code, testVerifier); status != 409 {
		t.Fatalf("replay: %d", status)
	}
	if got := f.refresh(refresh); got != 401 {
		t.Fatalf("the replayed session is still alive: %d", got)
	}
}

func TestAQRExpiresAndALostPhoneCanBeRemoved(t *testing.T) {
	f := pcSetup(t)
	pc := f.connect(t)

	stale := f.link(t, pc)
	f.advance(domain.PCLinkTTL + time.Second)
	if status, _ := f.claim(stale.code); status != 410 {
		t.Fatalf("an expired code was claimed: %d", status)
	}
	slow := f.link(t, pc)
	f.claim(slow.code)
	f.must(t, 200, "POST", "/api/v1/linked-pc/"+pc.id+"/links/"+slow.id+"/confirm", f.ana, "", nil)
	f.advance(domain.PCLinkTTL + domain.PCLinkExchangeGrace + time.Second)
	if status, _ := f.exchange(slow.code, testVerifier); status != 410 {
		t.Fatalf("an expired confirmation was exchanged: %d", status)
	}

	no := f.link(t, pc)
	f.claim(no.code)
	f.must(t, 200, "POST", "/api/v1/linked-pc/"+pc.id+"/links/"+no.id+"/reject", f.ana, "", nil)
	if status, _ := f.exchange(no.code, testVerifier); status != 403 {
		t.Fatalf("a rejected phone entered: %d", status)
	}

	yes := f.link(t, pc)
	f.claim(yes.code)
	f.must(t, 200, "POST", "/api/v1/linked-pc/"+pc.id+"/links/"+yes.id+"/confirm", f.ana, "", nil)
	_, session := f.exchange(yes.code, testVerifier)
	f.must(t, 200, "DELETE", "/api/v1/linked-pc/"+pc.id+"/phones/"+yes.id, f.ana, "", nil)
	if got := f.refresh(str(session, "refreshToken")); got != 401 {
		t.Fatalf("the removed phone is still signed in: %d", got)
	}
}

// Nada de la conversación llega a quien escucha con un token: ni el diario ni
// el stream. Si algún día se apuntara, lo leería cualquier token con events:read.
func TestTheConversationStaysOutOfTheTokenJournal(t *testing.T) {
	f := pcSetup(t)
	pc := f.connect(t)
	journal := service.NewEventJournal(repository.NewUserEventRepository(f.db), events.NewHub())
	service.SetEventJournal(journal)
	t.Cleanup(func() { service.SetEventJournal(nil) })
	f.say(t, pc, "secreto entre mi PC y yo")
	if head, _, err := journal.Head("u-ana"); err != nil || head != 0 {
		t.Fatalf("the journal has %d events (%v)", head, err)
	}
}

func TestTheLinkedPCRollbackRemovesOnlyItsTables(t *testing.T) {
	f := pcSetup(t)
	sql, err := os.ReadFile("../../../rollback/linked_pc.sql")
	if err != nil {
		t.Fatal(err)
	}
	count := func() (mine, all int64) {
		f.db.Raw(`SELECT count(*) FROM information_schema.tables WHERE table_schema = current_schema()
			AND table_name IN ('linked_pcs','pc_messages','pc_sessions','pc_links')`).Scan(&mine)
		f.db.Raw(`SELECT count(*) FROM information_schema.tables WHERE table_schema = current_schema()`).Scan(&all)
		return
	}
	mine, before := count()
	if mine != 4 {
		t.Fatalf("expected the four new tables, got %d", mine)
	}
	for range 2 {
		if err := f.db.Exec(string(sql)).Error; err != nil {
			t.Fatal(err)
		}
	}
	if mine, after := count(); mine != 0 || after != before-4 {
		t.Fatalf("after the rollback: %d of mine, %d tables of %d", mine, after, before)
	}
}
