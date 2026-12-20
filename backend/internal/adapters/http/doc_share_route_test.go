package http

import (
	"bytes"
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

	"github.com/guz-studio/cac/backend/internal/adapters/handler"
	"github.com/guz-studio/cac/backend/internal/adapters/mediacore"
	"github.com/guz-studio/cac/backend/internal/adapters/middleware"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

type stubShares struct{}

func (stubShares) Create(w http.ResponseWriter, r *http.Request)           { ok(w, r) }
func (stubShares) List(w http.ResponseWriter, r *http.Request)             { ok(w, r) }
func (stubShares) ListForOrg(w http.ResponseWriter, r *http.Request)       { ok(w, r) }
func (stubShares) Revoke(w http.ResponseWriter, r *http.Request)           { ok(w, r) }
func (stubShares) UpdateRoster(w http.ResponseWriter, r *http.Request)     { ok(w, r) }
func (stubShares) PublicDoc(w http.ResponseWriter, r *http.Request)        { ok(w, r) }
func (stubShares) PublicAttachment(w http.ResponseWriter, r *http.Request) { ok(w, r) }
func (stubShares) PublicActivity(w http.ResponseWriter, r *http.Request)   { ok(w, r) }
func (stubShares) PublicRespond(w http.ResponseWriter, r *http.Request)    { ok(w, r) }
func (stubShares) PublicMessageAttachment(w http.ResponseWriter, r *http.Request) {
	ok(w, r)
}
func (stubShares) Points(w http.ResponseWriter, r *http.Request)     { ok(w, r) }
func (stubShares) WaitPoints(w http.ResponseWriter, r *http.Request) { ok(w, r) }
func (stubShares) ReplyPoint(w http.ResponseWriter, r *http.Request) { ok(w, r) }
func (stubShares) SetPoint(w http.ResponseWriter, r *http.Request)   { ok(w, r) }
func (stubShares) MemberMessageAttachment(w http.ResponseWriter, r *http.Request) {
	ok(w, r)
}

// Sin JWT sólo entran las seis rutas públicas, con la lista exacta; revocar
// y la lista de la organización piden sesión. Colgar una ruta pública más (o
// dejar una de miembro sin JWT) la rompe.
func TestOnlyTheFivePublicDocShareRoutesSkipAuth(t *testing.T) {
	r := chi.NewRouter()
	mountDocShareRoutes(r, stubShares{})
	public := map[string]bool{
		"GET /api/v1/shared-docs":                               true,
		"GET /api/v1/shared-docs/attachments/{attachmentId}":    true,
		"GET /api/v1/shared-docs/activity":                      true,
		"POST /api/v1/shared-docs/messages":                     true,
		"GET /api/v1/shared-docs/messages/{id}/attachment":      true,
		"GET /api/v1/shared-docs/messages/{id}/attachments/{n}": true,
	}
	seen, open := 0, 0
	err := chi.Walk(r, func(method, route string, _ http.Handler, _ ...func(http.Handler) http.Handler) error {
		seen++
		path := strings.NewReplacer("{id}", "x", "{attachmentId}", "a", "{orgId}", "o", "{n}", "0").Replace(route)
		rec := httptest.NewRecorder()
		r.ServeHTTP(rec, httptest.NewRequest(method, path, nil))
		key := method + " " + route
		if public[key] {
			open++
			if rec.Code == http.StatusUnauthorized {
				t.Errorf("%s asks for a JWT and is the door for people without an account", key)
			}
			return nil
		}
		if rec.Code != http.StatusUnauthorized {
			t.Errorf("%s without a JWT → %d, want 401", key, rec.Code)
		}
		return nil
	})
	if err != nil {
		t.Fatal(err)
	}
	if seen != 11 || open != len(public) {
		t.Fatalf("the walk saw %d routes and %d public ones", seen, open)
	}
}

func docShareDB(t *testing.T) *gorm.DB {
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
	const name = "cac_test_doc_share_route"
	admin.Exec("DROP DATABASE IF EXISTS " + name)
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatalf("DB_HOST is set but a throwaway database cannot be created: %v", err)
	}
	adminSQL, _ := admin.DB()
	db, err := gorm.Open(postgres.Open(dsn(name)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if inner, _ := db.DB(); inner != nil {
			inner.Close()
		}
		admin.Exec("DROP DATABASE IF EXISTS " + name)
		adminSQL.Close()
	})
	if err := db.AutoMigrate(
		&domain.TaskSpace{}, &domain.TaskFolder{}, &domain.TaskList{}, &domain.User{},
		&domain.Doc{}, &domain.DocTab{}, &domain.DocVersion{}, &domain.DocAttachment{},
		&domain.DocPage{}, &domain.DocPagePoint{}, &domain.DocPointMessage{}, &domain.DocPointMessageFile{}, &domain.DocShareResponder{}, &domain.DocPageVersion{}, &domain.DocSection{}, &domain.Item{},
		&domain.DocShare{}, &domain.GraphLink{},
	); err != nil {
		t.Fatal(err)
	}
	if err := repository.EnsureSearchIndexes(db); err != nil {
		t.Fatal(err)
	}
	return db
}

