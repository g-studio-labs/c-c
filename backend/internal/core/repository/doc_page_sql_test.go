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

// pagesSQLDB: una base desechable con documentos, páginas y la búsqueda de
// texto completo montada como al arrancar (`EnsureSearchIndexes`).
func pagesSQLDB(t *testing.T) *gorm.DB {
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
	const name = "cac_test_doc_pages"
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
		&domain.DocPage{}, &domain.DocPagePoint{}, &domain.DocPointMessage{}, &domain.DocPointMessageFile{}, &domain.DocShareResponder{}, &domain.DocPageVersion{}, &domain.Item{},
		&domain.DocSection{}, &domain.GraphLink{}, &domain.ItemComment{}, &domain.Decision{}, &domain.Incident{}, &domain.ExternalRef{},
	); err != nil {
		t.Fatal(err)
	}
	if err := EnsureSearchIndexes(db); err != nil {
		t.Fatal(err)
	}
	return db
}

type pagesFixture struct {
	db   *gorm.DB
	r    *DocRepository
	list *domain.TaskList
}

func newPagesFixture(t *testing.T, org string) pagesFixture {
	t.Helper()
	db := pagesSQLDB(t)
	sp := &domain.TaskSpace{OrgID: org, Name: "Proteus"}
	if err := db.Create(sp).Error; err != nil {
		t.Fatal(err)
	}
	l := &domain.TaskList{SpaceID: sp.ID, Name: "Apps"}
	if err := db.Create(l).Error; err != nil {
		t.Fatal(err)
	}
	return pagesFixture{db: db, r: NewDocRepository(db), list: l}
}

func (f pagesFixture) page(t *testing.T, org, title, body string, parent *string) *domain.DocPage {
	t.Helper()
	p, err := f.r.CreatePage(org, domain.DocOwnerList, f.list.ID,
		domain.CreateDocPageRequest{Title: title, Body: body, ParentID: parent}, "u1")
	if err != nil {
		t.Fatal(err)
	}
	return p
}

// Una página no se puede mover bajo una hija suya, y lo dice la base.
//
// El mutante que mata: quitar la CTE de ancestros en `MovePage`. El árbol
// quedaría con un bucle y las páginas desaparecerían del navegador.
func TestMovingAPageUnderItsDescendantIsRefused(t *testing.T) {
	f := newPagesFixture(t, "o1")
	a := f.page(t, "o1", "Proteus", "", nil)
	b := f.page(t, "o1", "Vistas", "", &a.ID)
	c := f.page(t, "o1", "Detalle", "", &b.ID)

	err := f.r.MovePage(a.DocID, a.ID, domain.MoveDocPageRequest{ParentID: &c.ID})
	if err != ErrDocPageCycle {
		t.Fatalf("mover una página bajo su nieta: %v", err)
	}
	// Y un movimiento legal sí pasa, y deja el orden pedido.
	d := f.page(t, "o1", "Nereus", "", nil)
	if err := f.r.MovePage(a.DocID, d.ID, domain.MoveDocPageRequest{BeforeID: &a.ID}); err != nil {
		t.Fatal(err)
	}
	tree, _ := f.r.PageTree(a.DocID, false)
	var roots []string
	for _, x := range tree {
		if x.ParentID == nil {
			roots = append(roots, x.Title)
		}
	}
	if strings.Join(roots, ",") != "Nereus,Proteus" {
		t.Fatalf("el orden de la raíz quedó %v", roots)
	}
}

