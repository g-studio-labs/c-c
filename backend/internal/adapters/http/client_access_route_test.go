package http_test

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"mime/multipart"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"regexp"
	"strings"
	"testing"
	"time"

	"github.com/go-chi/chi/v5"
	"github.com/google/uuid"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	adapterhttp "github.com/guz-studio/cac/backend/internal/adapters/http"
	"github.com/guz-studio/cac/backend/internal/adapters/middleware"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// Cuentas de cliente (command-and-control-769), sobre el router entero y la
// base migrada como al arrancar: una cuenta del espacio A contra los datos del
// espacio B y contra lo interno del A.

type clientRig struct {
	t      *testing.T
	db     *gorm.DB
	router *chi.Mux

	org, admin, client, clientID string
	spaceA, spaceB, listA, listB string
	chanA, chanB                 string

	public, internal, strayed, other string
	shot, hiddenShot                 string
}

func newClientRig(t *testing.T) *clientRig {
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
	name := fmt.Sprintf("cac_test_clients_%d", time.Now().UnixNano())
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatal(err)
	}
	log.SetOutput(io.Discard)
	t.Setenv("DATABASE_URL", dsn(name))
	previous := repository.DATABASE
	repository.DBConnection()
	db := repository.DATABASE
	t.Cleanup(func() {
		log.SetOutput(os.Stderr)
		repository.DATABASE = previous
		service.SetRecipientBlock(nil)
		if inner, err := db.DB(); err == nil {
			inner.Close()
		}
		admin.Exec("DROP DATABASE IF EXISTS " + name + " WITH (FORCE)")
	})

	r := &clientRig{t: t, db: db, router: adapterhttp.InitRoutes(db), org: uuid.NewString()}
	org := &domain.Organization{Name: "Acme", Slug: "acme-" + uuid.NewString()[:8]}
	org.ID = r.org
	r.create(org)
	adminID := r.user("admin")
	r.create(&domain.OrgMembership{OrgID: r.org, UserID: adminID, Role: domain.OrgRoleAdmin})
	r.admin = r.token(adminID, domain.OrgMembershipClaim{OrgID: r.org, Role: domain.OrgRoleAdmin})

	channel := func(slug string) string {
		p := &domain.ReportProject{OrgID: r.org, Name: slug, Slug: slug, IngestKeyHash: []byte(slug), IsActive: true}
		p.ID = uuid.NewString()
		r.create(p)
		return p.ID
	}
	r.chanA, r.chanB = channel("blue"), channel("green")
	space := func(name, channel string) (string, string) {
		sp := &domain.TaskSpace{OrgID: r.org, Name: name, Key: strings.ToLower(name), ProjectID: &channel}
		sp.ID = uuid.NewString()
		r.create(sp)
		l := &domain.TaskList{SpaceID: sp.ID, Name: "Requests"}
		l.ID = uuid.NewString()
		r.create(l)
		return sp.ID, l.ID
	}
	r.spaceA, r.listA = space("Blue", r.chanA)
	r.spaceB, r.listB = space("Green", r.chanB)

	seq := 0
	item := func(space, list, channel, title string, v domain.ItemVisibility) string {
		seq++
		it := &domain.Item{OrgID: r.org, SpaceID: space, ListID: list, ProjectID: channel, Seq: seq,
			Title: title, Description: "about " + title, Status: domain.ReportPending, Visibility: v}
		it.ID = uuid.NewString()
		r.create(it)
		return it.ID
	}
	r.public = item(r.spaceA, r.listA, r.chanA, "blue printer", domain.VisibilityPublic)
	r.internal = item(r.spaceA, r.listA, r.chanA, "blue margin", domain.VisibilityInternal)
	r.strayed = item(r.spaceA, r.listA, r.chanB, "green dragged over", domain.VisibilityPublic)
	r.other = item(r.spaceB, r.listB, r.chanB, "green printer", domain.VisibilityPublic)

	comment := func(body string, kind domain.ReportCommentKind, v domain.ItemVisibility) string {
		c := &domain.ItemComment{ItemID: r.public, Kind: kind, Visibility: v, Body: body, AuthorUserID: &adminID}
		c.ID = uuid.NewString()
		r.create(c)
		return c.ID
	}
	seen := comment("we are on it", domain.CommentKindUser, domain.VisibilityPublic)
	hidden := comment("zebra note between us", domain.CommentKindUser, domain.VisibilityInternal)
	comment("assigned to somebody", domain.CommentKindSystem, domain.VisibilityPublic)
	image := func(commentID string) string {
		img := &domain.ReportImage{ItemID: r.public, CommentID: &commentID, Path: "k/" + commentID, FileName: "s.webp"}
		img.ID = uuid.NewString()
		r.create(img)
		return img.ID
	}
	r.shot, r.hiddenShot = image(seen), image(hidden)

	// La cuenta se crea por la ruta de verdad.
	code, body := r.call("POST", "/api/v1/organizations/"+r.org+"/clients", r.admin,
		`{"name":"Cleo","email":"cleo@example.test","spaceIds":["`+r.spaceA+`"]}`)
	var out domain.APIResponse[domain.CreateAccountResponse]
	_ = json.Unmarshal([]byte(body), &out)
	if code != http.StatusCreated || out.Data.UserID == "" {
		t.Fatalf("invite → %d %s", code, body)
	}
	r.clientID = out.Data.UserID
	r.client = r.token(r.clientID)
	return r
}

