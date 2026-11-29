package service

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// La carga de hilos desde una fecha y el barrido de Docs & Files
// (command-and-control-581), contra el Basecamp de mentira de
// basecamp_test.go.

// countingPacer: el ritmo de las pruebas. No espera de verdad: apunta cada
// Wait y lo que se le pide dormir.
type countingPacer struct {
	mu     sync.Mutex
	waits  int
	sleeps []time.Duration
}

func (p *countingPacer) Wait(context.Context) error {
	p.mu.Lock()
	p.waits++
	p.mu.Unlock()
	return nil
}

func (p *countingPacer) Sleep(_ context.Context, d time.Duration) error {
	p.mu.Lock()
	p.sleeps = append(p.sleeps, d)
	p.mu.Unlock()
	return nil
}

var (
	// bcJavier: de otra empresa y sin marcar cliente, como la gente de TCG en
	// su propia cuenta de Basecamp.
	bcJavier = domain.BasecampPersonWire{ID: 500, Name: "Javier", EmailAddress: "javier@xtc.com",
		Company: &domain.BasecampCompany{ID: 3, Name: "XTC"}}
	// bcDwit: la cuenta genérica del equipo, de la empresa del equipo y sin
	// casar con nadie.
	bcDwit = domain.BasecampPersonWire{ID: 600, Name: "Dwit", EmailAddress: "hola@dwit.mx",
		Company: &domain.BasecampCompany{ID: 1, Name: "DWIT"}}
	// bcStranger: sin empresa: no se sabe de qué lado está.
	bcStranger = domain.BasecampPersonWire{ID: 700, Name: "Quién", EmailAddress: "quien@x.com"}
	// bcPartner: de la empresa del cliente, sin marcar cliente.
	bcPartner = domain.BasecampPersonWire{ID: 800, Name: "Socia", EmailAddress: "socia@proteus.com",
		Company: &domain.BasecampCompany{ID: 2, Name: "Proteus"}}
)

// bcPeopleWithCompanies: la gente del proyecto con su empresa.
const bcPeopleWithCompanies = `[
	{"id":101,"name":"Ana Bc","email_address":"ana@dwit.mx","attachable_sgid":"sgid-ana","company":{"id":1,"name":"DWIT"}},
	{"id":102,"name":"Bob Bc","email_address":"bob@dwit.mx","attachable_sgid":"sgid-bob","company":{"id":1,"name":"DWIT"}},
	{"id":200,"name":"Cliente","email_address":"cliente@proteus.com","client":true,"company":{"id":2,"name":"Proteus"}},
	{"id":500,"name":"Javier","email_address":"javier@xtc.com","company":{"id":3,"name":"XTC"}},
	{"id":600,"name":"Dwit","email_address":"hola@dwit.mx","company":{"id":1,"name":"DWIT"}}]`

func bcURL(kind string, id int64) string {
	return fmt.Sprintf("https://3.basecamp.com/%d/buckets/%d/%s/%d", bcAccount, bcProject, kind, id)
}

func bcItem(typ string, id int64, at string, who domain.BasecampPersonWire, title, content string, parent map[string]any) map[string]any {
	m := map[string]any{"id": id, "type": typ, "created_at": at, "title": title, "content": content,
		"app_url": bcURL("recordings", id), "creator": who,
		"bucket": map[string]any{"id": bcProject, "name": "Proteus", "type": "Project"}}
	if parent != nil {
		m["parent"] = parent
	}
	return m
}

const (
	bcMessage  = int64(7100)
	bcDocument = int64(7200)
	bcUpload   = int64(7300)
	bcUpload2  = int64(7400)
)

// seedHistory: lo que hay en Basecamp desde antes de conectar, del más nuevo
// al más viejo, como lo da la API:
//   - un mensaje del cliente (3-nov) que Ana contestó (4-nov): no espera;
//   - dos comentarios del cliente en el to-do (4 y 5-nov): espera desde el 4;
//   - un documento de Javier (6-nov): espera;
//   - un fichero de Ana (7-nov): no espera;
//   - un fichero de la cuenta «Dwit» (8-nov): espera, del equipo sin casar;
//   - un comentario viejo (20-oct), de antes de la fecha.
func seedHistory(f *bcFixture) {
	msg := map[string]any{"id": bcMessage, "title": "Arranque", "type": "Message", "app_url": bcURL("messages", bcMessage)}
	todo := map[string]any{"id": bcTodo, "title": "Arreglar el login", "type": "Todo", "app_url": bcURL("todos", bcTodo)}
	// El to-do sigue abierto: la carga se lo pregunta a la API.
	f.setTodo(bcTodo, "Arreglar el login", "")
	f.fake.mu.Lock()
	defer f.fake.mu.Unlock()
	f.fake.peopleJSON = bcPeopleWithCompanies
	// Un mensaje de otro proyecto colado en la lista de éste: no cuenta.
	foreign := bcItem("Message", bcMessage+1, "2026-11-03T11:00:00Z", bcClient, "Otro proyecto", "<div>No es de aquí</div>", nil)
	foreign["bucket"] = map[string]any{"id": bcProject + 1, "name": "Otro", "type": "Project"}
	f.fake.listed["Message"] = []map[string]any{
		foreign,
		bcItem("Message", bcMessage, "2026-11-03T10:00:00Z", bcClient, "Arranque", "<div>¿Empezamos?</div>", nil),
	}
	f.fake.listed["Comment"] = []map[string]any{
		bcItem("Comment", 8105, "2026-11-05T10:00:00Z", bcClient, "Re: Arreglar el login", "<div>¿Y el login?</div>", todo),
		bcItem("Comment", 8103, "2026-11-04T12:00:00Z", bcClient, "Re: Arreglar el login", "<div>¿Hay noticias?</div>", todo),
		bcItem("Comment", 8104, "2026-11-04T10:00:00Z", bcAna, "Re: Arranque", "<div>Sí</div>", msg),
		bcItem("Comment", 8101, "2026-10-20T10:00:00Z", bcClient, "Re: Arranque", "<div>viejo</div>", msg),
		bcItem("Comment", 8100, "2026-10-19T10:00:00Z", bcClient, "Re: Arranque", "<div>más viejo</div>", msg),
	}
	f.fake.listed["Document"] = []map[string]any{
		bcItem("Document", bcDocument, "2026-11-06T10:00:00Z", bcJavier, "Sistema de hubs", "<div>Va el documento</div>", nil),
	}
	f.fake.listed["Upload"] = []map[string]any{
		bcItem("Upload", bcUpload2, "2026-11-08T10:00:00Z", bcDwit, "plano.pdf", "", nil),
		bcItem("Upload", bcUpload, "2026-11-07T10:00:00Z", bcAna, "logo.png", "", nil),
	}
}