// La papelera se lleva el subárbol, y restaurar trae sólo lo que se fue junto.
//
// Los mutantes que mata: no marcar las descendientes (quedarían colgando de
// una página que no se ve) y restaurar todas las descendientes (volvería una
// hija que alguien borró antes, por su cuenta).
func TestTrashingAndRestoringMoveTheSubtreeTogether(t *testing.T) {
	f := newPagesFixture(t, "o1")
	a := f.page(t, "o1", "Triton", "", nil)
	b := f.page(t, "o1", "Roles", "", &a.ID)
	c := f.page(t, "o1", "Viejo", "", &a.ID)

	if _, err := f.r.TrashPage(a.DocID, c.ID); err != nil {
		t.Fatal(err)
	}
	n, err := f.r.TrashPage(a.DocID, a.ID)
	if err != nil || n != 2 {
		t.Fatalf("la papelera se llevó %d páginas: %v", n, err)
	}
	if _, err := f.r.FindPage(a.DocID, b.ID); err != ErrDocPageNotFound {
		t.Fatalf("una hija de una página borrada sigue viva: %v", err)
	}
	if err := f.r.RestorePage(a.DocID, a.ID); err != nil {
		t.Fatal(err)
	}
	if _, err := f.r.FindPage(a.DocID, b.ID); err != nil {
		t.Fatalf("la hija que se fue con ella no volvió: %v", err)
	}
	if _, err := f.r.FindPage(a.DocID, c.ID); err != ErrDocPageNotFound {
		t.Fatal("volvió una hija que se había borrado antes, por su cuenta")
	}
}

// La papelera dice cuándo se tiró cada cosa y cuántas páginas se fueron con
// ella, que es lo que traerá restaurarla. Una hija que se tiró antes, por su
// cuenta, no cuenta: restaurar a la madre no la trae.
func TestTheTrashSaysWhenAndHowManyWentTogether(t *testing.T) {
	f := newPagesFixture(t, "o1")
	// «Entrega» se crea primero y se tira primero: en el orden del árbol va
	// antes que «Triton», y en la papelera tiene que ir después.
	otra := f.page(t, "o1", "Entrega", "", nil)
	a := f.page(t, "o1", "Triton", "", nil)
	b := f.page(t, "o1", "Roles", "", &a.ID)
	f.page(t, "o1", "Turnos", "", &b.ID)
	suelta := f.page(t, "o1", "Viejo", "", &a.ID)

	for _, id := range []string{otra.ID, suelta.ID, a.ID} {
		if _, err := f.r.TrashPage(a.DocID, id); err != nil {
			t.Fatal(err)
		}
	}
	got, err := f.r.PageTree(a.DocID, true)
	if err != nil {
		t.Fatal(err)
	}
	if len(got) != 2 {
		t.Fatalf("en la papelera sólo van las cimas: %+v", got)
	}
	// Lo último que se tiró, primero.
	if got[0].ID != a.ID || got[1].ID != otra.ID {
		t.Fatalf("orden: %q, %q", got[0].Title, got[1].Title)
	}
	if got[0].Subpages != 2 || got[1].Subpages != 0 {
		t.Fatalf("subpáginas: %d y %d", got[0].Subpages, got[1].Subpages)
	}
	if got[0].DeletedAt == nil || got[1].DeletedAt == nil {
		t.Fatal("la papelera no dice cuándo")
	}
	// Fuera de la papelera no viaja nada de esto.
	vivas, _ := f.r.PageTree(a.DocID, false)
	for _, v := range vivas {
		if v.DeletedAt != nil || v.Subpages != 0 {
			t.Fatalf("una página viva lleva datos de la papelera: %+v", v)
		}
	}
}