func (r *clientRig) create(v any) {
	r.t.Helper()
	if err := r.db.Create(v).Error; err != nil {
		r.t.Fatal(err)
	}
}

func (r *clientRig) user(name string) string {
	u := &domain.User{Username: name + "-" + uuid.NewString()[:6], Name: name, Email: name + "-" + uuid.NewString()[:6] + "@example.test", Password: "x"}
	u.ID = uuid.NewString()
	r.create(u)
	return u.ID
}

// confirmedUser: una cuenta que ya confirmó su correo.
func (r *clientRig) confirmedUser(name string) string {
	id := r.user(name)
	if err := r.db.Model(&domain.User{}).Where("id = ?", id).Update("verified_email", gorm.Expr("lower(email)")).Error; err != nil {
		r.t.Fatal(err)
	}
	return id
}

func (r *clientRig) token(userID string, orgs ...domain.OrgMembershipClaim) string {
	pair, err := repository.GenerateTokens(userID, userID, false, orgs)
	if err != nil {
		r.t.Fatal(err)
	}
	return pair.AccessToken
}

func (r *clientRig) do(req *http.Request) (int, string) {
	rec := httptest.NewRecorder()
	// Con plazo: si el portero dejara pasar el stream de eventos, que la prueba
	// lo diga en vez de quedarse escuchando.
	ctx, cancel := context.WithTimeout(req.Context(), 5*time.Second)
	defer cancel()
	r.router.ServeHTTP(rec, req.WithContext(ctx))
	return rec.Code, rec.Body.String()
}

func (r *clientRig) call(method, path, token, body string) (int, string) {
	req := httptest.NewRequest(method, path, strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+token)
	}
	return r.do(req)
}

const clientRoutesFile = "testdata/client_routes.txt"

