package repository

import (
	"fmt"
	"strings"
	"testing"
	"time"

	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// searchFTSDB: tareas, comentarios y notas con la búsqueda de texto completo
// montada como al arrancar.
func searchFTSDB(t *testing.T) *gorm.DB {
	t.Helper()
	if GetEnv("DB_HOST", "") == "" {
		t.Skip("no database configured")
	}
	dsn := func(name string) string {
		return fmt.Sprintf("host=%s port=%s user=%s password=%s dbname=%s sslmode=%s",
			GetEnv("DB_HOST", "localhost"), GetEnv("DB_PORT", "5432"),
			GetEnv("DB_USER", "postgres"), GetEnv("DB_PASSWORD", ""),
			name, GetEnv("DB_SSLMODE", "disable"))
	}
	admin, err := gorm.Open(postgres.Open(dsn(GetEnv("DB_NAME", "cac"))), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatalf("DB_HOST is set but the database does not answer (a skipped test is not a green one): %v", err)
	}
	const name = "cac_test_search_fts"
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
	// Y lo que la consulta de docs pisa aunque aquí no se escriba: espacios,
	// carpetas, pestañas y páginas, porque hace LEFT JOIN y UNION con ellas.
	if err := db.AutoMigrate(&domain.TaskList{}, &domain.Item{}, &domain.ItemComment{}, &domain.Note{},
		&domain.TaskSpace{}, &domain.TaskFolder{}, &domain.Doc{}, &domain.DocTab{}, &domain.DocPage{}, &domain.DocPagePoint{}, &domain.DocPointMessage{}, &domain.DocPointMessageFile{}, &domain.DocShareResponder{}, &domain.Decision{},
		&domain.RepoDoc{}, &domain.GitHubRepo{}); err != nil {
		t.Fatal(err)
	}
	if err := EnsureSearchIndexes(db); err != nil {
		t.Fatal(err)
	}
	if _, err := BackfillCommentOrgs(db, commentOrgBatch); err != nil {
		t.Fatal(err)
	}
	if err := db.Exec(`INSERT INTO task_lists (id, space_id, name, created_at, updated_at) VALUES ('l','s','Lista',now(),now())`).Error; err != nil {
		t.Fatal(err)
	}
	return db
}

func ftsTask(t *testing.T, db *gorm.DB, id, org, title, desc string) {
	t.Helper()
	it := &domain.Item{OrgID: org, ListID: "l", Title: title, Description: desc, Status: domain.ReportPending}
	it.ID = id
	if err := db.Create(it).Error; err != nil {
		t.Fatal(err)
	}
}

func ftsComment(t *testing.T, db *gorm.DB, id, item, body string) {
	t.Helper()
	c := &domain.ItemComment{ItemID: item, Body: body}
	c.ID = id
	if err := db.Create(c).Error; err != nil {
		t.Fatal(err)
	}
}

func hitIDs(hs []domain.SearchHit) []string {
	out := []string{}
	for _, h := range hs {
		out = append(out, h.ID)
	}
	return out
}

// Buscar tareas con texto completo: por el principio de la palabra, sin
// acentos, lo que casa en el título primero, y con el trozo de la descripción
// donde aparece. De un comentario no sale fragmento: puede ser interno.
func TestTaskSearchIsFullText(t *testing.T) {
	db := searchFTSDB(t)
	ftsTask(t, db, "titulo", "org-1", "Despliegue de koa", "")
	// Con acento en la descripción: la columna de las tareas tiene que ir sin
	// acentos, no sólo la de los comentarios.
	ftsTask(t, db, "descripcion", "org-1", "Mantenimiento", "Antes del lunes hay que parar el despliegué nocturno.")
	// La palabra muchas veces en la descripción puntúa más que una vez en el
	// título; aun así, la que se llama así va primero.
	ftsTask(t, db, "repetida", "org-1", "Notas", "despliegue despliegue despliegue despliegue despliegue despliegue")
	// Una descripción que no tiene que ver: el acierto está en el hilo, y del
	// hilo no sale fragmento.
	ftsTask(t, db, "comentario", "org-1", "Cosas del lunes", "Revisar los permisos del bucket.")
	ftsComment(t, db, "c1", "comentario", "El DESPLIEGUÉ se hizo a mano, ojo.")
	ftsTask(t, db, "borrado", "org-1", "Otra cosa", "")
	ftsComment(t, db, "c2", "borrado", "despliegue que se retiró")
	if err := db.Delete(&domain.ItemComment{}, "id = ?", "c2").Error; err != nil {
		t.Fatal(err)
	}
	ftsTask(t, db, "archivada", "org-1", "Despliegue viejo", "")
	if err := db.Model(&domain.Item{}).Where("id = ?", "archivada").Update("archived_at", time.Now()).Error; err != nil {
		t.Fatal(err)
	}
	ftsTask(t, db, "ajena", "org-2", "Despliegue de otra org", "")

	s := NewSearchRepository(db)
	hits, err := s.Tasks("desplieg", "org-1", 10)
	if err != nil {
		t.Fatal(err)
	}
	got := hitIDs(hits)
	if len(got) != 4 || got[0] != "titulo" {
		t.Fatalf("por prefijo y sin acentos, con el título primero: %v", got)
	}
	for _, h := range hits {
		switch h.ID {
		case "descripcion":
			if !strings.Contains(h.Snippet, "**despliegué**") {
				t.Fatalf("el fragmento de la descripción no marca lo buscado: %q", h.Snippet)
			}
		case "comentario":
			if h.Snippet != "" {
				t.Fatalf("un comentario no puede salir como fragmento: %q", h.Snippet)
			}
		}
	}
	// Con un tope de uno, el que sobrevive es el del título: el orden cuenta
	// también al recortar, no sólo al pintar.
	if hits, _ := s.Tasks("desplieg", "org-1", 1); len(hits) != 1 || hits[0].ID != "titulo" {
		t.Fatalf("con tope 1: %v", hitIDs(hits))
	}
	// Sin acentos en la consulta tampoco.
	if hits, _ := s.Tasks("despliegué", "org-1", 10); len(hits) != 4 {
		t.Fatalf("con acento en la consulta: %v", hitIDs(hits))
	}
}

// Las notas, igual, y siempre de quien busca.
func TestNoteSearchIsFullText(t *testing.T) {
	db := searchFTSDB(t)
	for _, n := range []struct{ id, owner, title, body string }{
		{"mia-titulo", "u1", "Configuración del VPN", ""},
		{"mia-cuerpo", "u1", "Apuntes", "Para la configuracion hay que pedir acceso."},
		{"ajena", "u2", "Configuración", ""},
	} {
		x := &domain.Note{OwnerID: n.owner, Title: n.title, Body: n.body}
		x.ID = n.id
		if err := db.Create(x).Error; err != nil {
			t.Fatal(err)
		}
	}
	hits, err := NewSearchRepository(db).Notes("configur", "u1", 10)
	if err != nil {
		t.Fatal(err)
	}
	got := hitIDs(hits)
	if len(got) != 2 || got[0] != "mia-titulo" {
		t.Fatalf("notas: %v", got)
	}
	if !strings.Contains(hits[1].Snippet, "**configuracion**") {
		t.Fatalf("fragmento de la nota: %q", hits[1].Snippet)
	}
}

// Lo que va entre `<` y `>` sale también en el fragmento de una tarea. Rotura
// que detecta: pasarle la descripción a `ts_headline` sin proteger el `<`.
func TestATaskSnippetKeepsWhatIsBetweenAngleBrackets(t *testing.T) {
	db := searchFTSDB(t)
	ftsTask(t, db, "t", "org-1", "Ramas", "La rama se llama <clave>-12-login, en minúsculas.")
	hits, err := NewSearchRepository(db).Tasks("rama", "org-1", 10)
	if err != nil || len(hits) != 1 {
		t.Fatalf("aciertos: %+v %v", hits, err)
	}
	if !strings.Contains(hits[0].Snippet, "<clave>-12-login") {
		t.Fatalf("fragmento: %q", hits[0].Snippet)
	}
}

// Y en el de una nota. Rotura que detecta: no proteger el `<` del cuerpo.
func TestANoteSnippetKeepsWhatIsBetweenAngleBrackets(t *testing.T) {
	db := searchFTSDB(t)
	x := &domain.Note{OwnerID: "u1", Title: "Apuntes", Body: "El tag queda <sha>-<servicio> al construir en el servidor."}
	x.ID = "n"
	if err := db.Create(x).Error; err != nil {
		t.Fatal(err)
	}
	hits, err := NewSearchRepository(db).Notes("construir", "u1", 10)
	if err != nil || len(hits) != 1 {
		t.Fatalf("aciertos: %+v %v", hits, err)
	}
	if !strings.Contains(hits[0].Snippet, "<sha>-<servicio>") {
		t.Fatalf("fragmento: %q", hits[0].Snippet)
	}
}

// Una clave de Jira o una referencia de cac se encuentran (22-oct-2026). Un
// agente preguntó por PROTEUS-125 y recibió una página de documentación: la
// tarea que la nombraba no salía, y sí un doc que decía «Proteus» y «125».
//
// Roturas que detecta: partir la referencia; buscarla por prefijo (saldría
// PROTEUS-1250); no poner primero la tarea cuya referencia de cac se escribe
// tal cual; ponerla también cuando viene en mayúsculas (eso es Jira).
func TestAJiraKeyAndACacRefFindTheirTask(t *testing.T) {
	db := searchFTSDB(t)
	if err := db.AutoMigrate(&domain.SpaceKeyAlias{}, &domain.ReportProject{}); err != nil {
		t.Fatal(err)
	}
	sp := &domain.TaskSpace{OrgID: "org-1", Name: "Proteus", Key: "proteus", Rank: "0.5"}
	sp.ID = "s"
	if err := db.Create(sp).Error; err != nil {
		t.Fatal(err)
	}
	ftsTask(t, db, "t-125", "org-1", "Crossfire queda publicado", "**Referencias:** Jira [PROTEUS-125](https://x/browse/PROTEUS-125)")
	ftsTask(t, db, "t-1250", "org-1", "Otra", "Jira PROTEUS-1250")
	ftsTask(t, db, "t-vistas", "org-1", "Proteus tiene 125 vistas", "y nada más")
	if err := db.Model(&domain.Item{}).Where("id = ?", "t-vistas").Updates(map[string]any{"space_id": "s", "seq": 34}).Error; err != nil {
		t.Fatal(err)
	}
	r := NewSearchRepository(db)

	hits, err := r.Tasks("PROTEUS-125", "org-1", 8)
	if err != nil {
		t.Fatal(err)
	}
	if got := hitIDs(hits); len(got) != 1 || got[0] != "t-125" {
		t.Fatalf("PROTEUS-125 tenía que encontrar sólo la tarea que la nombra: %v", got)
	}

	// `proteus-34` en minúsculas es la tarea 34 del espacio, primera, aunque
	// su texto no lo diga.
	hits, err = r.Tasks("proteus-34", "org-1", 8)
	if err != nil {
		t.Fatal(err)
	}
	if got := hitIDs(hits); len(got) == 0 || got[0] != "t-vistas" {
		t.Fatalf("la referencia de cac va directa a su tarea: %v", got)
	}
	hits, _ = r.Tasks("PROTEUS-34", "org-1", 8)
	for _, id := range hitIDs(hits) {
		if id == "t-vistas" {
			t.Fatal("en mayúsculas es Jira: no es la tarea 34 de cac")
		}
	}
}

// Una subtarea dice de qué tarea cuelga en su «dónde»: el tablero no enseña
// subtareas, y con sólo el nombre de la lista no se sabía dónde buscarla
// (command-and-control-297). Por los dos caminos: el de texto completo y el
// de `LIKE` de una base sin índice.
//
// Roturas que atrapa: no pasar los aciertos por `withParents` en alguno de
// los caminos, o ponerle madre a una tarea suelta.
func TestASubtaskSaysWhoseItIs(t *testing.T) {
	db := searchFTSDB(t)
	madre := &domain.Item{OrgID: "org-1", ListID: "l", Seq: 289, Title: "Lo que mordió se registra por servidor y por área, y un agente lo encuentra", Status: domain.ReportPending}
	madre.ID = "madre"
	padre := "madre"
	hija := &domain.Item{OrgID: "org-1", ListID: "l", Seq: 293, Title: "Migración de los incidentes", ParentID: &padre, Status: domain.ReportPending}
	hija.ID = "hija"
	suelta := &domain.Item{OrgID: "org-1", ListID: "l", Seq: 300, Title: "Otra migración suelta", Status: domain.ReportPending}
	suelta.ID = "suelta"
	for _, m := range []any{madre, hija, suelta} {
		if err := db.Create(m).Error; err != nil {
			t.Fatal(err)
		}
	}
	want := "Lista › #289 Lo que mordió se registra por servidor y…"
	check := func(how string) {
		t.Helper()
		hits, err := NewSearchRepository(db).Tasks("migración", "org-1", 10)
		if err != nil {
			t.Fatal(err)
		}
		where := map[string]string{}
		for _, h := range hits {
			where[h.ID] = h.Where
		}
		if where["hija"] != want {
			t.Errorf("%s: la subtarea no dice de quién es: %q", how, where["hija"])
		}
		if where["suelta"] != "Lista" {
			t.Errorf("%s: a una tarea suelta se le puso madre: %q", how, where["suelta"])
		}
	}
	check("texto completo")
	// Sin la columna de búsqueda, la consulta cae a `tasksLike`.
	if err := db.Exec("ALTER TABLE items DROP COLUMN search").Error; err != nil {
		t.Fatal(err)
	}
	check("LIKE")
}