// La búsqueda: por prefijo, sin acentos, el título pesa más, con fragmento y
// ruta, y sin páginas de la papelera ni de otra organización.
func TestDocSearchFindsPagesByPrefixWithSnippetAndPath(t *testing.T) {
	f := newPagesFixture(t, "o1")
	apps := f.page(t, "o1", "Apps", "", nil)
	f.page(t, "o1", "Nereus", "El back office. Corre los jobs de pocna-jobs cada noche.", &apps.ID)
	f.page(t, "o1", "Triton", "Procedimientos del muelle. Nereus le manda las órdenes.", &apps.ID)
	f.page(t, "o1", "Configuración", "La configuración del muelle.", nil)
	borrada := f.page(t, "o1", "Borrada", "Nereus otra vez.", nil)
	if _, err := f.r.TrashPage(borrada.DocID, borrada.ID); err != nil {
		t.Fatal(err)
	}
	s := NewSearchRepository(f.db)

	hits, err := s.Docs("nereus", "o1", 10)
	if err != nil {
		t.Fatal(err)
	}
	if len(hits) != 2 {
		t.Fatalf("aciertos: %+v", hits)
	}
	// El que se llama así va primero.
	if hits[0].Title != "Nereus" {
		t.Fatalf("el título no pesa más que el cuerpo: %q primero", hits[0].Title)
	}
	if hits[0].Where != "Apps › Apps" || !strings.Contains(hits[0].Link, "&page="+hits[0].PageID) {
		t.Fatalf("ruta o enlace: %q %q", hits[0].Where, hits[0].Link)
	}
	if !strings.Contains(hits[1].Snippet, "**Nereus**") {
		t.Fatalf("el fragmento no marca la coincidencia: %q", hits[1].Snippet)
	}

	// Por prefijo.
	if hits, _ := s.Docs("pocna", "o1", 10); len(hits) != 1 {
		t.Fatalf("«pocna» no encuentra pocna-jobs: %+v", hits)
	}
	// Sin acentos, si la base tiene unaccent.
	var conUnaccent int64
	f.db.Raw(`SELECT count(*) FROM pg_extension WHERE extname = 'unaccent'`).Scan(&conUnaccent)
	if conUnaccent == 0 {
		t.Log("AVISO: sin la extensión unaccent; no se comprueba la búsqueda sin acentos")
	} else if hits, _ := s.Docs("configuracion", "o1", 10); len(hits) != 1 {
		t.Fatalf("«configuracion» no encuentra «Configuración»: %+v", hits)
	}
	// De otra organización, nada.
	if hits, _ := s.Docs("nereus", "o2", 10); len(hits) != 0 {
		t.Fatalf("la búsqueda cruza organizaciones: %+v", hits)
	}
}

// Un adjunto que sólo cita una página no se poda al guardar una pestaña, ni
// aunque la página esté en la papelera.
//
// El mutante que mata: que `AttachmentCited` mire sólo las pestañas, o sólo las
// páginas vivas. Restaurar la página encontraría una imagen rota.
func TestAnAttachmentCitedOnlyFromAPageIsStillCited(t *testing.T) {
	f := newPagesFixture(t, "o1")
	p := f.page(t, "o1", "Diagramas", "![d](/api/v1/docs/x/attachments/att-1/raw)", nil)
	if ok, err := f.r.AttachmentCited(p.DocID, "att-1"); err != nil || !ok {
		t.Fatalf("la página cita el adjunto y no cuenta: %v %v", ok, err)
	}
	if _, err := f.r.TrashPage(p.DocID, p.ID); err != nil {
		t.Fatal(err)
	}
	if ok, _ := f.r.AttachmentCited(p.DocID, "att-1"); !ok {
		t.Fatal("una página en la papelera deja de citar su adjunto")
	}
	if ok, _ := f.r.AttachmentCited(p.DocID, "att-2"); ok {
		t.Fatal("un adjunto que nadie cita cuenta como citado")
	}
}

// El índice cuenta las páginas, y un doc con sólo páginas sale como escrito.
func TestHasDocCountsPages(t *testing.T) {
	f := newPagesFixture(t, "o1")
	f.page(t, "o1", "Uno", "x", nil)
	f.page(t, "o1", "Dos", "", nil)
	marks, err := f.r.HasDoc("o1")
	if err != nil {
		t.Fatal(err)
	}
	m := marks["list:"+f.list.ID]
	if m.Pages != 2 || !m.Written {
		t.Fatalf("marca del doc: %+v", m)
	}
}

// Añadir al final de una página vacía no deja dos saltos delante, y el hash
// corresponde a lo que quedó.
func TestAppendToAPageKeepsTheHashTrue(t *testing.T) {
	f := newPagesFixture(t, "o1")
	p := f.page(t, "o1", "Notas", "", nil)
	if err := f.r.AppendPage(p.ID, "uno", "u1"); err != nil {
		t.Fatal(err)
	}
	if err := f.r.AppendPage(p.ID, "dos", "u2"); err != nil {
		t.Fatal(err)
	}
	got, _ := f.r.FindPage(p.DocID, p.ID)
	if got.Body != "uno\n\ndos" || got.BodyHash != HashBody(got.Body) {
		t.Fatalf("cuerpo %q, hash %q", got.Body, got.BodyHash)
	}
}