// Todas las rutas registradas están clasificadas en testdata/client_routes.txt
// (`client` = la cuenta de cliente la alcanza, `denied` = 403), y el router
// hace lo que el fichero dice. Una ruta nueva sin clasificar pone esto en rojo;
// mientras tanto el portero ya la niega.
func TestEveryRouteIsClassifiedForClientAccounts(t *testing.T) {
	r := newClientRig(t)

	class := map[string]string{}
	raw, err := os.ReadFile(clientRoutesFile)
	if err != nil {
		t.Fatal(err)
	}
	for _, line := range strings.Split(string(raw), "\n") {
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		f := strings.Fields(line)
		class[f[1]+" "+f[2]] = f[0]
	}

	var routes []string
	if err := chi.Walk(r.router, func(method, route string, _ http.Handler, _ ...func(http.Handler) http.Handler) error {
		routes = append(routes, method+" "+route)
		return nil
	}); err != nil {
		t.Fatal(err)
	}

	// Datos del espacio B, y lo interno del A.
	params := regexp.MustCompile(`\{([^}:]+)(:[^}]*)?\}|\*`)
	fill := func(route string, itemID string) string {
		return params.ReplaceAllStringFunc(route, func(p string) string {
			switch {
			case p == "{spaceId}":
				return r.spaceB
			case p == "{itemId}":
				return itemID
			case p == "{kind}":
				if strings.Contains(route, "/graph/") {
					return "task"
				}
				return "space"
			case p == "{orgId}" || strings.HasPrefix(route, "/api/v1/organizations/{id}") && p == "{id}":
				return r.org
			case p == "{ownerId}":
				return r.spaceB
			case p == "{imageId}":
				return r.hiddenShot
			case p == "{userId}":
				return r.clientID
			case p == "{id}" && strings.HasPrefix(route, "/api/v1/task-spaces"):
				return r.spaceB
			case p == "{id}" && strings.HasPrefix(route, "/api/v1/task-lists"):
				return r.listB
			case p == "{id}" && strings.HasPrefix(route, "/api/v1/report-projects"):
				return r.chanB
			case p == "{id}":
				return itemID
			}
			return uuid.NewString()
		})
	}

	ticket := func(scope string) string {
		tok, _, err := repository.SignURLTicket(&domain.ClaimsJWT{UserID: r.clientID}, scope, time.Now())
		if err != nil {
			t.Fatal(err)
		}
		return tok
	}
	refused := func(code int, body string) bool {
		return code == http.StatusForbidden && strings.Contains(body, "client-account")
	}

	listed := map[string]bool{}
	for _, route := range routes {
		method, pattern, _ := strings.Cut(route, " ")
		kind, ok := class[route]
		if !ok {
			t.Errorf("%s is not classified in %s", route, clientRoutesFile)
			continue
		}
		listed[route] = true
		path := fill(pattern, r.other)
		reach := middleware.ClientMayReach(method, path)
		if method == http.MethodOptions {
			continue // el preflight no lleva credencial
		}
		switch kind {
		case "denied":
			if reach {
				t.Errorf("%s is classified denied but the gate lets it through", route)
				continue
			}
			for _, target := range []string{r.other, r.internal} {
				p := fill(pattern, target)
				if code, body := r.call(method, p, r.client, `{}`); !refused(code, body) && method != http.MethodHead {
					t.Errorf("%s with the session → %d %.120s", route, code, body)
				}
			}
			if method == http.MethodGet {
				for _, scope := range []string{repository.URLScopeMedia, repository.URLScopeEvents} {
					if code, body := r.call(method, path+"?token="+ticket(scope), "", ""); !refused(code, body) {
						t.Errorf("%s with a %s ticket → %d %.120s", route, scope, code, body)
					}
				}
			}
		case "client":
			if !reach {
				t.Errorf("%s is classified client but the gate refuses it", route)
			}
			// Lo que lleva el id de un espacio no contesta por el ajeno.
			if strings.Contains(pattern, "{spaceId}") {
				code, body := r.call(method, path, r.client, `{}`)
				if method == http.MethodPost {
					code, body = r.reply(r.spaceB, r.other, "hello")
				}
				if code != http.StatusNotFound {
					t.Errorf("%s on the other space → %d %.120s", route, code, body)
				}
			}
		default:
			t.Errorf("%s has an unknown class %q", route, kind)
		}
	}
	for route := range class {
		if !listed[route] {
			t.Errorf("%s is classified but no longer registered", route)
		}
	}
}

func (r *clientRig) reply(space, item, text string) (int, string) {
	var buf bytes.Buffer
	w := multipart.NewWriter(&buf)
	_ = w.WriteField("body", text)
	w.Close()
	req := httptest.NewRequest("POST", "/api/v1/client/spaces/"+space+"/items/"+item+"/comments", &buf)
	req.Header.Set("Content-Type", w.FormDataContentType())
	req.Header.Set("Authorization", "Bearer "+r.client)
	return r.do(req)
}

