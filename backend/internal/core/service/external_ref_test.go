package service

import (
	"context"
	"strings"
	"testing"

	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// Encontrar a la primera lo que una tarea cita de fuera (command-and-control-595).
// Ids, cuentas y repos inventados.

const (
	citedTodoURL = "https://3.basecamp.com/1111111/buckets/2222222/todos/90000001"
	citedTodoID  = "90000001"
)

func refsDB(t *testing.T) (*gorm.DB, *SearchService, *repository.TaskRepository) {
	t.Helper()
	db, s := agentSearchDB(t)
	if err := db.AutoMigrate(&domain.GraphLink{}, &domain.SpaceKeyAlias{}, &domain.ItemAttachment{},
		&domain.TaskExternalKey{}, &domain.ExternalRef{}, &domain.BasecampLink{},
		&domain.ItemWatcher{}, &domain.DocPageVersion{}); err != nil {
		t.Fatal(err)
	}
	return db, s, repository.NewTaskRepository(db)
}

func createTask(t *testing.T, tasks *repository.TaskRepository, org, list, space, title, description string) string {
	t.Helper()
	it := &domain.Task{OrgID: org, ListID: list, Title: title, Description: description, Status: domain.ReportPending}
	if err := tasks.CreateTask(it, space); err != nil {
		t.Fatal(err)
	}
	return it.ID
}

func addComment(t *testing.T, tasks *repository.TaskRepository, task, body string) string {
	t.Helper()
	c := &domain.TaskComment{ItemID: task, Body: body}
	if err := tasks.CreateComment(c); err != nil {
		t.Fatal(err)
	}
	return c.ID
}

func refHitIDs(hits []domain.SearchHit) []string {
	out := []string{}
	for _, h := range hits {
		out = append(out, h.ID)
	}
	return out
}

// El criterio de la 595: buscar la URL entera de un to-do o su id suelto da
// las tareas que lo citan, primero la que lo cita en la descripción y después
// la que sólo lo nombra en un comentario, diciendo cuál es cuál. Y la que lo
// cita con el número suelto cuenta igual que la que pega la URL.
//
// Roturas que atrapa: no llamar a SyncExternalRefs desde syncText (nada se
// guarda y la URL no encuentra nada), invertir el orden por la parte que
// cita, no decir dónde casó, o enseñar un fragmento del comentario.
func TestSearchFindsATaskByTheBasecampURLItCites(t *testing.T) {
	_, s, tasks := refsDB(t)
	inThread := createTask(t, tasks, "org-1", "l-back", "sp-1", "Revisar el calendario", "Nada de fuera aquí.")
	addComment(t, tasks, inThread, "Esto viene del to-do "+citedTodoID+", ojo.")
	inDescription := createTask(t, tasks, "org-1", "l-back", "sp-1", "Sincronizar fechas", "**Basecamp:** "+citedTodoURL)
	createTask(t, tasks, "org-1", "l-back", "sp-1", "Otra cosa", "https://3.basecamp.com/1111111/buckets/2222222/todos/90000099")

	for _, q := range []string{citedTodoURL, citedTodoID, citedTodoURL + "#__recording_90000555"} {
		res, err := s.Search(q, "org-1", "u-1", 8)
		if err != nil {
			t.Fatal(err)
		}
		got := refHitIDs(res.Tasks)
		if len(got) != 2 || got[0] != inDescription || got[1] != inThread {
			t.Fatalf("%q: quiero [descripción %s, comentario %s], salió %v", q, inDescription, inThread, got)
		}
		if res.Tasks[0].MatchedIn != domain.MatchedDescription || res.Tasks[1].MatchedIn != domain.MatchedComment {
			t.Errorf("%q: no dice dónde casó: %q, %q", q, res.Tasks[0].MatchedIn, res.Tasks[1].MatchedIn)
		}
		if res.Tasks[1].Snippet != "" {
			t.Errorf("%q: el comentario no da fragmento fuera de su hilo: %q", q, res.Tasks[1].Snippet)
		}
	}
}

// Roturas que atrapa: borrar sólo las refs nuevas y no las viejas al editar,
// no volver a mirar el título, o dejar la ref de un comentario borrado.
func TestEditingTheTextDropsTheRefItNoLongerCites(t *testing.T) {
	_, s, tasks := refsDB(t)
	id := createTask(t, tasks, "org-1", "l-back", "sp-1", "Sincronizar fechas", "**Basecamp:** "+citedTodoURL)
	if err := tasks.UpdateTask(id, map[string]any{"description": "Ya no cita nada."}); err != nil {
		t.Fatal(err)
	}
	if res, _ := s.Search(citedTodoID, "org-1", "u-1", 8); has(res.Tasks, id) {
		t.Errorf("la descripción ya no cita el to-do y la tarea sigue saliendo: %+v", res.Tasks)
	}
	if err := tasks.UpdateTask(id, map[string]any{"title": "Lo del to-do " + citedTodoID}); err != nil {
		t.Fatal(err)
	}
	if res, _ := s.Search(citedTodoURL, "org-1", "u-1", 8); !has(res.Tasks, id) || res.Tasks[0].MatchedIn != domain.MatchedTitle {
		t.Errorf("el título nuevo cita el to-do y no sale por el título: %+v", res.Tasks)
	}
	c := addComment(t, tasks, id, "y además https://github.com/acme-labs/widget/pull/12")
	if res, _ := s.Search("https://github.com/acme-labs/widget/pull/12", "org-1", "u-1", 8); !has(res.Tasks, id) {
		t.Fatalf("la PR del comentario no se encuentra: %+v", res.Tasks)
	}
	if err := tasks.DeleteComment(c); err != nil {
		t.Fatal(err)
	}
	if res, _ := s.Search("https://github.com/acme-labs/widget/pull/12", "org-1", "u-1", 8); has(res.Tasks, id) {
		t.Errorf("el comentario se borró y su PR sigue encontrando la tarea: %+v", res.Tasks)
	}
}

// Roturas que atrapa: buscar en external_refs y leer las tareas sin la org de
// quien busca. Son dos vallas a propósito (la de `external_refs` y la de
// `items` al leer el detalle): quitar sólo una no deja pasar nada, y esta
// prueba sólo se queja si faltan las dos.
func TestARefCitedInAnotherOrgIsNotFound(t *testing.T) {
	_, s, tasks := refsDB(t)
	ajena := createTask(t, tasks, "org-2", "l-otro", "sp-2", "De otra org", citedTodoURL)
	for _, q := range []string{citedTodoURL, citedTodoID} {
		res, err := s.SearchOrgs(q, []string{"org-1"}, "u-1", 8)
		if err != nil {
			t.Fatal(err)
		}
		if has(res.Tasks, ajena) {
			t.Errorf("%q encuentra la tarea de otra org: %+v", q, res.Tasks)
		}
	}
}

// Varios ids en una consulta valen como «cualquiera», y una URL de un sitio
// que no conocemos sigue buscándose por el texto de siempre.
//
// Roturas que atrapa: tomar sólo la primera referencia, o tomar por
// referencia una URL de otro host (no encontraría lo que la nombra como
// texto).
func TestSeveralIDsAreAnyOfThemAndAnUnknownURLIsPlainText(t *testing.T) {
	_, s, tasks := refsDB(t)
	a := createTask(t, tasks, "org-1", "l-back", "sp-1", "Primera", citedTodoURL)
	b := createTask(t, tasks, "org-1", "l-back", "sp-1", "Segunda", "el to-do 90000002")
	res, err := s.Search(citedTodoID+" 90000002", "org-1", "u-1", 8)
	if err != nil {
		t.Fatal(err)
	}
	if !has(res.Tasks, a) || !has(res.Tasks, b) {
		t.Errorf("dos ids deberían dar las dos tareas: %+v", res.Tasks)
	}
	plain := createTask(t, tasks, "org-1", "l-back", "sp-1", "Página del proveedor", "Leer https://example.com/manual")
	if res, _ := s.Search("https://example.com/manual", "org-1", "u-1", 8); !has(res.Tasks, plain) {
		t.Errorf("una URL de otro sitio no se busca como texto: %+v", res.Tasks)
	}
}

// La búsqueda de texto de siempre también dice dónde casó, y el fragmento
// nunca sale de un comentario.
//
// Roturas que atrapa: quitar el matched_in de la consulta, o sacar el
// fragmento del hilo.
func TestATextHitSaysWhereItMatchedAndACommentGivesNoSnippet(t *testing.T) {
	_, s, tasks := refsDB(t)
	byTitle := createTask(t, tasks, "org-1", "l-back", "sp-1", "Zanahoria en el título", "")
	byBody := createTask(t, tasks, "org-1", "l-back", "sp-1", "Otra", "Hay una zanahoria en la descripción.")
	byThread := createTask(t, tasks, "org-1", "l-back", "sp-1", "Una más", "Nada.")
	addComment(t, tasks, byThread, "la zanahoria secreta del hilo interno")
	res, err := s.Search("zanahoria", "org-1", "u-1", 8)
	if err != nil {
		t.Fatal(err)
	}
	want := map[string]domain.SearchMatch{byTitle: domain.MatchedTitle, byBody: domain.MatchedDescription, byThread: domain.MatchedComment}
	if len(res.Tasks) != 3 {
		t.Fatalf("tres aciertos, salieron %+v", res.Tasks)
	}
	for _, h := range res.Tasks {
		if h.MatchedIn != want[h.ID] {
			t.Errorf("%s casó en %q, quiero %q", h.Title, h.MatchedIn, want[h.ID])
		}
		if h.ID == byThread && h.Snippet != "" {
			t.Errorf("el fragmento salió del comentario: %q", h.Snippet)
		}
	}
}

// El relleno se puede correr dos veces, y rehace lo que se escribió antes de
// que existiera la tabla.
//
// Roturas que atrapa: no marcar la versión (vuelve a recorrer todo en cada
// arranque: aquí, rehace la fila borrada a mano), o duplicar filas.
func TestTheBackfillCanRunTwice(t *testing.T) {
	db, s, tasks := refsDB(t)
	id := createTask(t, tasks, "org-1", "l-back", "sp-1", "Sincronizar fechas", citedTodoURL)
	addComment(t, tasks, id, "también "+citedTodoID)
	// Como si el texto fuera de antes de la tabla.
	db.Exec(`DELETE FROM external_refs`)

	repository.BackfillExternalRefs(db)
	var first int64
	db.Model(&domain.ExternalRef{}).Count(&first)
	if first != 2 {
		t.Fatalf("el relleno debería dejar dos filas (descripción y comentario), dejó %d", first)
	}
	if res, _ := s.Search(citedTodoURL, "org-1", "u-1", 8); !has(res.Tasks, id) {
		t.Fatalf("tras el relleno la URL no encuentra la tarea: %+v", res.Tasks)
	}

	repository.BackfillExternalRefs(db)
	var second int64
	db.Model(&domain.ExternalRef{}).Count(&second)
	if second != first {
		t.Errorf("la segunda vez cambió las filas: %d → %d", first, second)
	}

	// Con la versión ya marcada, un arranque no vuelve a recorrer nada.
	db.Exec(`DELETE FROM external_refs`)
	repository.BackfillExternalRefs(db)
	var third int64
	db.Model(&domain.ExternalRef{}).Count(&third)
	if third != 0 {
		t.Errorf("con la versión marcada el relleno volvió a recorrer todo (%d filas)", third)
	}
}

// La tarea que **es** un to-do de Basecamp sale primero aunque otra lo cite
// en su título, y `get_task` por la URL la contesta.
//
// Roturas que atrapa: no mirar basecamp_links, o ponerla detrás de lo que
// sólo cita.
func TestTheTaskLinkedToATodoComesFirst(t *testing.T) {
	db, s, tasks := refsDB(t)
	citing := createTask(t, tasks, "org-1", "l-back", "sp-1", "Ver "+citedTodoID, "")
	linked := createTask(t, tasks, "org-1", "l-back", "sp-1", "El to-do de Basecamp", "Sin la URL.")
	mustCreate(t, db, &domain.BasecampLink{OrgID: "org-1", RecordingID: 90000001, ItemID: linked})

	res, err := s.Search(citedTodoURL, "org-1", "u-1", 8)
	if err != nil {
		t.Fatal(err)
	}
	if got := refHitIDs(res.Tasks); len(got) != 2 || got[0] != linked || got[1] != citing || res.Tasks[0].MatchedIn != domain.MatchedLinked {
		t.Errorf("quiero [enlazada %s, citada %s], salió %+v", linked, citing, res.Tasks)
	}
	found, err := tasks.FindByCitedRef([]string{"org-1"}, mustRefs(t, citedTodoURL))
	if err != nil || len(found) != 1 || found[0].ID != linked {
		t.Errorf("por URL quiero sólo la enlazada %s: %+v %v", linked, found, err)
	}
	found, _ = tasks.FindByCitedRef([]string{"org-2"}, mustRefs(t, citedTodoURL))
	if len(found) != 0 {
		t.Errorf("por URL desde otra org: %+v", found)
	}
}

// Sin enlace, `get_task` por URL da la que la cita en el sitio que más dice
// «va de eso»: el título antes que el hilo.
func TestATaskByURLPrefersTheTitleOverTheThread(t *testing.T) {
	_, _, tasks := refsDB(t)
	thread := createTask(t, tasks, "org-1", "l-back", "sp-1", "Algo", "")
	addComment(t, tasks, thread, citedTodoURL)
	titled := createTask(t, tasks, "org-1", "l-back", "sp-1", "Lo de "+citedTodoURL, "")
	found, err := tasks.FindByCitedRef([]string{"org-1"}, mustRefs(t, citedTodoURL))
	if err != nil || len(found) != 1 || found[0].ID != titled {
		t.Errorf("quiero sólo la del título %s: %+v %v", titled, found, err)
	}
}

func mustRefs(t *testing.T, q string) []domain.RefQuery {
	t.Helper()
	refs, ok := domain.ParseRefQuery(q)
	if !ok {
		t.Fatalf("%q no es una referencia", q)
	}
	return refs
}

// Una URL de GitHub enorme pegada en la descripción no deja a la tarea sin
// todo lo demás que cita (revisión de la 595: el INSERT entero fallaba).
//
// Roturas que atrapa: quitar a la vez el tope del regex y el descarte de lo
// que no cabe en la columna (son dos vallas: cada una sola basta).
func TestAHugeGitHubURLDoesNotDropTheOtherRefs(t *testing.T) {
	_, s, tasks := refsDB(t)
	huge := "https://github.com/" + strings.Repeat("x", 250) + "/x/pull/1"
	id := createTask(t, tasks, "org-1", "l-back", "sp-1", "Sincronizar fechas", citedTodoURL+"\n\n"+huge)
	if res, _ := s.Search(citedTodoURL, "org-1", "u-1", 8); !has(res.Tasks, id) {
		t.Errorf("con una URL de GitHub de 250 letras al lado, el to-do ya no encuentra la tarea: %+v", res.Tasks)
	}
}

// Los comentarios que entran por la API de reportes (el equipo y quien
// reporta por /ingest) cuentan igual que los de una tarea.
//
// Roturas que atrapa: no llamar a syncText al crear, al editar o al borrar
// un comentario por esa API, o en el comentario de quien reporta.
func TestCommentsWrittenThroughTheReportAPICiteToo(t *testing.T) {
	db, s, tasks := refsDB(t)
	reports := repository.NewReportRepository(db)
	id := createTask(t, tasks, "org-1", "l-back", "sp-1", "Un reporte", "")
	search := func(q string) bool {
		t.Helper()
		res, err := s.Search(q, "org-1", "u-1", 8)
		if err != nil {
			t.Fatal(err)
		}
		return has(res.Tasks, id)
	}

	c := &domain.ReportComment{ItemID: id, Kind: domain.CommentKindUser, Body: "del equipo: " + citedTodoURL}
	if err := reports.CreateComment(c); err != nil {
		t.Fatal(err)
	}
	if !search(citedTodoURL) {
		t.Fatal("un comentario creado por la API de reportes no cita")
	}
	if err := reports.ApplyCommentEdit(c.ID, "ahora https://3.basecamp.com/1/buckets/2/todos/90000020", nil, nil); err != nil {
		t.Fatal(err)
	}
	if search(citedTodoURL) || !search("90000020") {
		t.Error("editar un comentario por la API de reportes no cambia lo que cita")
	}
	if err := reports.DeleteComment(c.ID); err != nil {
		t.Fatal(err)
	}
	if search("90000020") {
		t.Error("borrar un comentario por la API de reportes deja su ref")
	}

	svc := reportSvcDePrueba(db, &notificadorEspia{})
	// Lo que contesta al final es la vista de quien reporta, que necesita un
	// canal que esta prueba no monta: el comentario ya se guardó antes.
	_, _ = svc.ReporterComment(context.Background(), id, "lo que dice quien reporta: 90000021", nil)
	if !search("90000021") {
		t.Error("el comentario de quien reporta (/ingest) no cita")
	}
}

// Las notas de commits de GitHub en el hilo nombran la tarea a sí misma: no
// aportan refs.
//
// Roturas que atrapa: leer el hilo sin quitar las líneas con `source_key`.
func TestGitHubCommitNotesInTheThreadDoNotCite(t *testing.T) {
	db, s, tasks := refsDB(t)
	id := createTask(t, tasks, "org-1", "l-back", "sp-1", "Una tarea", "")
	note := &domain.TaskComment{ItemID: id, Kind: domain.CommentKindSystem, SourceKey: "commit:abcdef1",
		Body: "commit abcdef1: arregla https://3.basecamp.com/1/buckets/2/todos/90000030"}
	if err := tasks.CreateComment(note); err != nil {
		t.Fatal(err)
	}
	// El texto completo sí la encuentra (el mensaje de un commit es
	// contenido); lo que no hace es guardar una ref.
	var n int64
	db.Model(&domain.ExternalRef{}).Where("from_id = ?", id).Count(&n)
	if n != 0 {
		t.Errorf("una nota de commit aportó %d refs", n)
	}
	if res, _ := s.Search("https://3.basecamp.com/1/buckets/2/todos/90000030", "org-1", "u-1", 8); !has(res.Tasks, id) {
		t.Errorf("y la búsqueda de texto debe seguir encontrándola: %+v", res.Tasks)
	}
}

// Un sha corto encuentra el commit guardado con el largo, y al revés.
//
// Roturas que atrapa: no buscar por prefijo, o sólo en un sentido.
func TestAShortShaFindsTheLongOneAndBack(t *testing.T) {
	_, s, tasks := refsDB(t)
	long := createTask(t, tasks, "org-1", "l-back", "sp-1", "Larga",
		"https://github.com/acme-labs/widget/commit/abcdef1234567890abcdef1234567890abcdef12")
	short := createTask(t, tasks, "org-1", "l-back", "sp-1", "Corta", "https://github.com/acme-labs/widget/commit/fedcba9")
	if res, _ := s.Search("abcdef1", "org-1", "u-1", 8); !has(res.Tasks, long) {
		t.Errorf("el sha corto no encuentra el largo: %+v", res.Tasks)
	}
	if res, _ := s.Search("fedcba9876543210fedcba9876543210fedcba98", "org-1", "u-1", 8); !has(res.Tasks, short) {
		t.Errorf("el sha largo no encuentra el corto guardado: %+v", res.Tasks)
	}
}

// Una página o una pestaña que cita una URL sale por ella con `matchedIn:
// doc`, y deja de salir al editarla. Y el relleno recoge los docs.
//
// Roturas que atrapa: quitarle las refs a la página o a la pestaña, que
// RefHits no devuelva docs, o quitar las páginas del relleno.
func TestADocThatCitesAURLIsFoundByIt(t *testing.T) {
	db, s, _ := refsDB(t)
	docs := repository.NewDocRepository(db)
	docHit := func(q, id string) *domain.SearchHit {
		t.Helper()
		res, err := s.Search(q, "org-1", "u-1", 8)
		if err != nil {
			t.Fatal(err)
		}
		for i, h := range res.Docs {
			if h.ID == id {
				return &res.Docs[i]
			}
		}
		return nil
	}

	page, err := docs.CreatePage("org-1", domain.DocOwnerList, "l-back",
		domain.CreateDocPageRequest{Title: "Mapa", Body: "- el to-do de fechas: " + citedTodoURL}, "u-1")
	if err != nil {
		t.Fatal(err)
	}
	if h := docHit(citedTodoID, page.ID); h == nil || h.MatchedIn != domain.MatchedDoc {
		t.Fatalf("la página que cita el to-do no sale con matchedIn doc: %+v", h)
	}
	body := "Ya no cita nada."
	if err := docs.SavePageRenaming(page, nil, &body, "u-1", nil); err != nil {
		t.Fatal(err)
	}
	if h := docHit(citedTodoID, page.ID); h != nil {
		t.Errorf("la página editada sigue saliendo por el to-do: %+v", h)
	}

	if _, err := docs.SaveTab("org-1", domain.DocOwnerList, "l-back", domain.DocRunbook,
		"El despliegue sale de https://github.com/acme-labs/widget/pull/44", "u-1"); err != nil {
		t.Fatal(err)
	}
	if h := docHit("https://github.com/acme-labs/widget/pull/44", "l-back"); h == nil || h.MatchedIn != domain.MatchedDoc || h.Tab != string(domain.DocRunbook) {
		t.Fatalf("la pestaña que cita la PR no sale con matchedIn doc: %+v", h)
	}

	// Como si la página fuera de antes de la tabla.
	body = "Vuelve a citar " + citedTodoURL
	if err := docs.SavePageRenaming(page, nil, &body, "u-1", nil); err != nil {
		t.Fatal(err)
	}
	db.Exec(`DELETE FROM external_refs`)
	repository.BackfillExternalRefs(db)
	if h := docHit(citedTodoID, page.ID); h == nil {
		t.Error("el relleno no recoge la página")
	}
}