func (f *bcFixture) backfill(t *testing.T, apply bool) *domain.BasecampBackfillReport {
	t.Helper()
	opts := backfillOptions{apply: apply, syncPeople: apply, types: domain.BasecampBackfillTypes}
	rep, err := f.svc.Backfill(context.Background(), "org-1", time.Date(2026, 11, 1, 0, 0, 0, 0, time.UTC), opts)
	if err != nil {
		t.Fatalf("backfill (apply=%v): %v", apply, err)
	}
	return rep
}

func (f *bcFixture) count(t *testing.T, model any) int64 {
	t.Helper()
	var n int64
	if err := f.db.Model(model).Count(&n).Error; err != nil {
		t.Fatal(err)
	}
	return n
}

func awaitingIDs(list []domain.BasecampAwaiting) []int64 {
	out := []int64{}
	for _, a := range list {
		out = append(out, a.RecordingID)
	}
	return out
}

// El ensayo cuenta lo que haría la carga sin escribir nada; aplicada hace
// exactamente eso; y volver a aplicarla no cambia nada.
//
// Roturas que atrapa: que el ensayo escriba hilos o personas; contar en el
// ensayo otra cosa que lo que hace la carga; aplicar del más nuevo al más
// viejo (el to-do esperaría desde el último comentario del cliente, no desde
// el primero); leer lo de antes de la fecha; que una segunda carga duplique o
// mueva algo, o que su ensayo cuente como nuevos los que ya esperaban; contar
// lo de otro proyecto que la API cuele en la lista; que la carga avise a
// alguien (aviso o diario) o cree tareas, comentarios o pedidos: una carga
// inicial de ochenta hilos serían ochenta avisos.
func TestABackfillDryRunCountsWhatTheRealOneDoes(t *testing.T) {
	f := newBasecampFixture(t)
	f.svc.WithPacer(&countingPacer{})
	f.withJournal(t)
	seedHistory(f)
	people := f.count(t, &domain.BasecampPerson{})
	quiet := func() string {
		f.inbox.mu.Lock()
		notices := len(f.inbox.list)
		f.inbox.mu.Unlock()
		return fmt.Sprint(notices, f.count(t, &domain.UserEvent{}), f.count(t, &domain.Item{}),
			f.count(t, &domain.ItemComment{}), f.count(t, &domain.Request{}))
	}
	silent := quiet()

	dry := f.backfill(t, false)
	if n := f.count(t, &domain.BasecampThread{}); n != 0 {
		t.Fatalf("a dry run wrote %d threads", n)
	}
	if n := f.count(t, &domain.BasecampPerson{}); n != people {
		t.Fatalf("a dry run wrote people: %d → %d", people, n)
	}
	want := map[string]int{"Message": 1, "Comment": 3, "Document": 1, "Upload": 2}
	if fmt.Sprint(dry.Read) != fmt.Sprint(want) || dry.Threads != 5 || dry.NewThreads != 5 ||
		dry.AwaitingBefore != 0 || dry.AwaitingAfter != 3 || dry.NowAwaiting != 3 || dry.Projects != 1 || len(dry.Errors) != 0 {
		t.Fatalf("dry run report: %+v", dry)
	}

	real := f.backfill(t, true)
	if real.Threads != dry.Threads || real.NewThreads != dry.NewThreads || real.AwaitingAfter != dry.AwaitingAfter ||
		real.NowAwaiting != dry.NowAwaiting || fmt.Sprint(real.Read) != fmt.Sprint(dry.Read) {
		t.Fatalf("the real run did not do what the dry run said:\n dry  %+v\n real %+v", dry, real)
	}
	if got := awaitingIDs(f.awaiting(t)); fmt.Sprint(got) != fmt.Sprint([]int64{bcTodo, bcDocument, bcUpload2}) {
		t.Fatalf("awaiting after the backfill: %v", got)
	}
	if got := quiet(); got != silent {
		t.Fatalf("the backfill told someone or made something (notices, events, items, comments, requests): %s → %s", silent, got)
	}
	if th := f.thread(t, bcMessage); th.AwaitingReply || th.LastTeamReplyByID != "u-ana" {
		t.Fatalf("the message Ana answered is %+v", th)
	}
	if th := f.thread(t, bcTodo); th.AwaitingSince == nil || !th.AwaitingSince.Equal(time.Date(2026, 11, 4, 12, 0, 0, 0, time.UTC)) {
		t.Fatalf("the to-do should await since the client's first comment: %+v", th.AwaitingSince)
	}

	dryAgain := f.backfill(t, false)
	if dryAgain.NowAwaiting != 0 || dryAgain.AwaitingBefore != 3 || dryAgain.AwaitingAfter != 3 || dryAgain.NewThreads != 0 {
		t.Fatalf("a dry run over what is already loaded: %+v", dryAgain)
	}
	again := f.backfill(t, true)
	if again.NewThreads != 0 || again.NowAwaiting != 0 || again.AwaitingBefore != 3 || again.AwaitingAfter != 3 {
		t.Fatalf("a second run changed something: %+v", again)
	}
	if n := f.count(t, &domain.BasecampThread{}); n != 5 {
		t.Fatalf("after two runs there are %d threads", n)
	}
	if got := quiet(); got != silent {
		t.Fatalf("the second backfill told someone or made something: %s → %s", silent, got)
	}
}