// Dentro de su espacio ve lo público de su canal y nada de lo interno.
func TestAClientSeesOnlyThePublicSideOfItsSpace(t *testing.T) {
	r := newClientRig(t)
	get := func(path string) (int, string) { return r.call("GET", "/api/v1/client/spaces"+path, r.client, "") }
	items := "/" + r.spaceA + "/items"

	code, body := get("/")
	if code != 200 || !strings.Contains(body, r.spaceA) || strings.Contains(body, r.spaceB) {
		t.Fatalf("spaces → %d %s", code, body)
	}
	code, body = get(items)
	if code != 200 || !strings.Contains(body, r.public) || !strings.Contains(body, `"total":1`) {
		t.Fatalf("items → %d %s", code, body)
	}
	for q, total := range map[string]string{"printer": `"total":1`, "on+it": `"total":1`, "zebra": `"total":0`, "margin": `"total":0`, "green": `"total":0`, "%25": `"total":0`} {
		if code, body = get(items + "?q=" + q); code != 200 || !strings.Contains(body, total) {
			t.Errorf("search %s → %d %s", q, code, body)
		}
	}
	code, body = get(items + "/" + r.public)
	if code != 200 || !strings.Contains(body, "we are on it") || !strings.Contains(body, r.shot) {
		t.Fatalf("detail → %d %s", code, body)
	}
	for _, leak := range []string{"zebra", "assigned to", r.hiddenShot, "assignee", "telemetry", "priority"} {
		if strings.Contains(body, leak) {
			t.Errorf("detail leaks %q: %s", leak, body)
		}
	}
	for _, id := range []string{r.internal, r.strayed, r.other} {
		if code, body = get(items + "/" + id); code != 404 {
			t.Errorf("item %s → %d %s", id, code, body)
		}
		if code, body = r.reply(r.spaceA, id, "hi"); code != 404 {
			t.Errorf("reply to %s → %d %s", id, code, body)
		}
	}
	// Sin almacén en la prueba: la que se ve llega hasta él, la interna no.
	if code, _ = get(items + "/" + r.public + "/images/" + r.shot); code != http.StatusServiceUnavailable {
		t.Errorf("visible image → %d", code)
	}
	if code, _ = get(items + "/" + r.public + "/images/" + r.hiddenShot); code != 404 {
		t.Errorf("internal image → %d", code)
	}

	code, body = r.reply(r.spaceA, r.public, "thanks a lot")
	if code != http.StatusCreated || !strings.Contains(body, `"author":"client","authorName":"Cleo","mine":true,"body":"thanks a lot"`) {
		t.Fatalf("reply → %d %s", code, body)
	}
}

// Quitar el espacio vale para la petición siguiente, con la misma sesión y el
// mismo token personal; y la cuenta sigue siendo de cliente.
func TestRevokingAClientTakesEffectAtOnce(t *testing.T) {
	r := newClientRig(t)
	plain, hash, err := repository.GeneratePAT()
	if err != nil {
		t.Fatal(err)
	}
	pat := &domain.PersonalAccessToken{UserID: r.clientID, Name: "t", TokenHash: hash}
	pat.ID = uuid.NewString()
	r.create(pat)
	for _, path := range []string{"/api/v1/task-spaces/", "/api/v1/search/?q=printer", "/api/v1/context", "/api/v1/notifications/"} {
		if code, body := r.call("GET", path, plain, ""); code != 403 {
			t.Errorf("personal token %s → %d %.100s", path, code, body)
		}
	}
	item := "/api/v1/client/spaces/" + r.spaceA + "/items/" + r.public
	if code, _ := r.call("GET", item, plain, ""); code != 200 {
		t.Fatalf("its own item → %d", code)
	}
	if code, body := r.call("DELETE", "/api/v1/organizations/"+r.org+"/clients/"+r.clientID, r.admin, ""); code != 200 {
		t.Fatalf("remove → %d %s", code, body)
	}
	for _, tok := range []string{r.client, plain} {
		if code, _ := r.call("GET", item, tok, ""); code != 404 {
			t.Errorf("after removal → %d", code)
		}
		if code, _ := r.call("GET", "/api/v1/task-spaces/", tok, ""); code != 403 {
			t.Errorf("a removed client account became a free account: %d", code)
		}
	}
}