// Montar la búsqueda dos veces no rompe nada: se llama en cada arranque.
func TestEnsureSearchIndexesIsIdempotent(t *testing.T) {
	db := pagesSQLDB(t)
	if err := EnsureSearchIndexes(db); err != nil {
		t.Fatalf("la segunda vez falla: %v", err)
	}
	var n int64
	db.Raw(`SELECT count(*) FROM pg_indexes WHERE indexname IN ('idx_doc_tabs_search','idx_doc_pages_search')`).Scan(&n)
	if n != 2 {
		t.Fatalf("hay %d índices de búsqueda", n)
	}
	// Y una página se puede seguir creando: el struct no nombra la columna
	// generada (si lo hiciera, GORM intentaría escribirla y esto fallaría).
	if err := db.Create(&domain.DocPage{DocID: "d", OrgID: "o", Title: "x", Rank: "0.5"}).Error; err != nil {
		t.Fatalf("crear una página con la columna generada: %v", err)
	}
}

// «Referenciado desde»: lo que enlaza a una página. Otra página, una pestaña de
// una portada y la descripción de una tarea cuentan; la propia página, lo que
// está en la papelera, una tarea archivada y otra organización, no.
func TestAPageKnowsWhatLinksToIt(t *testing.T) {
	f := newPagesFixture(t, "o1")
	link := func(id string) string { return "ver [Nereus](/tasks?doc=list:" + f.list.ID + "&page=" + id + ")" }
	nereus := f.page(t, "o1", "Nereus", "", nil)
	// Se enlaza a sí misma: no cuenta.
	if err := f.r.SavePage(nereus, nil, ptr(link(nereus.ID)), "u1"); err != nil {
		t.Fatal(err)
	}
	f.page(t, "o1", "Triton", link(nereus.ID), nil)
	tirada := f.page(t, "o1", "Vieja", link(nereus.ID), nil)
	if _, err := f.r.TrashPage(tirada.DocID, tirada.ID); err != nil {
		t.Fatal(err)
	}
	if err := f.db.Create(&domain.DocTab{DocID: nereus.DocID, Key: "runbook", Body: link(nereus.ID)}).Error; err != nil {
		t.Fatal(err)
	}
	tarea := &domain.Item{OrgID: "o1", ListID: f.list.ID, Title: "Migrar Nereus", Description: link(nereus.ID), Status: domain.ReportPending}
	archivada := &domain.Item{OrgID: "o1", ListID: f.list.ID, Title: "Archivada", Description: link(nereus.ID), Status: domain.ReportPending}
	ajena := &domain.Item{OrgID: "o2", ListID: f.list.ID, Title: "De otra org", Description: link(nereus.ID), Status: domain.ReportPending}
	for _, it := range []*domain.Item{tarea, archivada, ajena} {
		if err := f.db.Create(it).Error; err != nil {
			t.Fatal(err)
		}
	}
	if err := f.db.Model(archivada).Update("archived_at", time.Now()).Error; err != nil {
		t.Fatal(err)
	}
	// The tab and the tasks were inserted raw: the backfill writes their links.
	BackfillGraphLinks(f.db)

	refs, err := f.r.PageBacklinks("o1", nereus.ID)
	if err != nil {
		t.Fatal(err)
	}
	got := map[string]string{}
	for _, r := range refs {
		got[r.Kind+":"+r.Title] = r.Link
	}
	want := map[string]string{
		"page:Triton":        "&page=",
		"tab:Apps":           "&tab=runbook",
		"task:Migrar Nereus": "/tasks?task=" + tarea.ID,
	}
	if len(got) != len(want) {
		t.Fatalf("referencias: %v", got)
	}
	for k, frag := range want {
		if !strings.Contains(got[k], frag) {
			t.Fatalf("falta %s (con %q en el enlace): %v", k, frag, got)
		}
	}
}