// shareRouter: el grupo de docs con su JWT y las rutas de compartir, como en
// InitTaskRoutes. Los tokens personales de la prueba son `cac_pat_<org>_<scope>`.
func shareRouter(t *testing.T, db *gorm.DB) *chi.Mux { return shareRouterWith(t, db, nil, nil) }

func shareRouterWith(t *testing.T, db *gorm.DB, media *mediacore.Client, putter handler.ObjectPutter) *chi.Mux {
	t.Helper()
	middleware.UsePATAuthenticator(func(tok string) (*domain.ClaimsJWT, error) {
		parts := strings.SplitN(strings.TrimPrefix(tok, repository.PATPrefix), "_", 2)
		c := &domain.ClaimsJWT{UserID: "u-" + parts[0],
			Orgs: []domain.OrgMembershipClaim{{OrgID: parts[0], Role: domain.OrgRoleMember}}}
		if len(parts) == 2 && parts[1] != "" {
			c.Scopes = []string{parts[1]}
		}
		return c, nil
	})
	t.Cleanup(func() { middleware.UsePATAuthenticator(nil) })
	docs := repository.NewDocRepository(db)
	h := handler.NewDocShareHandler(
		service.NewDocShareService(repository.NewDocShareRepository(db), docs),
		service.NewDocService(docs), nil)
	if media != nil {
		h = handler.WithDocShareImages(h, media, putter)
	}
	r := chi.NewRouter()
	r.Route("/api/v1/docs", func(r chi.Router) {
		r.Use(middleware.AuthMiddleware)
		mountDocShareMemberRoutes(r, h)
	})
	mountDocShareRoutes(r, h)
	return r
}

func call(r http.Handler, method, path, token, body string) *httptest.ResponseRecorder {
	req := httptest.NewRequest(method, path, bytes.NewBufferString(body))
	req.Header.Set("Content-Type", "application/json")
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+repository.PATPrefix+token)
	}
	rec := httptest.NewRecorder()
	r.ServeHTTP(rec, req)
	return rec
}