// El `Link` de la página siguiente sólo se sigue si es de la API de
// Basecamp: cada petición lleva el token de la org, y un `Link` a otro host
// se lo daría a ese host.
//
// Rotura que atrapa: seguir el `Link` sin mirar a qué host apunta.
func TestABackfillDoesNotFollowALinkToAnotherHost(t *testing.T) {
	var mu sync.Mutex
	hits := 0
	other := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		hits++
		mu.Unlock()
		fmt.Fprint(w, `[]`)
	}))
	defer other.Close()

	f := newBasecampFixture(t)
	f.svc.WithPacer(&countingPacer{})
	seedHistory(f)
	f.fake.mu.Lock()
	f.fake.listNextBase = other.URL
	f.fake.mu.Unlock()

	rep := f.backfill(t, false)
	mu.Lock()
	defer mu.Unlock()
	if hits != 0 {
		t.Fatalf("the backfill followed a Link to another host %d times, with the org's token", hits)
	}
	// Sin la segunda página: el comentario del 4-nov (8103) y los de antes no
	// se leen.
	if rep.Read["Comment"] != 2 {
		t.Fatalf("report: %+v", rep)
	}
}

// La lista se lee página a página y se para al pasar de la fecha, al ritmo
// del pacer, y un 429 se espera lo que pide y se reintenta.
//
// Roturas que atrapa: seguir leyendo páginas de antes de la fecha; llamar
// sin pasar por el pacer; rendirse (o no esperar) ante un 429.
func TestABackfillPagesUntilTheDateAndWaitsOutA429(t *testing.T) {
	f := newBasecampFixture(t)
	p := &countingPacer{}
	f.svc.WithPacer(p)
	seedHistory(f)
	f.fake.mu.Lock()
	f.fake.listTooMany = 1
	// Y un 429 también en la pregunta por el to-do: son dos llamadas, y las dos
	// cuentan.
	f.fake.recordingTooMany = 1
	f.fake.mu.Unlock()

	rep := f.backfill(t, false)
	if rep.Read["Comment"] != 3 || len(rep.Errors) != 0 {
		t.Fatalf("report: %+v", rep)
	}
	f.fake.mu.Lock()
	calls := append([]url.Values(nil), f.fake.listCalls...)
	f.fake.mu.Unlock()
	comments := 0
	for _, q := range calls {
		if q.Get("type") == "Comment" {
			comments++
			if q.Get("page") == "3" {
				t.Fatalf("read page 3 of comments, all of it older than the date")
			}
		}
	}
	// La primera llamada fue el 429 (de Message); los comentarios, dos páginas.
	if comments != 2 {
		t.Fatalf("comment pages read: %d (%v)", comments, calls)
	}
	// Más dos: la pregunta de si el to-do que queda esperando está hecho, y su
	// reintento tras el 429.
	if p.waits != len(calls)+2 || p.waits != rep.Requests {
		t.Fatalf("pacer waits %d, calls %d, reported %d", p.waits, len(calls), rep.Requests)
	}
	if len(p.sleeps) != 2 || p.sleeps[0] != 2*time.Second || p.sleeps[1] != 2*time.Second {
		t.Fatalf("after two 429s it slept %v", p.sleeps)
	}
}

// El barrido de Docs & Files sólo lee documentos y ficheros, los mete como
// hilos esperando acuse, y no duplica ni pisa lo que llegó por webhook.
//
// Roturas que atrapa: barrer otros tipos; no dejar el documento de fuera
// esperando; que un fichero ya contestado por el equipo (por webhook)
// vuelva a esperar; dos hilos para un mismo recording.
func TestTheSweepBringsNewDocsAndFilesWithoutDuplicatingWebhooks(t *testing.T) {
	f := newBasecampFixture(t)
	f.svc.WithPacer(&countingPacer{})
	f.now = time.Date(2026, 11, 8, 11, 0, 0, 0, time.UTC)
	seedHistory(f)
	// El equipo ya contestó en el fichero de «Dwit» por webhook, después de
	// subirse.
	reply := commentAt(9500, 9501, bcAna, "<div>Recibido</div>", "2026-11-08T10:30:00Z")
	reply = []byte(strings.NewReplacer(fmt.Sprintf(`"id":%d`, bcTodo), fmt.Sprintf(`"id":%d`, bcUpload2),
		`"type":"Todo"`, `"type":"Upload"`).Replace(string(reply)))
	f.deliver(t, reply)

	f.svc.SweepFiles(context.Background())

	f.fake.mu.Lock()
	for _, q := range f.fake.listCalls {
		if typ := q.Get("type"); typ != "Document" && typ != "Upload" {
			f.fake.mu.Unlock()
			t.Fatalf("the sweep read %q", typ)
		}
	}
	f.fake.mu.Unlock()
	// La ventana es de tres horas: el documento del 6-nov no entra; sí los
	// ficheros del 8.
	if got := awaitingIDs(f.awaiting(t)); len(got) != 0 {
		t.Fatalf("awaiting after the sweep: %v", got)
	}
	var n int64
	f.db.Model(&domain.BasecampThread{}).Where("recording_id = ?", bcUpload2).Count(&n)
	if n != 1 {
		t.Fatalf("threads for the upload: %d", n)
	}

	// Un documento nuevo de Javier, dentro de la ventana: entra esperando.
	f.fake.mu.Lock()
	f.fake.listed["Document"] = append([]map[string]any{
		bcItem("Document", bcDocument+1, "2026-11-08T10:45:00Z", bcJavier, "Hubs v2", "<div>Otra versión</div>", nil),
	}, f.fake.listed["Document"]...)
	f.fake.mu.Unlock()
	f.svc.SweepFiles(context.Background())
	if got := awaitingIDs(f.awaiting(t)); fmt.Sprint(got) != fmt.Sprint([]int64{bcDocument + 1}) {
		t.Fatalf("awaiting after a new document: %v", got)
	}
}