// Quien era del equipo y pasa a cliente: el token viejo, que aún dice que es
// miembro, ya no abre nada; y deja de recibir avisos.
func TestAFormerMemberWhoBecomesAClientKeepsNothing(t *testing.T) {
	r := newClientRig(t)
	id := r.confirmedUser("former")
	r.create(&domain.OrgMembership{OrgID: r.org, UserID: id, Role: domain.OrgRoleMember})
	old := r.token(id, domain.OrgMembershipClaim{OrgID: r.org, Role: domain.OrgRoleMember})
	var u domain.User
	r.db.First(&u, "id = ?", id)

	invite := `{"name":"F","email":"` + u.Email + `","spaceIds":["` + r.spaceA + `"]}`
	if code, body := r.call("POST", "/api/v1/organizations/"+r.org+"/clients", r.admin, invite); code != 409 {
		t.Fatalf("a member cannot also be a client → %d %s", code, body)
	}
	if code, body := r.call("DELETE", "/api/v1/organizations/"+r.org+"/members/"+id, r.admin, ""); code >= 300 {
		t.Fatalf("remove member → %d %s", code, body)
	}
	// Un stream que dejó abierto de cuando era del equipo se cuelga al pasar a
	// cliente, y no puede abrir otro.
	srv := httptest.NewServer(r.router)
	defer srv.Close()
	listen := func() (*http.Response, error) {
		req, _ := http.NewRequest("GET", srv.URL+"/api/v1/events", nil)
		req.Header.Set("Authorization", "Bearer "+old)
		return srv.Client().Do(req)
	}
	stream, err := listen()
	if err != nil || stream.StatusCode != 200 {
		t.Fatalf("stream before → %v %v", stream, err)
	}
	ended := make(chan struct{})
	go func() {
		_, _ = io.Copy(io.Discard, stream.Body)
		close(ended)
	}()
	time.Sleep(200 * time.Millisecond)
	if code, body := r.call("POST", "/api/v1/organizations/"+r.org+"/clients", r.admin, invite); code != 201 {
		t.Fatalf("invite → %d %s", code, body)
	}
	select {
	case <-ended:
	case <-time.After(5 * time.Second):
		t.Error("the open stream was not closed")
		stream.Body.Close()
	}
	if again, err := listen(); err != nil || again.StatusCode != 403 {
		t.Errorf("stream after → %v %v", again, err)
	}
	if code, body := r.call("GET", "/api/v1/task-spaces/", old, ""); code != 403 {
		t.Errorf("old token → %d %.100s", code, body)
	}

	notes := service.NewNotificationService(repository.NewNotificationRepository(r.db))
	notes.Notify(domain.Aviso{UserID: id, OrgID: r.org, Kind: "mention", Body: "secret"})
	journal := service.NewEventJournal(repository.NewUserEventRepository(r.db), events.NewHub())
	if _, created, err := journal.Append(domain.UserEventInput{UserID: id, OrgID: r.org, Type: "x"}); created || err != nil {
		t.Errorf("the journal took an event for a client account: %v %v", created, err)
	}
	var n int64
	r.db.Model(&domain.Notification{}).Where("user_id = ?", id).Count(&n)
	if n != 0 {
		t.Errorf("a client account got %d notifications", n)
	}
}

// Quien es miembro de otra organización no queda restringido, y el espacio de
// cliente no le abre nada más de ésta.
func TestAMemberElsewhereWhoIsAlsoAClientStaysAMember(t *testing.T) {
	r := newClientRig(t)
	org := &domain.Organization{Name: "Other", Slug: "o-" + uuid.NewString()[:8]}
	org.ID = uuid.NewString()
	r.create(org)
	id := r.confirmedUser("both")
	r.create(&domain.OrgMembership{OrgID: org.ID, UserID: id, Role: domain.OrgRoleAdmin})
	var u domain.User
	r.db.First(&u, "id = ?", id)
	if code, body := r.call("POST", "/api/v1/organizations/"+r.org+"/clients", r.admin,
		`{"name":"B","email":"`+u.Email+`","spaceIds":["`+r.spaceA+`"]}`); code != 201 {
		t.Fatalf("invite → %d %s", code, body)
	}
	tok := r.token(id, domain.OrgMembershipClaim{OrgID: org.ID, Role: domain.OrgRoleAdmin})
	if code, _ := r.call("GET", "/api/v1/task-spaces/", tok, ""); code != 200 {
		t.Errorf("their own org → %d", code)
	}
	if code, _ := r.call("GET", "/api/v1/tasks/"+r.internal, tok, ""); code != 404 {
		t.Errorf("internal task of the client org → %d", code)
	}
	if code, _ := r.call("GET", "/api/v1/client/spaces/"+r.spaceA+"/items/"+r.public, tok, ""); code != 200 {
		t.Errorf("client item → %d", code)
	}
	// Hacerlo miembro y sacarlo le quita también el espacio de cliente.
	r.create(&domain.OrgMembership{OrgID: r.org, UserID: id, Role: domain.OrgRoleViewer})
	if code, body := r.call("DELETE", "/api/v1/organizations/"+r.org+"/members/"+id, r.admin, ""); code >= 300 {
		t.Fatalf("remove member → %d %s", code, body)
	}
	if code, _ := r.call("GET", "/api/v1/client/spaces/"+r.spaceA+"/items/"+r.public, tok, ""); code != 404 {
		t.Errorf("client item after leaving the organization → %d", code)
	}
	// Y ni un admin de otra organización reparte espacios de ésta.
	if code, _ := r.call("PUT", "/api/v1/organizations/"+r.org+"/clients/"+r.clientID, tok,
		`{"spaceIds":["`+r.spaceA+`"]}`); code != 403 {
		t.Errorf("foreign admin → %d", code)
	}
	if code, _ := r.call("PUT", "/api/v1/organizations/"+r.org+"/clients/"+r.clientID, r.admin,
		`{"spaceIds":["`+uuid.NewString()+`"]}`); code != 400 {
		t.Errorf("unknown space → %d", code)
	}
}