// Crear y revocar un enlace con un token personal pide `docs:share`; con
// `docs:write` o `docs:manage` no basta. Listar es leer y no lo pide. Y quien
// no es de la organización no crea, no lista ni revoca: 404, como al leer el doc.
func TestSharingAPageNeedsItsOwnScopeAndReadAccess(t *testing.T) {
	db := docShareDB(t)
	r := shareRouter(t, db)
	sp := &domain.TaskSpace{OrgID: "org1", Name: "Proteus"}
	db.Create(sp)
	l := &domain.TaskList{SpaceID: sp.ID, Name: "Apps"}
	db.Create(l)
	p, err := repository.NewDocRepository(db).CreatePage("org1", domain.DocOwnerList, l.ID,
		domain.CreateDocPageRequest{Title: "Root"}, "u-org1")
	if err != nil {
		t.Fatal(err)
	}
	shares := "/api/v1/docs/list/" + l.ID + "/pages/" + p.ID + "/shares"
	ttl := `{"ttlHours":168}`

	for _, tok := range []string{"org1_", "org1_docs:write", "org1_docs:manage"} {
		if rec := call(r, http.MethodPost, shares, tok, ttl); rec.Code != http.StatusForbidden {
			t.Errorf("a token %q creates a share: %d %s", tok, rec.Code, rec.Body)
		}
	}
	if rec := call(r, http.MethodPost, shares, "org2_docs:share", ttl); rec.Code != http.StatusNotFound {
		t.Errorf("an outsider creates a share: %d %s", rec.Code, rec.Body)
	}
	if rec := call(r, http.MethodPost, shares, "org1_docs:share", `{"ttlHours":48}`); rec.Code != http.StatusBadRequest {
		t.Errorf("48 hours: %d %s", rec.Code, rec.Body)
	}
	rec := call(r, http.MethodPost, shares, "org1_docs:share", ttl)
	if rec.Code != http.StatusCreated {
		t.Fatalf("a token with docs:share: %d %s", rec.Code, rec.Body)
	}
	var created struct {
		Data domain.DocShareResponse `json:"data"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &created); err != nil {
		t.Fatal(err)
	}
	if created.Data.Link == "" || created.Data.PageID != p.ID || created.Data.CreatedBy != "u-org1" {
		t.Fatalf("the created share: %+v", created.Data)
	}

	if rec := call(r, http.MethodGet, shares, "org1_", ""); rec.Code != http.StatusOK || !strings.Contains(rec.Body.String(), created.Data.ID) {
		t.Errorf("a read-only token does not list: %d %s", rec.Code, rec.Body)
	}
	if rec := call(r, http.MethodGet, shares, "org2_docs:share", ""); rec.Code != http.StatusNotFound {
		t.Errorf("an outsider lists: %d %s", rec.Code, rec.Body)
	}

	revoke := "/api/v1/doc-shares/" + created.Data.ID
	if rec := call(r, http.MethodDelete, revoke, "org1_docs:manage", ""); rec.Code != http.StatusForbidden {
		t.Errorf("docs:manage revokes: %d", rec.Code)
	}
	if rec := call(r, http.MethodDelete, revoke, "org2_docs:share", ""); rec.Code != http.StatusNotFound {
		t.Errorf("an outsider revokes: %d", rec.Code)
	}

	pub := httptest.NewRequest(http.MethodGet, "/api/v1/shared-docs", nil)
	pub.Header.Set(handler.DocShareHeader, created.Data.Link)
	out := httptest.NewRecorder()
	r.ServeHTTP(out, pub)
	if out.Code != http.StatusOK {
		t.Fatalf("the public doc with the header: %d %s", out.Code, out.Body)
	}

	if rec := call(r, http.MethodDelete, revoke, "org1_docs:share", ""); rec.Code != http.StatusNoContent {
		t.Fatalf("revoking with docs:share: %d %s", rec.Code, rec.Body)
	}
	out = httptest.NewRecorder()
	r.ServeHTTP(out, pub)
	if out.Code != http.StatusNotFound {
		t.Errorf("a revoked link: %d", out.Code)
	}
	var row domain.DocShare
	db.First(&row, "id = ?", created.Data.ID)
	if row.RevokedAt == nil || time.Since(*row.RevokedAt) > time.Minute {
		t.Errorf("the row was not revoked: %+v", row.RevokedAt)
	}
}

// La lista de toda la organización: un miembro la lee con un token sin
// permisos (es leer, como la lista por página), y sale el enlace que abrió;
// quien no es de la organización recibe 404, no 403 ni una lista vacía.
func TestANonMemberGets404ForTheOrgList(t *testing.T) {
	db := docShareDB(t)
	r := shareRouter(t, db)
	sp := &domain.TaskSpace{OrgID: "org1", Name: "Proteus"}
	db.Create(sp)
	l := &domain.TaskList{SpaceID: sp.ID, Name: "Apps"}
	db.Create(l)
	p, err := repository.NewDocRepository(db).CreatePage("org1", domain.DocOwnerList, l.ID,
		domain.CreateDocPageRequest{Title: "Guide"}, "u-org1")
	if err != nil {
		t.Fatal(err)
	}
	rec := call(r, http.MethodPost, "/api/v1/docs/list/"+l.ID+"/pages/"+p.ID+"/shares", "org1_docs:share", `{"ttlHours":720}`)
	if rec.Code != http.StatusCreated {
		t.Fatalf("creating the share: %d %s", rec.Code, rec.Body)
	}

	list := "/api/v1/organizations/org1/doc-shares"
	if rec := call(r, http.MethodGet, list, "org2_docs:share", ""); rec.Code != http.StatusNotFound {
		t.Errorf("an outsider gets the org list: %d %s", rec.Code, rec.Body)
	}
	rec = call(r, http.MethodGet, list+"?space="+sp.ID, "org1_", "")
	if rec.Code != http.StatusOK {
		t.Fatalf("a member with a read-only token: %d %s", rec.Code, rec.Body)
	}
	var got struct {
		Data []domain.OrgDocShareResponse `json:"data"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &got); err != nil {
		t.Fatal(err)
	}
	if len(got.Data) != 1 || got.Data[0].PageTitle != "Guide" || got.Data[0].SpaceID != sp.ID || got.Data[0].Link == "" {
		t.Fatalf("the org list: %+v", got.Data)
	}
}