// La lista dice de qué lado está quien escribió lo último: de fuera (un
// cliente, otra empresa), del equipo sin casar (la empresa de los casados) o
// sin saberlo (sin empresa).
//
// Roturas que atrapa: tomar a alguien de otra empresa (Javier) por «falta
// casar»; tomar a la cuenta del equipo sin casar («Dwit») por de fuera; dar
// por sabido el lado de alguien sin empresa; que un cliente casado haga de su
// empresa la del equipo.
func TestAwaitingSaysWhetherTheLastWordIsFromOutsideOrTheTeam(t *testing.T) {
	f := newBasecampFixture(t)
	f.svc.WithPacer(&countingPacer{})
	seedHistory(f)
	f.fake.mu.Lock()
	f.fake.listed["Upload"] = append(f.fake.listed["Upload"],
		bcItem("Upload", bcUpload+50, "2026-11-02T10:00:00Z", bcStranger, "x.txt", "", nil))
	f.fake.listed["Document"] = append(f.fake.listed["Document"],
		bcItem("Document", bcDocument+50, "2026-11-02T09:00:00Z", bcPartner, "Contrato", "<div>Firmado</div>", nil))
	f.fake.mu.Unlock()
	// El cliente tiene cuenta en cac: casado, sigue siendo de fuera, y su
	// empresa no pasa a ser la del equipo.
	if _, err := f.svc.MatchPerson("org-1", bcClient.ID, "u-carla"); err != nil {
		t.Fatal(err)
	}
	f.backfill(t, true)

	side := map[int64][2]bool{}
	for _, a := range f.awaiting(t) {
		side[a.RecordingID] = [2]bool{a.LastExternal.External, a.LastExternal.Team}
	}
	want := map[int64][2]bool{
		bcTodo:          {true, false},  // el cliente
		bcDocument:      {true, false},  // Javier, de otra empresa
		bcUpload2:       {false, true},  // «Dwit», del equipo sin casar
		bcUpload + 50:   {false, false}, // sin empresa
		bcDocument + 50: {true, false},  // de la empresa del cliente, sin marcar cliente
	}
	if fmt.Sprint(side) != fmt.Sprint(want) {
		t.Fatalf("sides (external, team): %v, want %v", side, want)
	}

	// Una mención o un asignado llega sin empresa: la que ya se sabía de
	// Javier se queda, y sigue siendo de fuera.
	if _, err := f.svc.repo.UpsertPerson("org-1", domain.BasecampPersonWire{ID: bcJavier.ID, Name: bcJavier.Name}); err != nil {
		t.Fatal(err)
	}
	// Basecamp marca a la cuenta «Dwit» como cliente después de que subiera
	// su fichero: lo que se sabe hoy de la persona manda sobre lo que se
	// apuntó al escribir.
	marked := bcDwit
	marked.Client = true
	if _, err := f.svc.repo.UpsertPerson("org-1", marked); err != nil {
		t.Fatal(err)
	}
	side = map[int64][2]bool{}
	for _, a := range f.awaiting(t) {
		side[a.RecordingID] = [2]bool{a.LastExternal.External, a.LastExternal.Team}
	}
	if got := side[bcDocument]; got != [2]bool{true, false} {
		t.Fatalf("Javier after a mention without his company: (external, team) %v", got)
	}
	if got := side[bcUpload2]; got != [2]bool{true, false} {
		t.Fatalf("«Dwit» once Basecamp marks it a client: (external, team) %v", got)
	}
}

