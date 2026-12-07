package handler

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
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
El timbre: hacer sonar el escritorio de una persona.

Dos cosas pueden salir mal aquí y las dos son ruidosas. La primera es llamar a
quien no se puede: sin el guard, esto es un pulsador para hacer sonar el
escritorio de cualquiera cuyo id se conozca, incluido el de otro cliente. La
segunda es más silenciosa y peor de vivir: si el aviso sale dirigido a la
organización en vez de a la persona, **suena en todos los escritorios del
equipo** y nadie sabe a quién llamaban. El segundo test es el que lo vigila.
*/

func ringReq(spaceID, cuerpo string, claims *domain.ClaimsJWT) *http.Request {
	r := httptest.NewRequest(http.MethodPost,
		"/api/v1/task-spaces/"+spaceID+"/voice/ring", strings.NewReader(cuerpo))
	rctx := chi.NewRouteContext()
	rctx.URLParams.Add("id", spaceID)
	ctx := context.WithValue(r.Context(), chi.RouteCtxKey, rctx)
	ctx = context.WithValue(ctx, repository.UserContextKey, claims)
	return r.WithContext(ctx)
}

func cancelReq(spaceID, userID string, claims *domain.ClaimsJWT) *http.Request {
	r := httptest.NewRequest(http.MethodDelete,
		"/api/v1/task-spaces/"+spaceID+"/voice/ring/"+userID, nil)
	rctx := chi.NewRouteContext()
	rctx.URLParams.Add("id", spaceID)
	rctx.URLParams.Add("userId", userID)
	ctx := context.WithValue(r.Context(), chi.RouteCtxKey, rctx)
	ctx = context.WithValue(ctx, repository.UserContextKey, claims)
	return r.WithContext(ctx)
}

func ringHandler(db *gorm.DB, hub *events.Hub) *taskHandler {
	repo := repository.NewTaskRepository(db)
	svc := service.NewTaskService(
		repo,
		repository.NewReportRepository(db),
		repository.NewOrganizationRepository(db),
		hub,
	)
	// Con el repositorio, como en producción: el timbre firma con el nombre
	// visible de quien llama, y lo lee de ahí.
	return &taskHandler{svc: svc, repo: repo}
}

// ana y bea son de org-1; carla es de org-2.
func ana() *domain.ClaimsJWT {
	return &domain.ClaimsJWT{UserID: "u-ana", Username: "ana",
		Orgs: []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleMember}}}
}

// espera lee del canal con un plazo: un timbre que no llega nunca no debe
// colgar la suite, y un `select` con timeout dice «no llegó» en vez de morir.
func espera(t *testing.T, ch <-chan events.Event) *events.Event {
	t.Helper()
	select {
	case e := <-ch:
		return &e
	case <-time.After(time.Second):
		return nil
	}
}

// La tarjeta del timbre dice quién llama por su nombre, no por su usuario.
//
// El mutante que mata: volver a `user.Username`. La tarjeta de quien recibe la
// llamada, y la notificación del teléfono, dirían «ana».
func TestTheRingSaysWhoCallsByTheirName(t *testing.T) {
	db, cleanup := ringDB(t)
	defer cleanup()
	hub := events.NewHub()
	h := ringHandler(db, hub)
	deBea, _ := hub.Subscribe("u-bea", []string{"org-1"})

	rec := httptest.NewRecorder()
	h.VoiceRing(rec, ringReq("esp-1", `{"userId":"u-bea"}`, ana()))
	e := espera(t, deBea)
	if e == nil {
		t.Fatalf("no sonó: %d %s", rec.Code, rec.Body.String())
	}
	if got := e.Data.(*domain.VoiceRing).From.Name; got != "Ana Pérez" {
		t.Fatalf("el timbre dice que llama %q", got)
	}
}

func TestNoSePuedeTimbrarAQuienNoEstaEnLaOrganizacion(t *testing.T) {
	db, cleanup := ringDB(t)
	defer cleanup()
	hub := events.NewHub()
	h := ringHandler(db, hub)

	// Carla existe, y está en otra organización. Su id es lo único que hace
	// falta saber para molestarla si nadie comprueba nada.
	deCarla, _ := hub.Subscribe("u-carla", []string{"org-2"})

	rec := httptest.NewRecorder()
	h.VoiceRing(rec, ringReq("esp-1", `{"userId":"u-carla"}`, ana()))

	if rec.Code != http.StatusForbidden {
		t.Errorf("timbrar a alguien de otra organización → %d, se esperaba 403", rec.Code)
	}
	if e := espera(t, deCarla); e != nil {
		t.Errorf("y sobre todo: no le puede sonar el teléfono, y sonó (%s)", e.Type)
	}
}