func publicCall(r http.Handler, method, path, token, responder, body string) *httptest.ResponseRecorder {
	req := httptest.NewRequest(method, path, bytes.NewBufferString(body))
	req.Header.Set("Content-Type", "application/json")
	if token != "" {
		req.Header.Set(handler.DocShareHeader, token)
	}
	if responder != "" {
		req.Header.Set(handler.DocResponderHeader, responder)
	}
	rec := httptest.NewRecorder()
	r.ServeHTTP(rec, req)
	return rec
}

// Sin token, ninguna de las puertas públicas enseña nada: el mismo 404 sin
// título, cuerpo ni nombre, sea leer, sondear o contestar. Y con un enlace de
// responder, la respuesta entra por el enrutado de verdad y sale en el sondeo.
func TestTheSharedPageWithoutTokenShowsNothing(t *testing.T) {
	db := docShareDB(t)
	r := shareRouter(t, db)
	sp := &domain.TaskSpace{OrgID: "org1", Name: "Proteus"}
	db.Create(sp)
	l := &domain.TaskList{SpaceID: sp.ID, Name: "Apps"}
	db.Create(l)
	p, err := repository.NewDocRepository(db).CreatePage("org1", domain.DocOwnerList, l.ID,
		domain.CreateDocPageRequest{Title: "Propuesta secreta", Body: "- [[1 aprobar]] Título nuevo para el blog"}, "u-org1")
	if err != nil {
		t.Fatal(err)
	}
	rec := call(r, http.MethodPost, "/api/v1/docs/list/"+l.ID+"/pages/"+p.ID+"/shares", "org1_docs:share",
		`{"ttlHours":168,"mode":"respond","audience":"Equipo","roster":["Ana"]}`)
	if rec.Code != http.StatusCreated {
		t.Fatalf("creating a respond link: %d %s", rec.Code, rec.Body)
	}
	var created struct {
		Data domain.DocShareResponse `json:"data"`
	}
	_ = json.Unmarshal(rec.Body.Bytes(), &created)
	if created.Data.Mode != "respond" || created.Data.Audience != "Equipo" {
		t.Fatalf("the created link: %+v", created.Data)
	}

	key := strings.Repeat("k", 43)
	answer := fmt.Sprintf(`{"pageId":%q,"point":"1","name":"Ana","verdict":"approve","baseHash":%q}`, p.ID, p.BodyHash)
	for _, c := range []struct{ method, path, body string }{
		{http.MethodGet, "/api/v1/shared-docs", ""},
		{http.MethodGet, "/api/v1/shared-docs/activity?since=0", ""},
		{http.MethodPost, "/api/v1/shared-docs/messages", answer},
		{http.MethodGet, "/api/v1/shared-docs/messages/" + p.ID + "/attachment", ""},
	} {
		for _, tok := range []string{"", created.Data.ID + ".forged"} {
			rec := publicCall(r, c.method, c.path, tok, key, c.body)
			if rec.Code != http.StatusNotFound || strings.Contains(rec.Body.String(), "Propuesta") ||
				strings.Contains(rec.Body.String(), "blog") || strings.Contains(rec.Body.String(), "Ana") {
				t.Errorf("%s %s with token %q: %d %s", c.method, c.path, tok, rec.Code, rec.Body)
			}
		}
	}

	if rec := publicCall(r, http.MethodPost, "/api/v1/shared-docs/messages", created.Data.Link, key, answer); rec.Code != http.StatusCreated {
		t.Fatalf("answering through the router: %d %s", rec.Code, rec.Body)
	}
	rec = publicCall(r, http.MethodGet, "/api/v1/shared-docs/activity?since=0", created.Data.Link, key, "")
	if rec.Code != http.StatusOK || !strings.Contains(rec.Body.String(), `"mine":true`) || !strings.Contains(rec.Body.String(), `"cursor":1`) {
		t.Fatalf("the poll after answering: %d %s", rec.Code, rec.Body)
	}
	bad := fmt.Sprintf(`{"pageId":%q,"point":"7","name":"Ana","verdict":"approve"}`, p.ID)
	if rec := publicCall(r, http.MethodPost, "/api/v1/shared-docs/messages", created.Data.Link, key, bad); rec.Code != http.StatusUnprocessableEntity ||
		!strings.Contains(rec.Body.String(), "point-unknown") || !strings.Contains(rec.Body.String(), "no point 7") {
		t.Fatalf("an unknown point: %d %s", rec.Code, rec.Body)
	}
}