// Lanzar una carga: la fecha se valida, sólo una a la vez por org, y al
// acabar queda su informe.
//
// Roturas que atrapa: aceptar una fecha futura o de hace más de 120 días;
// lanzar dos a la vez; no guardar cómo acabó.
func TestStartingABackfillValidatesAndRunsOneAtATime(t *testing.T) {
	f := newBasecampFixture(t)
	f.svc.WithPacer(&countingPacer{})
	seedHistory(f)
	for _, bad := range []string{"2026-12-01", "2026-07-01", "ayer", ""} {
		if _, err := f.svc.StartBackfill("org-1", "u-ana", bad, false); !errors.Is(err, domain.ErrBasecampBackfillSince) {
			t.Fatalf("since %q: %v", bad, err)
		}
	}
	var pending func()
	f.svc.WithSpawn(func(run func()) { pending = run })
	run, err := f.svc.StartBackfill("org-1", "u-ana", "2026-11-01", false)
	if err != nil || run.Status != domain.BasecampBackfillRunning {
		t.Fatalf("start: %+v %v", run, err)
	}
	if _, err := f.svc.StartBackfill("org-1", "u-ana", "2026-11-01", true); !errors.Is(err, domain.ErrBasecampBackfillRunning) {
		t.Fatalf("a second backfill while one runs: %v", err)
	}
	pending()
	got, err := f.svc.BackfillRun("org-1", run.ID)
	if err != nil || got.Status != domain.BasecampBackfillDone || got.Report == nil || got.Report.NowAwaiting != 3 || got.Report.Apply {
		t.Fatalf("after running: %+v %v", got, err)
	}
	if _, err := f.svc.StartBackfill("org-1", "u-ana", "2026-11-01", true); err != nil {
		t.Fatalf("once it ended another one can start: %v", err)
	}
}

// closedTodo: cómo contesta la API por un to-do completado o archivado.
func (f *bcFixture) closedTodo(id int64, completed bool, status string) {
	body, _ := json.Marshal(map[string]any{"id": id, "type": "Todo", "title": "Hecho", "app_url": todoURL(id),
		"completed": completed, "status": status, "assignees": []any{},
		"bucket": map[string]any{"id": bcProject, "name": "Proteus", "type": "Project"}})
	f.fake.mu.Lock()
	f.fake.recordings[fmt.Sprintf("todos/%d", id)] = string(body)
	f.fake.mu.Unlock()
}

// Un to-do completado, archivado o que ya no existe no espera respuesta,
// aunque lo último sea de fuera: es lo que separaba la carga (218 hilos en
// el ensayo de Dwit México) del recuento a mano (81), y noventa de la
// diferencia eran to-dos completados. Reabrirlo lo devuelve a la lista, y
// el informe lista los hilos que quedan esperando, con quién habló último.
//
// Roturas que atrapa: no mirar `completed`; no mirar `status` (archivado);
// tomar un 404 por abierto; preguntar por un documento como si fuera un
// to-do; que «por contestar» o su cuenta no miren el cierre; que el webhook
// de completar o reabrir no lo mueva; que una reapertura vieja que llega
// tarde reabra lo que se completó después; que el informe no traiga la
// lista o no diga el lado de quien habló último.
func TestAClosedTodoDoesNotAwaitAReply(t *testing.T) {
	f := newBasecampFixture(t)
	f.svc.WithPacer(&countingPacer{})
	seedHistory(f)
	const (
		archived = bcTodo + 10
		gone     = bcTodo + 20
	)
	f.closedTodo(bcTodo, true, "active")
	f.closedTodo(archived, false, "archived")
	ref := func(id int64) map[string]any {
		return map[string]any{"id": id, "title": fmt.Sprintf("To-do %d", id), "type": "Todo", "app_url": bcURL("todos", id)}
	}
	f.fake.mu.Lock()
	f.fake.listed["Comment"] = append([]map[string]any{
		bcItem("Comment", 8201, "2026-11-09T10:00:00Z", bcClient, "Re", "<div>¿Y esto?</div>", ref(archived)),
		bcItem("Comment", 8202, "2026-11-09T09:00:00Z", bcClient, "Re", "<div>¿Y aquello?</div>", ref(gone)),
	}, f.fake.listed["Comment"]...)
	f.fake.mu.Unlock()

	dry := f.backfill(t, false)
	if dry.Closed != 3 || dry.AwaitingAfter != 2 || dry.NowAwaiting != 2 || len(dry.Errors) != 0 {
		t.Fatalf("dry run: closed %d, awaiting %d → %d (now %d), errors %v", dry.Closed, dry.AwaitingBefore,
			dry.AwaitingAfter, dry.NowAwaiting, dry.Errors)
	}
	type row struct {
		ID        int64
		Type, Who string
		Ext, Team bool
	}
	var got []row
	for _, a := range dry.Awaiting {
		got = append(got, row{a.RecordingID, a.Type, a.LastName, a.External, a.Team})
		if a.Title == "" || a.AppURL == "" || a.ProjectName != "Proteus" || a.LastAt == nil || a.AwaitingSince == nil {
			t.Fatalf("a row of the report says too little: %+v", a)
		}
	}
	want := []row{{bcDocument, "Document", "Javier", false, false}, {bcUpload2, "Upload", "Dwit", false, false}}
	if fmt.Sprint(got) != fmt.Sprint(want) {
		t.Fatalf("the dry run lists %v, want %v", got, want)
	}

	real := f.backfill(t, true)
	if real.Closed != 3 || real.AwaitingAfter != 2 {
		t.Fatalf("real run: %+v", real)
	}
	// Con la gente sincronizada, el informe ya dice de qué lado es cada uno.
	sides := map[int64][2]bool{}
	for _, a := range real.Awaiting {
		sides[a.RecordingID] = [2]bool{a.External, a.Team}
	}
	if fmt.Sprint(sides) != fmt.Sprint(map[int64][2]bool{bcDocument: {true, false}, bcUpload2: {false, true}}) {
		t.Fatalf("sides in the report (external, team): %v", sides)
	}
	if got := awaitingIDs(f.awaiting(t)); fmt.Sprint(got) != fmt.Sprint([]int64{bcDocument, bcUpload2}) {
		t.Fatalf("awaiting after the backfill: %v", got)
	}

	// Lo reabren: vuelve a esperar, desde el comentario del cliente. Una
	// completada de antes que llega tarde no lo cierra; una nueva, sí.
	reopen := []byte(strings.Replace(string(todoCompleted(90, "2099-01-01T10:00:00Z")), `"todo_completed"`, `"todo_uncompleted"`, 1))
	f.deliver(t, reopen)
	if got := awaitingIDs(f.awaiting(t)); fmt.Sprint(got) != fmt.Sprint([]int64{bcTodo, bcDocument, bcUpload2}) {
		t.Fatalf("awaiting after reopening the to-do: %v", got)
	}
	f.deliver(t, todoCompleted(91, "2098-01-01T10:00:00Z"))
	if got := awaitingIDs(f.awaiting(t)); len(got) != 3 {
		t.Fatalf("an older completion that arrived late closed the reopened to-do: %v", got)
	}
	f.deliver(t, todoCompleted(92, "2099-01-02T10:00:00Z"))
	if got := awaitingIDs(f.awaiting(t)); fmt.Sprint(got) != fmt.Sprint([]int64{bcDocument, bcUpload2}) {
		t.Fatalf("awaiting after completing it again: %v", got)
	}
}