func ptr(s string) *string { return &s }

// Los .md de un repo atado salen en la búsqueda de docs (docs as code), sólo
// los de la org y sólo mientras el repo los enseña.
// Mutantes: sin el trozo del repo; sin mirar `show_docs`; sin la org.
func TestDocSearchFindsRepoDocs(t *testing.T) {
	f := newPagesFixture(t, "o1")
	if err := f.db.AutoMigrate(&domain.GitHubRepo{}, &domain.RepoDoc{}); err != nil {
		t.Fatal(err)
	}
	if err := EnsureSearchIndexes(f.db); err != nil {
		t.Fatal(err)
	}
	mk := func(v any) {
		if err := f.db.Create(v).Error; err != nil {
			t.Fatal(err)
		}
	}
	mk(&domain.GitHubRepo{InstallationID: 5, RepoID: 200, FullName: "dwit/web", OrgID: "o1", SpaceID: "sp", ShowDocs: true})
	mk(&domain.GitHubRepo{InstallationID: 5, RepoID: 300, FullName: "dwit/oculto", OrgID: "o1", SpaceID: "sp"})
	f.db.Model(&domain.GitHubRepo{}).Where("repo_id = 300").Update("show_docs", false)
	mk(&domain.GitHubRepo{InstallationID: 6, RepoID: 400, FullName: "otra/x", OrgID: "o2", SpaceID: "sp2", ShowDocs: true})
	mk(&domain.RepoDoc{OrgID: "o1", RepoID: 200, Path: "docs/deploy.md", Title: "Desplegar Nereus", BlobSha: "a", Body: "Cómo se despliega **Nereus** con kubectl"})
	mk(&domain.RepoDoc{OrgID: "o1", RepoID: 300, Path: "README.md", Title: "Nereus oculto", BlobSha: "b"})
	mk(&domain.RepoDoc{OrgID: "o2", RepoID: 400, Path: "README.md", Title: "Nereus ajeno", BlobSha: "c"})
	f.page(t, "o1", "Nereus", "El back office.", nil)

	hits, err := NewSearchRepository(f.db).Docs("nereus", "o1", 10)
	if err != nil {
		t.Fatal(err)
	}
	var repo []domain.SearchHit
	for _, h := range hits {
		if h.Kind == domain.SearchRepoDoc {
			repo = append(repo, h)
		}
	}
	if len(hits) != 2 || len(repo) != 1 {
		t.Fatalf("aciertos: %+v", hits)
	}
	if repo[0].Title != "Desplegar Nereus" || repo[0].Where != "dwit/web/docs/deploy.md" ||
		repo[0].Link != "/docs?repoDoc="+repo[0].ID {
		t.Fatalf("el del repo: %+v", repo[0])
	}
	// Su fragmento pasa por `CleanSnippet` como los demás: sólo lo encontrado
	// en negrita, sin la del documento ni las marcas crudas.
	if sn := repo[0].Snippet; !strings.Contains(sn, "**Nereus**") || strings.Count(sn, "**") != 2 || strings.Contains(sn, "⟦") {
		t.Fatalf("fragmento del repo: %q", sn)
	}
}

// Un acierto dice en qué sección cae, para leer sólo esa. Rotura que detecta:
// no pasarle el cuerpo a `SearchSection` (el acierto llega sin sección).
func TestADocHitNamesItsSection(t *testing.T) {
	f := newPagesFixture(t, "o1")
	f.page(t, "o1", "Runbook", "## Despliegue\n\nCon el CI.\n\n## Correo\n\nAmazon SES en us-east-1.\n", nil)
	hits, err := NewSearchRepository(f.db).Docs("ses", "o1", 10)
	if err != nil || len(hits) != 1 {
		t.Fatalf("aciertos: %+v %v", hits, err)
	}
	if hits[0].Section != "Correo" || hits[0].SectionID == "" {
		t.Fatalf("sección: %q %q", hits[0].Section, hits[0].SectionID)
	}
}