// El equipo propone, no vota: un mensaje de un miembro con `verdict` o
// `choice` se rechaza diciendo el campo, y uno con texto entra como del
// equipo, verificado y sin contar en el consenso. Por el enrutado de verdad,
// con un token de `docs:write` (lo que usa el agente).
//
// Roturas que atrapa: aceptar campos de más en la puerta de miembros (un voto
// colado como texto que nadie ve); contar el mensaje de un miembro como voto.
func TestAMemberMessageCannotVote(t *testing.T) {
	db := docShareDB(t)
	r := shareRouter(t, db)
	sp := &domain.TaskSpace{OrgID: "org1", Name: "Proteus"}
	db.Create(sp)
	l := &domain.TaskList{SpaceID: sp.ID, Name: "Apps"}
	db.Create(l)
	p, err := repository.NewDocRepository(db).CreatePage("org1", domain.DocOwnerList, l.ID,
		domain.CreateDocPageRequest{Title: "Propuesta", Body: "- [[1 aprobar]] Título nuevo\n- [[2 elegir:A,B]] Portada"}, "u-org1")
	if err != nil {
		t.Fatal(err)
	}
	points := "/api/v1/docs/list/" + l.ID + "/pages/" + p.ID + "/points"
	for _, body := range []string{`{"body":"sí","verdict":"approve"}`, `{"body":"la A","choice":"A"}`} {
		rec := call(r, http.MethodPost, points+"/1/messages", "org1_docs:write", body)
		if rec.Code != http.StatusBadRequest || (!strings.Contains(rec.Body.String(), "verdict") && !strings.Contains(rec.Body.String(), "choice")) {
			t.Errorf("a member votes with %s: %d %s", body, rec.Code, rec.Body)
		}
	}
	if rec := call(r, http.MethodPost, points+"/1/messages", "org1_", `{"body":"de acuerdo"}`); rec.Code != http.StatusForbidden {
		t.Errorf("a token without docs:write replies: %d %s", rec.Code, rec.Body)
	}
	if rec := call(r, http.MethodPost, points+"/1/messages", "org2_docs:write", `{"body":"de acuerdo"}`); rec.Code != http.StatusNotFound {
		t.Errorf("an outsider replies: %d %s", rec.Code, rec.Body)
	}
	rec := call(r, http.MethodPost, points+"/1/messages", "org1_docs:write", `{"body":"de acuerdo"}`)
	if rec.Code != http.StatusCreated {
		t.Fatalf("a member replies: %d %s", rec.Code, rec.Body)
	}
	if rec := call(r, http.MethodPost, points+"/_/messages", "org1_docs:write", `{"body":"en general, bien"}`); rec.Code != http.StatusCreated {
		t.Fatalf("a member comments on the page: %d %s", rec.Code, rec.Body)
	}
	if rec := call(r, http.MethodPost, points+"/9/messages", "org1_docs:write", `{"body":"x"}`); rec.Code != http.StatusUnprocessableEntity {
		t.Errorf("a reply to an unknown point: %d %s", rec.Code, rec.Body)
	}

	rec = call(r, http.MethodGet, points+"?since=0", "org1_", "")
	var got struct {
		Data domain.MemberPoints `json:"data"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &got); err != nil || rec.Code != http.StatusOK {
		t.Fatalf("reading the points: %d %s", rec.Code, rec.Body)
	}
	if len(got.Data.Points) != 2 || got.Data.Points[0].ID != "1" || len(got.Data.General) != 1 || got.Data.Cursor != 2 {
		t.Fatalf("the points: %+v", got.Data)
	}
	pt := got.Data.Points[0]
	if pt.Consensus.State != domain.ConsensusNone || len(pt.Consensus.Votes) != 0 || pt.Pending {
		t.Fatalf("a member message counted as a vote or as pending: %+v", pt)
	}
	if m := pt.Messages[0]; m.Author.External || !m.Author.Verified || !m.Author.ViaAgent || m.Verdict != nil {
		t.Fatalf("the member message: %+v", m)
	}

	// Marcar también pide docs:write, y un campo de más se rechaza.
	if rec := call(r, http.MethodPatch, points+"/1", "org1_", `{"status":"applied"}`); rec.Code != http.StatusForbidden {
		t.Errorf("a token without docs:write marks: %d %s", rec.Code, rec.Body)
	}
	if rec := call(r, http.MethodPatch, points+"/1", "org1_docs:write", `{"status":"applied","verdict":"approve"}`); rec.Code != http.StatusBadRequest {
		t.Errorf("an unknown field when marking: %d %s", rec.Code, rec.Body)
	}
	if rec := call(r, http.MethodPatch, points+"/1", "org1_docs:write", `{"status":"applied","sha":"a1b2c3d"}`); rec.Code != http.StatusOK ||
		!strings.Contains(rec.Body.String(), `"appliedSha":"a1b2c3d"`) {
		t.Errorf("marking applied: %d %s", rec.Code, rec.Body)
	}
}