// Un hilo que la base tiene cerrado (completado por webhook, o archivado en
// una carga anterior) vuelve a esperar si la API dice que el to-do está
// activo y sin completar: es el único camino que devuelve a la lista un
// to-do restaurado de la papelera o desarchivado (no hay webhook para eso), y
// el que arregla un `todo_uncompleted` perdido. En el ensayo y en la real.
//
// Roturas que atrapa: que la carga sólo cierre y nunca reabra
// (`closed && !t.Closed`); que el ensayo no cuente lo que reabriría la real.
func TestABackfillReopensAThreadTheDatabaseHasClosed(t *testing.T) {
	f := newBasecampFixture(t)
	f.svc.WithPacer(&countingPacer{})
	seedHistory(f)
	f.backfill(t, true)
	if !f.thread(t, bcTodo).AwaitingReply {
		t.Fatal("the to-do did not start out awaiting")
	}

	check := func(step string) {
		t.Helper()
		if th := f.thread(t, bcTodo); !th.Closed {
			t.Fatalf("%s: the database does not have the to-do closed: %+v", step, th)
		}
		if got := awaitingIDs(f.awaiting(t)); fmt.Sprint(got) != fmt.Sprint([]int64{bcDocument, bcUpload2}) {
			t.Fatalf("%s: awaiting before the backfill: %v", step, got)
		}
		dry := f.backfill(t, false)
		if dry.NowAwaiting != 1 || dry.AwaitingAfter != 3 {
			t.Fatalf("%s: the dry run does not reopen it: now %d, awaiting %d → %d", step, dry.NowAwaiting,
				dry.AwaitingBefore, dry.AwaitingAfter)
		}
		if th := f.thread(t, bcTodo); !th.Closed {
			t.Fatalf("%s: the dry run wrote the reopening", step)
		}
		real := f.backfill(t, true)
		if real.AwaitingAfter != 3 {
			t.Fatalf("%s: the real run: %+v", step, real)
		}
		if got := awaitingIDs(f.awaiting(t)); fmt.Sprint(got) != fmt.Sprint([]int64{bcTodo, bcDocument, bcUpload2}) {
			t.Fatalf("%s: awaiting after the real backfill: %v", step, got)
		}
		if th := f.thread(t, bcTodo); th.Closed {
			t.Fatalf("%s: still closed in the database after the real backfill", step)
		}
	}

	// Cerrado por webhook; la API lo dice abierto (se perdió el reabierto).
	f.deliver(t, todoCompleted(90, "2026-11-10T10:00:00Z"))
	check("completed by webhook")

	// Archivado en una carga anterior; luego lo desarchivan.
	f.closedTodo(bcTodo, false, "archived")
	f.backfill(t, true)
	f.setTodo(bcTodo, "Arreglar el login", "")
	check("archived in an earlier backfill")
}

// El evento `basecamp:event` de un to-do completado dice, en `thread`, que ya
// no espera respuesta aunque lo último que se dijo sea del cliente: es lo que
// lee la sesión que escucha.
//
// Roturas que atrapa: que el evento mire `AwaitingReply` y no el cierre
// (`Waiting()`), y diga `awaitingReply: true` de un hilo cerrado.
func TestTheEventOfACompletedTodoSaysItIsNotAwaiting(t *testing.T) {
	f := newBasecampFixture(t)
	j := f.withJournal(t)
	f.linkTodo(t)
	f.deliver(t, commentAt(9001, 8001, bcClient, "<div>¿Ya quedó?</div>", "2026-11-10T09:00:00Z"))
	evs := bcEvents(t, j, "u-bob")
	if len(evs) != 1 || eventData(t, evs[0])["thread"].(map[string]any)["awaitingReply"] != true {
		t.Fatalf("the client's comment did not leave the thread awaiting in its event: %+v", evs)
	}

	f.deliver(t, todoCompleted(90, "2026-11-10T10:00:00Z"))
	evs = bcEvents(t, j, "u-bob")
	if len(evs) != 2 {
		t.Fatalf("events after completing the to-do: %d", len(evs))
	}
	if got := eventData(t, evs[1])["thread"].(map[string]any)["awaitingReply"]; got != false {
		t.Fatalf("the event of a completed to-do says awaitingReply %v", got)
	}
}