func TestElTimbreSuenaEnUnSoloEscritorio(t *testing.T) {
	db, cleanup := ringDB(t)
	defer cleanup()
	hub := events.NewHub()
	h := ringHandler(db, hub)

	deBea, _ := hub.Subscribe("u-bea", []string{"org-1"})
	// Dani también es de org-1 y no tiene nada que ver con esta llamada.
	deDani, _ := hub.Subscribe("u-dani", []string{"org-1"})

	rec := httptest.NewRecorder()
	h.VoiceRing(rec, ringReq("esp-1", `{"userId":"u-bea"}`, ana()))
	if rec.Code != http.StatusOK {
		t.Fatalf("timbrar a una compañera → %d: %s", rec.Code, rec.Body.String())
	}

	e := espera(t, deBea)
	if e == nil {
		t.Fatal("a quien llamas tiene que sonarle el teléfono")
	}
	if e.Type != "voice.ring" {
		t.Errorf("tipo %q, se esperaba voice.ring", e.Type)
	}
	// Y a nadie más. Un timbre org-wide suena en todo el equipo y nadie sabe a
	// quién llamaban — el fallo que este test existe para impedir.
	if otro := espera(t, deDani); otro != nil {
		t.Errorf("le sonó también a quien no llamaban (%s)", otro.Type)
	}

	timbre, ok := e.Data.(*domain.VoiceRing)
	if !ok {
		t.Fatalf("el evento no lleva un timbre sino %T", e.Data)
	}
	if timbre.From.ID != "u-ana" || timbre.SpaceID != "esp-1" {
		t.Errorf("el timbre tiene que decir quién llama y a qué sala: %+v", timbre)
	}
	// Y de qué org: el stream trae los timbres de todas tus orgs, y aceptar
	// uno de otra tiene que llevarte a ella.
	if timbre.OrgID != "org-1" {
		t.Errorf("el timbre tiene que decir de qué org es la sala, dijo %q", timbre.OrgID)
	}
	// Sin tope, un timbre que nadie recoge suena hasta que se cierra la app.
	if falta := time.Until(timbre.ExpiresAt); falta <= 0 || falta > service.TimbreTTL {
		t.Errorf("el timbre caduca en %s, y debe caducar dentro de %s", falta, service.TimbreTTL)
	}

	var res struct {
		Data domain.VoiceRing `json:"data"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &res); err != nil {
		t.Fatal(err)
	}
	if res.Data.RingID == "" {
		t.Error("quien llama necesita el id para poder colgar")
	}
}

func TestColgarCallaElTelefonoDeQuienNoContesto(t *testing.T) {
	db, cleanup := ringDB(t)
	defer cleanup()
	hub := events.NewHub()
	h := ringHandler(db, hub)
	deBea, _ := hub.Subscribe("u-bea", []string{"org-1"})

	h.VoiceRing(httptest.NewRecorder(), ringReq("esp-1", `{"userId":"u-bea"}`, ana()))
	espera(t, deBea) // el timbre

	rec := httptest.NewRecorder()
	h.VoiceRingCancel(rec, cancelReq("esp-1", "u-bea", ana()))
	if rec.Code != http.StatusOK {
		t.Fatalf("colgar → %d: %s", rec.Code, rec.Body.String())
	}

	e := espera(t, deBea)
	if e == nil || e.Type != "voice.ring.cancel" {
		t.Fatalf("colgar tiene que llegar al otro lado, y llegó %v", e)
	}
	// Lleva quién colgaba: si no, un timbre de otra persona en curso se
	// apagaría con el mismo evento.
	if c, ok := e.Data.(*domain.VoiceRingCancel); !ok || c.From != "u-ana" {
		t.Errorf("la cancelación tiene que decir de quién es: %+v", e.Data)
	}
}

func TestTimbrarseAUnoMismoNoHaceSonarNada(t *testing.T) {
	db, cleanup := ringDB(t)
	defer cleanup()
	hub := events.NewHub()
	h := ringHandler(db, hub)
	deAna, _ := hub.Subscribe("u-ana", []string{"org-1"})

	rec := httptest.NewRecorder()
	h.VoiceRing(rec, ringReq("esp-1", `{"userId":"u-ana"}`, ana()))

	if rec.Code != http.StatusForbidden {
		t.Errorf("llamarse a uno mismo → %d, se esperaba 403", rec.Code)
	}
	// Sonaría en el mismo escritorio desde el que se pulsó, encima de la sala
	// en la que ya estás.
	if e := espera(t, deAna); e != nil {
		t.Errorf("y no puede sonarte a ti (%s)", e.Type)
	}
}

func ringDB(t *testing.T) (*gorm.DB, func()) {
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
	const name = "cac_test_voice_ring"
	admin.Exec("DROP DATABASE IF EXISTS " + name)
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatalf("DB_HOST is set but a throwaway database cannot be created: %v", err)
	}
	adminSQL, _ := admin.DB()
	// Registrada antes de tocar nada: si la fixture revienta a media carga, un
	// `defer` del llamador que aún no existe no borra nada, la base se queda en
	// pie y todos los tests siguientes se saltan en silencio porque «ya existe».
	t.Cleanup(func() {
		admin.Exec("DROP DATABASE IF EXISTS " + name)
		adminSQL.Close()
	})

	db, err := gorm.Open(postgres.Open(dsn(name)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	if err := db.AutoMigrate(
		&domain.Organization{}, &domain.TaskSpace{}, &domain.OrgMembership{},
		&domain.PushSubscription{}, &domain.Notification{}, &domain.NotificationPrefs{},
		&domain.User{}, &domain.OpenRing{},
	); err != nil {
		t.Fatal(err)
	}
	ahora := time.Now()
	must := func(tx *gorm.DB) {
		t.Helper()
		if tx.Error != nil {
			t.Fatalf("la fixture no se pudo insertar: %v", tx.Error)
		}
	}
	must(db.Exec(`INSERT INTO organizations (id, name, slug, created_at, updated_at)
		VALUES ('org-1','Uno','uno',?,?), ('org-2','Dos','dos',?,?)`, ahora, ahora, ahora, ahora))
	must(db.Exec(`INSERT INTO task_spaces (id, org_id, name, color, rank, created_at, updated_at)
		VALUES ('esp-1','org-1','Nuestro','#fff','0.5',?,?)`, ahora, ahora))
	must(db.Exec(`INSERT INTO org_memberships (org_id, user_id, role, created_at)
		VALUES ('org-1','u-ana','member',?),
		       ('org-1','u-bea','member',?),
		       ('org-1','u-dani','member',?),
		       ('org-2','u-carla','member',?)`, ahora, ahora, ahora, ahora))
	must(db.Exec(`INSERT INTO users (id, username, name, email, password, created_at, updated_at)
		VALUES ('u-ana','ana','Ana Pérez','ana@example.com','x',?,?)`, ahora, ahora))

	return db, func() {
		if inner, _ := db.DB(); inner != nil {
			inner.Close()
		}
	}
}

// Entrar a la sala de un canal contesta el timbre: se lo dice a quien llamaba
// y a todos tus dispositivos, entres pulsando «Contestar» o por el canal
// (command-and-control-588). Si no te llamaba nadie, sólo a ti.
//
// Roturas que atrapa: no contestar al dar la entrada (quien llama sigue con el
// tono y acaba en «no contestó» con la persona dentro); no avisar a tus otros
// dispositivos; avisar sin decir qué canal ni quién entró; avisar a toda la
// organización; avisar a quien ya colgó.
func TestEnteringAChannelRoomAnswersTheRing(t *testing.T) {
	db, cleanup := ringDB(t)
	defer cleanup()
	hub := events.NewHub()
	h := ringHandler(db, hub)
	h.voice = service.NewVoiceService("wss://rtc.example", "key", "a-secret-long-enough-for-livekit-tokens")
	deAna, _ := hub.Subscribe("u-ana", []string{"org-1"})
	deBea, _ := hub.Subscribe("u-bea", []string{"org-1"})
	deDani, _ := hub.Subscribe("u-dani", []string{"org-1"})
	bea := &domain.ClaimsJWT{UserID: "u-bea", Username: "bea",
		Orgs: []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleMember}}}
	enter := func(claims *domain.ClaimsJWT) {
		t.Helper()
		r := httptest.NewRequest(http.MethodPost, "/api/v1/task-spaces/esp-1/voice/token", nil)
		rctx := chi.NewRouteContext()
		rctx.URLParams.Add("id", "esp-1")
		ctx := context.WithValue(r.Context(), chi.RouteCtxKey, rctx)
		ctx = context.WithValue(ctx, repository.UserContextKey, claims)
		rec := httptest.NewRecorder()
		h.VoiceToken(rec, r.WithContext(ctx))
		if rec.Code != http.StatusOK {
			t.Fatalf("la entrada → %d: %s", rec.Code, rec.Body.String())
		}
	}
	answered := func(e *events.Event, who string) {
		t.Helper()
		if e == nil || e.Type != "voice.ring.answered" {
			t.Fatalf("%s no se enteró de que contestó: %+v", who, e)
		}
		if a, ok := e.Data.(*domain.VoiceRingAnswered); !ok || a.SpaceID != "esp-1" || a.InviteID != nil || a.UserID != "u-bea" {
			t.Fatalf("el aviso tiene que decir a qué canal entró y quién: %+v", e.Data)
		}
	}

	h.VoiceRing(httptest.NewRecorder(), ringReq("esp-1", `{"userId":"u-bea"}`, ana()))
	espera(t, deBea) // el timbre
	enter(bea)
	answered(espera(t, deBea), "sus dispositivos")
	answered(espera(t, deAna), "quien llamaba")
	if otro := espera(t, deDani); otro != nil {
		t.Errorf("le llegó a otra persona de la organización (%s)", otro.Type)
	}

	// Colgó antes de que entrara: entrar ya no le dice nada a quien llamaba.
	h.VoiceRing(httptest.NewRecorder(), ringReq("esp-1", `{"userId":"u-bea"}`, ana()))
	espera(t, deBea)
	h.VoiceRingCancel(httptest.NewRecorder(), cancelReq("esp-1", "u-bea", ana()))
	espera(t, deBea) // la cancelación
	enter(bea)
	answered(espera(t, deBea), "sus dispositivos")
	if e := espera(t, deAna); e != nil {
		t.Errorf("colgó antes: no hay timbre que contestar (%s)", e.Type)
	}
}

// Con dos réplicas, el timbre entra por una y el pase se pide en la otra: la
// segunda tiene que saber igual a quién decirle que contestó. Cada réplica
// tiene su hub (los une el bus de Redis); aquí se mira el de la segunda, que
// es por donde sale el aviso.
//
// Rotura que atrapa: apuntar los timbres abiertos en la memoria del proceso
// (la primera versión de este arreglo): la réplica que da el pase no los ve y
// quien llama acaba en «no contestó».
func TestTheAnswerReachesTheCallerFromTheOtherReplica(t *testing.T) {
	db, cleanup := ringDB(t)
	defer cleanup()
	podA, podB := ringHandler(db, events.NewHub()), events.NewHub()
	h := ringHandler(db, podB)
	h.voice = service.NewVoiceService("wss://rtc.example", "key", "a-secret-long-enough-for-livekit-tokens")
	deAna, _ := podB.Subscribe("u-ana", []string{"org-1"})

	podA.VoiceRing(httptest.NewRecorder(), ringReq("esp-1", `{"userId":"u-bea"}`, ana()))
	r := httptest.NewRequest(http.MethodPost, "/api/v1/task-spaces/esp-1/voice/token", nil)
	rctx := chi.NewRouteContext()
	rctx.URLParams.Add("id", "esp-1")
	ctx := context.WithValue(r.Context(), chi.RouteCtxKey, rctx)
	ctx = context.WithValue(ctx, repository.UserContextKey, &domain.ClaimsJWT{UserID: "u-bea", Username: "bea",
		Orgs: []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleMember}}})
	h.VoiceToken(httptest.NewRecorder(), r.WithContext(ctx))

	e := espera(t, deAna)
	if e == nil || e.Type != "voice.ring.answered" {
		t.Fatalf("la otra réplica no avisó a quien llamaba: %+v", e)
	}
}

// Rechazar un timbre lo calla en todos los dispositivos de quien rechaza, y a
// quien llamaba le llega como una cancelación con el id de quien dijo que no
// (command-and-control-435).
//
// Roturas que atrapa: rechazar sin avisar a los demás dispositivos de quien
// rechaza (siguen sonando 20 s); avisarles sin decir de quién era el timbre
// (callaría el de otra persona); no avisar a quien llamaba; avisar a otra
// persona de la organización; dejar el timbre abierto para que entrar después
// le diga a quien llamaba que contestó.
func TestDecliningARingSilencesTheOtherDevicesOfTheCallee(t *testing.T) {
	db, cleanup := ringDB(t)
	defer cleanup()
	hub := events.NewHub()
	h := ringHandler(db, hub)
	deAna, _ := hub.Subscribe("u-ana", []string{"org-1"})
	deBea, _ := hub.Subscribe("u-bea", []string{"org-1"})
	deDani, _ := hub.Subscribe("u-dani", []string{"org-1"})
	bea := &domain.ClaimsJWT{UserID: "u-bea", Username: "bea",
		Orgs: []domain.OrgMembershipClaim{{OrgID: "org-1", Role: domain.OrgRoleMember}}}

	h.VoiceRing(httptest.NewRecorder(), ringReq("esp-1", `{"userId":"u-bea"}`, ana()))
	espera(t, deBea) // el timbre

	r := httptest.NewRequest(http.MethodPost, "/api/v1/task-spaces/esp-1/voice/ring/u-ana/decline", nil)
	rctx := chi.NewRouteContext()
	rctx.URLParams.Add("id", "esp-1")
	rctx.URLParams.Add("userId", "u-ana")
	ctx := context.WithValue(r.Context(), chi.RouteCtxKey, rctx)
	ctx = context.WithValue(ctx, repository.UserContextKey, bea)
	rec := httptest.NewRecorder()
	h.VoiceRingDecline(rec, r.WithContext(ctx))
	if rec.Code != http.StatusOK {
		t.Fatalf("rechazar → %d: %s", rec.Code, rec.Body.String())
	}

	e := espera(t, deBea)
	if e == nil || e.Type != "voice.ring.declined" {
		t.Fatalf("los dispositivos de quien rechaza no se enteraron: %+v", e)
	}
	if d, ok := e.Data.(*domain.VoiceRingDeclined); !ok || d.SpaceID != "esp-1" || d.From != "u-ana" || d.InviteID != nil {
		t.Errorf("el aviso tiene que decir qué canal y de quién era el timbre: %+v", e.Data)
	}
	e = espera(t, deAna)
	if c, ok := func() (*domain.VoiceRingCancel, bool) {
		if e == nil || e.Type != "voice.ring.cancel" {
			return nil, false
		}
		c, ok := e.Data.(*domain.VoiceRingCancel)
		return c, ok
	}(); !ok || c.From != "u-bea" {
		t.Fatalf("quien llamaba tiene que enterarse de quién dijo que no: %+v", e)
	}
	if otro := espera(t, deDani); otro != nil {
		t.Errorf("le llegó a otra persona de la organización (%s)", otro.Type)
	}

	// Ya no hay timbre abierto: entrar después no dice «contestó» a quien llamaba.
	h.voice = service.NewVoiceService("wss://rtc.example", "key", "a-secret-long-enough-for-livekit-tokens")
	tok := httptest.NewRequest(http.MethodPost, "/api/v1/task-spaces/esp-1/voice/token", nil)
	rc := chi.NewRouteContext()
	rc.URLParams.Add("id", "esp-1")
	tctx := context.WithValue(tok.Context(), chi.RouteCtxKey, rc)
	tctx = context.WithValue(tctx, repository.UserContextKey, bea)
	h.VoiceToken(httptest.NewRecorder(), tok.WithContext(tctx))
	if e := espera(t, deAna); e != nil {
		t.Errorf("el timbre rechazado seguía abierto (%s)", e.Type)
	}

	// Sólo se rechaza a alguien de la organización.
	r2 := httptest.NewRequest(http.MethodPost, "/x", nil)
	rc2 := chi.NewRouteContext()
	rc2.URLParams.Add("id", "esp-1")
	rc2.URLParams.Add("userId", "u-carla")
	c2 := context.WithValue(r2.Context(), chi.RouteCtxKey, rc2)
	c2 = context.WithValue(c2, repository.UserContextKey, bea)
	rec2 := httptest.NewRecorder()
	h.VoiceRingDecline(rec2, r2.WithContext(c2))
	if rec2.Code != http.StatusForbidden {
		t.Errorf("rechazar a alguien de fuera → %d, se esperaba 403", rec2.Code)
	}
}