// A long page whose answer is only in its last section comes first, names that
// section by id and quotes it, ahead of a page that scatters the same words
// across its sections (which ranked whole wins). Dropping the section index
// gives whole pages back; adding it again fills the sections already there.
func TestTheSectionThatAnswersRanksItsLongPageFirst(t *testing.T) {
	f := newPagesFixture(t, "o1")
	var long strings.Builder
	for i := range 40 {
		fmt.Fprintf(&long, "## Paso %d\n\nTexto de relleno del paso %d, sin nada que buscar.\n\n", i, i)
	}
	long.WriteString("## Réplica atrasada\n\nSi la réplica va con lag, se reinicia el receptor.\n")
	manual := f.page(t, "o1", "Manual", long.String(), nil)
	var scattered strings.Builder
	for i := range 10 {
		fmt.Fprintf(&scattered, "## Uno %d\n\nréplica\n\n## Dos %d\n\nlag\n\n", i, i)
	}
	f.page(t, "o1", "Bitácora", scattered.String(), nil)

	secs, err := f.r.PageSections(manual.DocID, manual.ID)
	if err != nil || len(secs) != 41 {
		t.Fatalf("secciones: %d %v", len(secs), err)
	}
	last := secs[40]

	hits, err := NewSearchRepository(f.db).Docs("replica lag", "o1", 10)
	if err != nil || len(hits) != 2 {
		t.Fatalf("aciertos: %+v %v", hits, err)
	}
	if hits[0].PageID != manual.ID || hits[0].SectionID != last.ID || hits[0].Section != "Réplica atrasada" {
		t.Fatalf("first: %q section %q (%s), want Manual › Réplica atrasada (%s)",
			hits[0].Title, hits[0].Section, hits[0].SectionID, last.ID)
	}
	if !strings.Contains(hits[0].Snippet, "**lag**") || strings.Contains(hits[0].Snippet, "relleno") {
		t.Fatalf("the snippet is not the section's: %q", hits[0].Snippet)
	}
	if hits[1].SectionID != "" {
		t.Fatalf("no section of Bitácora holds both words: %+v", hits[1])
	}

	if err := DropDocSectionSearch(f.db); err != nil {
		t.Fatal(err)
	}
	hits, err = NewSearchRepository(f.db).Docs("replica lag", "o1", 10)
	if err != nil || len(hits) != 2 || hits[0].SectionID != "" || hits[0].Snippet == "" {
		t.Fatalf("without the section index: %+v %v", hits, err)
	}
	if err := EnsureSearchIndexes(f.db); err != nil {
		t.Fatal(err)
	}
	hits, err = NewSearchRepository(f.db).Docs("replica lag", "o1", 10)
	if err != nil || len(hits) != 2 || hits[0].SectionID != last.ID {
		t.Fatalf("the index again did not fill the old sections: %+v %v", hits, err)
	}
}

// Una búsqueda fallida se guarda y lo de más de 90 días se poda. Roturas que
// detecta: no guardarla, guardar la consulta entera sin cortar, no podar, o
// podar lo reciente.
func TestASearchMissIsKeptForNinetyDays(t *testing.T) {
	f := newPagesFixture(t, "o1")
	if err := f.db.AutoMigrate(&domain.SearchMiss{}); err != nil {
		t.Fatal(err)
	}
	s := NewSearchRepository(f.db)
	vieja := domain.SearchMiss{ID: "old", UserID: "u", Query: "vieja", CreatedAt: time.Now().AddDate(0, 0, -91)}
	reciente := domain.SearchMiss{ID: "new", UserID: "u", Query: "reciente", CreatedAt: time.Now().AddDate(0, 0, -89)}
	f.db.Create(&vieja)
	f.db.Create(&reciente)
	// 199 letras y una «ó» justo en el corte: por bytes saldría UTF-8 roto.
	if err := s.RecordMiss("u", "o1", "cómo despliego "+strings.Repeat("x", 184)+"óóó", domain.MissNone); err != nil {
		t.Fatal(err)
	}
	var left []domain.SearchMiss
	f.db.Order("created_at").Find(&left)
	if len(left) != 2 || left[0].ID != "new" || !strings.HasPrefix(left[1].Query, "cómo despliego") || len([]rune(left[1].Query)) != 200 {
		t.Fatalf("quedan: %+v", left)
	}
}