// Un hilo cuyo último es de una persona marcada «no espera respuesta» no
// cuenta como esperando: ni por webhook, ni en la carga (ensayo y real), ni
// en la lista. Marcarla saca de la lista lo que ya esperaba por algo suyo, y
// quitarla vuelve a contarlo con lo siguiente que diga.
//
// Roturas que atrapa: que Apply no mire la marca; que el webhook no la
// pase; que la carga (real o el ensayo, que lee la persona sin escribirla)
// no la pase; que marcar no limpie lo que ya esperaba; que desmarcar no
// vuelva a contar.
func TestAThreadWhoseLastWordIsFromAMarkedPersonDoesNotAwait(t *testing.T) {
	sample := domain.BasecampPersonWire{ID: 400, Name: "Sample Person", EmailAddress: "sample@example.org",
		AttachableSGID: "sgid-sample"}
	const sampleDoc = int64(7700)

	// Por webhook.
	f := newBasecampFixture(t)
	f.deliver(t, commentAt(9001, 8001, sample, "<div>Aviso</div>", "2026-11-10T09:00:00Z"))
	if th := f.thread(t, bcTodo); !th.AwaitingReply {
		t.Fatalf("an unmarked outsider did not leave the thread awaiting: %+v", th)
	}
	if _, err := f.svc.SetNoReplyExpected("org-1", sample.ID, true); err != nil {
		t.Fatal(err)
	}
	if got := f.awaiting(t); len(got) != 0 {
		t.Fatalf("marking the person left what they said awaiting: %v", awaitingIDs(got))
	}
	f.deliver(t, commentAt(9002, 8002, sample, "<div>Otro</div>", "2026-11-10T10:00:00Z"))
	if got := f.awaiting(t); len(got) != 0 {
		t.Fatalf("a marked person's new comment made the thread await: %v", awaitingIDs(got))
	}
	f.deliver(t, commentAt(9003, 8003, bcClient, "<div>¿Y esto?</div>", "2026-11-10T11:00:00Z"))
	if got := awaitingIDs(f.awaiting(t)); fmt.Sprint(got) != fmt.Sprint([]int64{bcTodo}) {
		t.Fatalf("a client's comment after theirs: %v", got)
	}
	f.deliver(t, commentAt(9004, 8004, sample, "<div>Más</div>", "2026-11-10T12:00:00Z"))
	if got := awaitingIDs(f.awaiting(t)); fmt.Sprint(got) != fmt.Sprint([]int64{bcTodo}) {
		t.Fatalf("a marked person's comment turned off what the client left awaiting: %v", got)
	}
	if _, err := f.svc.SetNoReplyExpected("org-1", sample.ID, false); err != nil {
		t.Fatal(err)
	}
	f.deliver(t, commentAt(9005, 8005, sample, "<div>Y otro</div>", "2026-11-10T13:00:00Z"))
	if got := awaitingIDs(f.awaiting(t)); fmt.Sprint(got) != fmt.Sprint([]int64{bcTodo}) {
		t.Fatalf("after unmarking, their comment does not count again: %v", got)
	}
	if _, err := f.svc.SetNoReplyExpected("org-1", 99999, true); err == nil {
		t.Fatal("marking a person nobody knows did not fail")
	}

}

// Lo mismo por la carga (ensayo y real): la marca se lee de la persona.
//
// Roturas que atrapa: que la carga real o el ensayo (que lee la persona sin
// escribirla) no pasen la marca.
func TestABackfillDoesNotCountAMarkedPersonsThread(t *testing.T) {
	sample := domain.BasecampPersonWire{ID: 400, Name: "Sample Person", EmailAddress: "sample@example.org",
		AttachableSGID: "sgid-sample"}
	const sampleDoc = int64(7700)
	f := newBasecampFixture(t)
	f.svc.WithPacer(&countingPacer{})
	seedHistory(f)
	f.fake.mu.Lock()
	f.fake.listed["Document"] = append([]map[string]any{
		bcItem("Document", sampleDoc, "2026-11-09T10:00:00Z", sample, "Aviso", "<div>Va</div>", nil),
	}, f.fake.listed["Document"]...)
	f.fake.mu.Unlock()
	if rep := f.backfill(t, true); rep.AwaitingAfter != 4 {
		t.Fatalf("first load: %+v", rep)
	}
	if _, err := f.svc.SetNoReplyExpected("org-1", sample.ID, true); err != nil {
		t.Fatal(err)
	}
	for _, apply := range []bool{false, true} {
		rep := f.backfill(t, apply)
		if rep.AwaitingAfter != 3 || rep.NowAwaiting != 0 {
			t.Fatalf("apply=%v: a marked person's document awaits: %+v", apply, rep)
		}
		for _, a := range rep.Awaiting {
			if a.RecordingID == sampleDoc {
				t.Fatalf("apply=%v: the report lists the marked person's document", apply)
			}
		}
	}
	for _, id := range awaitingIDs(f.awaiting(t)) {
		if id == sampleDoc {
			t.Fatal("the list has the marked person's document")
		}
	}
}