func TestAClientSearchOnlyMatchesWhatItIsShown(t *testing.T) {
	r := newClientRig(t)
	link := "see [Merger with Zeta](/tasks?doc=list:" + r.listA + "&page=0b9c2c4e-1111-4222-8333-944445555666)"
	r.db.Model(&domain.Item{}).Where("id = ?", r.public).Update("description", link)
	r.db.Model(&domain.ItemComment{}).Where("item_id = ? AND body = ?", r.public, "we are on it").Update("body", "as said in "+link)
	search := func(q string) string {
		_, body := r.call("GET", "/api/v1/client/spaces/"+r.spaceA+"/items?q="+url.QueryEscape(q), r.client, "")
		return body
	}
	for _, q := range []string{"Merger with Z", "0b9c2c4e"} {
		if body := search(q); !strings.Contains(body, `"total":0`) {
			t.Errorf("%q matched hidden text: %s", q, body)
		}
	}
	for _, q := range []string{"internal doc", "AS SAID", "printer"} {
		if body := search(q); !strings.Contains(body, `"total":1`) {
			t.Errorf("%q should match what the client reads: %s", q, body)
		}
	}
}

func TestAFormerMemberWithAnotherOrganizationLosesThisOneAtOnce(t *testing.T) {
	r := newClientRig(t)
	other := &domain.Organization{Name: "Other", Slug: "o-" + uuid.NewString()[:8]}
	other.ID = uuid.NewString()
	r.create(other)
	id := r.confirmedUser("max")
	r.create(&domain.OrgMembership{OrgID: other.ID, UserID: id, Role: domain.OrgRoleAdmin})
	elsewhere := domain.OrgMembershipClaim{OrgID: other.ID, Role: domain.OrgRoleAdmin}
	old := r.token(id, domain.OrgMembershipClaim{OrgID: r.org, Role: domain.OrgRoleMember}, elsewhere)
	var u domain.User
	r.db.First(&u, "id = ?", id)
	invite := func(space string) {
		code, body := r.call("POST", "/api/v1/organizations/"+r.org+"/clients", r.admin,
			`{"name":"Max","email":"`+u.Email+`","spaceIds":["`+space+`"]}`)
		if code != http.StatusCreated && code != http.StatusOK {
			t.Fatalf("invite → %d %s", code, body)
		}
	}
	invite(r.spaceA)

	if code, body := r.call("GET", "/api/v1/tasks/"+r.internal, old, ""); code != http.StatusUnauthorized || !strings.Contains(body, "expired-token") {
		t.Errorf("stale session → %d %s", code, body)
	}
	if code, body := r.call("GET", "/api/v1/organizations/", r.token(id, elsewhere), ""); code != http.StatusOK {
		t.Errorf("renewed session → %d %s", code, body)
	}
	notes := service.NewNotificationService(repository.NewNotificationRepository(r.db))
	notes.Notify(domain.Aviso{UserID: id, OrgID: r.org, Kind: "mention", Body: "secret"})
	notes.Notify(domain.Aviso{UserID: id, OrgID: other.ID, Kind: "mention", Body: "mine"})
	var orgs []string
	r.db.Model(&domain.Notification{}).Where("user_id = ?", id).Pluck("org_id", &orgs)
	if len(orgs) != 1 || orgs[0] != other.ID {
		t.Errorf("notifications went to %v", orgs)
	}

	// Invitar otra vez suma espacios, no los cambia.
	invite(r.spaceB)
	_, body := r.call("GET", "/api/v1/client/spaces", r.token(id, elsewhere), "")
	if !strings.Contains(body, r.spaceA) || !strings.Contains(body, r.spaceB) {
		t.Errorf("inviting again dropped a space: %s", body)
	}
}