// El fragmento sólo marca lo encontrado. Roturas que detecta: volver a
// `StartSel=**` (se cruza con la negrita del documento), o no pasar el
// fragmento por `CleanSnippet` (llegan las marcas crudas ⟦ ⟧).
func TestASnippetDoesNotMixTheDocsBoldWithTheMatch(t *testing.T) {
	f := newPagesFixture(t, "o1")
	f.page(t, "o1", "Pagos", "| **Cancelados** | **407 de 412** | la flota de agentes |", nil)
	hits, err := NewSearchRepository(f.db).Docs("flota", "o1", 10)
	if err != nil || len(hits) != 1 {
		t.Fatalf("aciertos: %+v %v", hits, err)
	}
	s := hits[0].Snippet
	if !strings.Contains(s, "**flota**") || strings.Contains(s, "**407") || strings.Contains(s, "⟦") || strings.Count(s, "**") != 2 {
		t.Fatalf("fragmento: %q", s)
	}
}

// Lo que va entre `<` y `>` sale en el fragmento. Rotura que detecta: pasarle
// el cuerpo a `ts_headline` tal cual (toma `<número>` por una etiqueta HTML y
// la quita) o no devolver el carácter a `<`.
func TestASnippetKeepsWhatIsBetweenAngleBrackets(t *testing.T) {
	f := newPagesFixture(t, "o1")
	f.page(t, "o1", "Tareas", "Las tareas se nombran `clave-<número>` en cada commit.", nil)
	hits, err := NewSearchRepository(f.db).Docs("nombran", "o1", 10)
	if err != nil || len(hits) != 1 {
		t.Fatalf("aciertos: %+v %v", hits, err)
	}
	if s := hits[0].Snippet; !strings.Contains(s, "`clave-<número>`") || strings.Contains(s, domain.SnippetLT) {
		t.Fatalf("fragmento: %q", s)
	}
}

// Breakage caught: resolving another person's misses, another org's, the ones
// older than the window or the already resolved ones; and reading back the ones
// that were never resolved.
func TestASuccessfulSearchResolvesThePersonsRecentMisses(t *testing.T) {
	f := newPagesFixture(t, "o1")
	if err := f.db.AutoMigrate(&domain.SearchMiss{}); err != nil {
		t.Fatal(err)
	}
	s := NewSearchRepository(f.db)
	old := time.Now().Add(-time.Hour)
	for _, m := range []domain.SearchMiss{
		{ID: "mine", UserID: "u", OrgID: "o1", Query: "a"},
		{ID: "other-user", UserID: "v", OrgID: "o1", Query: "b"},
		{ID: "other-org", UserID: "u", OrgID: "o2", Query: "c"},
		{ID: "stale", UserID: "u", OrgID: "o1", Query: "d", CreatedAt: old},
	} {
		f.db.Create(&m)
	}
	hit := domain.SearchHit{Kind: domain.SearchDoc, ID: "d1", Title: "Soltar", Link: "/docs/d1"}
	if err := s.ResolveMisses("u", "o1", hit, domain.MissResolveWindow); err != nil {
		t.Fatal(err)
	}
	later := domain.SearchHit{Kind: domain.SearchDoc, ID: "d2"}
	if err := s.ResolveMisses("u", "o1", later, domain.MissResolveWindow); err != nil {
		t.Fatal(err)
	}
	got, err := s.ResolvedMisses("o1", false, time.Now().AddDate(0, 0, -2), 10)
	if err != nil || len(got) != 1 || got[0].ID != "mine" || got[0].ResolvedID != "d1" || got[0].ResolvedLink != "/docs/d1" {
		t.Fatalf("resolved: %+v %v", got, err)
	}
	if all, _ := s.ResolvedMisses("", false, time.Now().AddDate(0, 0, -2), 10); len(all) != 0 {
		t.Errorf("no org and not a superadmin reads: %+v", all)
	}
}