// La marca es neutra: lo que dice una persona marcada no abre ni apaga un
// hilo. Si un cliente pregunta y luego comenta alguien marcado, el hilo sigue
// esperando por el cliente, que sigue siendo lo último de fuera.
//
// Rotura que atrapa: que la marca apague el hilo (en Apply, por webhook o
// por carga) o que pise lo último de fuera con la persona marcada.
func TestAMarkedPersonCommentingAfterAClientLeavesTheThreadAwaiting(t *testing.T) {
	sample := domain.BasecampPersonWire{ID: 400, Name: "Sample Person", EmailAddress: "sample@example.org",
		AttachableSGID: "sgid-sample"}
	assertClientStillLast := func(t *testing.T, how string, f *bcFixture) {
		t.Helper()
		found := false
		for _, a := range f.awaiting(t) {
			if a.RecordingID != bcTodo {
				continue
			}
			found = true
			if a.LastExternal.PersonID != bcClient.ID {
				t.Fatalf("%s: the last outsider is not the client: %+v", how, a.LastExternal)
			}
		}
		if !found {
			t.Fatalf("%s: a marked person's comment turned off the client's question", how)
		}
	}

	f := newBasecampFixture(t)
	f.deliver(t, commentAt(9000, 8000, sample, "<div>Hola</div>", "2026-11-10T08:00:00Z"))
	if _, err := f.svc.SetNoReplyExpected("org-1", sample.ID, true); err != nil {
		t.Fatal(err)
	}
	f.deliver(t, commentAt(9001, 8001, bcClient, "<div>¿Y el login?</div>", "2026-11-10T09:00:00Z"))
	f.deliver(t, commentAt(9003, 8003, sample, "<div>Otra nota</div>", "2026-11-10T11:00:00Z"))
	assertClientStillLast(t, "webhook", f)
}

// Lo mismo por la carga, ensayo y real.
func TestAMarkedPersonCommentingAfterAClientLeavesTheBackfilledThreadAwaiting(t *testing.T) {
	sample := domain.BasecampPersonWire{ID: 400, Name: "Sample Person", EmailAddress: "sample@example.org",
		AttachableSGID: "sgid-sample"}
	b := newBasecampFixture(t)
	b.svc.WithPacer(&countingPacer{})
	seedHistory(b)
	b.fake.mu.Lock()
	b.fake.peopleJSON = strings.Replace(bcPeopleWithCompanies, "[", `[{"id":400,"name":"Sample Person","email_address":"sample@example.org","attachable_sgid":"sgid-sample","company":{"id":3,"name":"XTC"}},`, 1)
	b.fake.mu.Unlock()
	b.backfill(t, true)
	if _, err := b.svc.SetNoReplyExpected("org-1", sample.ID, true); err != nil {
		t.Fatal(err)
	}
	todo := map[string]any{"id": bcTodo, "title": "Arreglar el login", "type": "Todo", "app_url": bcURL("todos", bcTodo)}
	b.fake.mu.Lock()
	b.fake.listed["Comment"] = append([]map[string]any{
		bcItem("Comment", 8106, "2026-11-06T10:00:00Z", sample, "Re: Arreglar el login", "<div>Nota</div>", todo),
	}, b.fake.listed["Comment"]...)
	b.fake.mu.Unlock()
	for _, apply := range []bool{false, true} {
		b.backfill(t, apply)
	}
	found := false
	for _, a := range b.awaiting(t) {
		if a.RecordingID == bcTodo {
			found = true
			if a.LastExternal.PersonID != bcClient.ID {
				t.Fatalf("backfill: the last outsider is not the client: %+v", a.LastExternal)
			}
		}
	}
	if !found {
		t.Fatal("backfill: a marked person's comment turned off the client's question")
	}
}

// El lado de la fila del ensayo sale de quien dijo lo último que cuenta: una
// persona marcada (neutra) de otra empresa, que comenta después de alguien
// sin empresa, no le presta su empresa a la fila.
//
// Rotura que atrapa: que la empresa se apunte también con la persona marcada
// (la fila saldría «de fuera» por la empresa de quien no cuenta).
func TestADryRunRowDoesNotTakeItsSideFromAMarkedPerson(t *testing.T) {
	marked := domain.BasecampPersonWire{ID: 400, Name: "Sample Person", EmailAddress: "sample@example.org",
		AttachableSGID: "sgid-sample", Company: &domain.BasecampCompany{ID: 3, Name: "XTC"}}
	const thread = bcMessage + 5
	f := newBasecampFixture(t)
	f.svc.WithPacer(&countingPacer{})
	seedHistory(f)
	if _, err := f.svc.repo.UpsertPerson("org-1", marked); err != nil {
		t.Fatal(err)
	}
	if _, err := f.svc.SetNoReplyExpected("org-1", marked.ID, true); err != nil {
		t.Fatal(err)
	}
	// Con alguien del equipo casado hay empresa del equipo, y sólo entonces
	// la empresa de una fila decide su lado.
	ana := bcAna
	ana.Company = &domain.BasecampCompany{ID: 1, Name: "DWIT"}
	if _, err := f.svc.repo.UpsertPerson("org-1", ana); err != nil {
		t.Fatal(err)
	}
	if _, err := f.svc.MatchPerson("org-1", bcAna.ID, "u-ana"); err != nil {
		t.Fatal(err)
	}
	msg := map[string]any{"id": thread, "title": "Aparte", "type": "Message", "app_url": bcURL("messages", thread)}
	f.fake.mu.Lock()
	f.fake.listed["Comment"] = append([]map[string]any{
		bcItem("Comment", 8201, "2026-11-06T12:00:00Z", marked, "Re: Aparte", "<div>Nota</div>", msg),
		bcItem("Comment", 8200, "2026-11-06T10:00:00Z", bcStranger, "Re: Aparte", "<div>¿Hola?</div>", msg),
	}, f.fake.listed["Comment"]...)
	f.fake.mu.Unlock()
	rep := f.backfill(t, false)
	found := false
	for _, a := range rep.Awaiting {
		if a.RecordingID != thread {
			continue
		}
		found = true
		if a.External || a.Team || a.LastName != bcStranger.Name {
			t.Fatalf("the row took its side from the marked person: %+v", a)
		}
	}
	if !found {
		t.Fatal("the stranger's thread is not in the dry run")
	}
}
