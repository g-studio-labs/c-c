package service

import (
	"errors"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// «Pedir cambios», el otro veredicto de una revisión (command-and-control-616).
//
// De punta a punta contra Postgres: pedirlos los deja a la vista con su nota y
// contesta la revisión pedida; el aviso llega a quien la pidió; volver a pedir
// revisión o firmar los quita.
//
// Roturas que atrapa: no guardar la nota o no recortarla; dejar a la vista la
// revisión que el veredicto contesta; avisar a otro que a quien la pidió (o a
// nadie); que el mapa de contexto no lo cuente; que volver a pedir revisión o
// firmar no limpie los cambios pedidos.
func TestRequestedChangesStayUntilAReviewIsAskedAgainOrSigned(t *testing.T) {
	db, cleanup := reviewDB(t)
	defer cleanup()
	if err := db.AutoMigrate(&domain.DocPage{}); err != nil {
		t.Fatal(err)
	}
	campana := &captaAvisos{}
	svc := NewDocService(repository.NewDocRepository(db)).WithNotifier(campana)

	quien := "u-resp"
	if _, err := svc.Patch("org-1", domain.DocOwnerList, "list-1", "u-jose", domain.PatchDocRequest{MaintainerID: &quien}); err != nil {
		t.Fatal(err)
	}
	if _, err := svc.RequestReview("org-1", domain.DocOwnerList, "list-1", "u-agente", domain.ViaMCP,
		domain.ReviewRequest{Note: "Cambié la sección de correo."}); err != nil {
		t.Fatal(err)
	}
	campana.avisos = nil

	d, err := svc.RequestChanges("org-1", domain.DocOwnerList, "list-1", "u-jose",
		domain.ChangesRequest{Note: "  Falta el paso del DNS.  "})
	if err != nil {
		t.Fatal(err)
	}
	if d.ChangesRequestedAt == nil || d.ChangesRequestedBy != "u-jose" || d.ChangesRequestedByName == "" {
		t.Fatalf("los cambios pedidos no quedaron apuntados con quién: %+v", d)
	}
	if d.ChangesRequestNote != "Falta el paso del DNS." {
		t.Errorf("la nota es %q", d.ChangesRequestNote)
	}
	if d.ReviewRequestedAt != nil || d.ReviewRequestedBy != "" || d.ReviewRequestNote != "" {
		t.Errorf("el veredicto contesta la revisión pedida, y sigue a la vista: %+v", d)
	}

	// El aviso, sólo a quien pidió la revisión: es quien tiene que corregir.
	if len(campana.avisos) != 1 {
		t.Fatalf("tenía que llegar un aviso, llegaron %d: %+v", len(campana.avisos), campana.avisos)
	}
	a := campana.avisos[0]
	if a.UserID != "u-agente" || a.Kind != "doc:changes" || a.TitleKey != "notify.doc.changes" ||
		a.Body != "Falta el paso del DNS." || a.TitleArgs["doc"] != "Runbook de Koa" ||
		a.Link != "/tasks?doc=list:list-1" || a.Group != domain.DocGroup("list", "list-1") {
		t.Errorf("aviso mal formado: %+v", a)
	}

	// El mapa de contexto lo lee de la marca del índice.
	marcas, err := svc.HasDoc("org-1")
	if err != nil {
		t.Fatal(err)
	}
	m := marcas["list:list-1"].ChangesRequested
	if m == nil || m.Note != "Falta el paso del DNS." || m.ByName == "" {
		t.Errorf("el índice no dice que hay cambios pedidos: %+v", marcas["list:list-1"])
	}

	// Y la página los lleva también: es lo que lee quien abre una página suelta.
	docRow, _ := svc.Get(domain.DocOwnerList, "list-1")
	pg := &domain.DocPage{DocID: docRow.ID, OrgID: "org-1", Title: "Nereus", Rank: "0.5", Body: "# Nereus"}
	if err := db.Create(pg).Error; err != nil {
		t.Fatal(err)
	}
	vista, err := svc.GetPage(domain.DocOwnerList, "list-1", pg.ID)
	if err != nil {
		t.Fatal(err)
	}
	if vista.ChangesRequested == nil || vista.ChangesRequested.Note != "Falta el paso del DNS." || vista.ChangesRequested.ByName == "" {
		t.Errorf("la página no lleva los cambios pedidos: %+v", vista.ChangesRequested)
	}

	// Volver a pedir revisión los da por contestados.
	if _, err := svc.RequestReview("org-1", domain.DocOwnerList, "list-1", "u-agente", domain.ViaMCP,
		domain.ReviewRequest{Note: "Ya está el DNS."}); err != nil {
		t.Fatal(err)
	}
	otra, _ := svc.Get(domain.DocOwnerList, "list-1")
	if otra.ChangesRequestedAt != nil || otra.ChangesRequestedBy != "" || otra.ChangesRequestNote != "" {
		t.Errorf("pedir revisión otra vez tenía que quitar los cambios pedidos: %+v", otra)
	}

	// Y firmar también.
	if _, err := svc.RequestChanges("org-1", domain.DocOwnerList, "list-1", "u-jose",
		domain.ChangesRequest{Note: "Y el de correo."}); err != nil {
		t.Fatal(err)
	}
	si := true
	if _, err := svc.Patch("org-1", domain.DocOwnerList, "list-1", "u-jose", domain.PatchDocRequest{Reviewed: &si}); err != nil {
		t.Fatal(err)
	}
	firmado, _ := svc.Get(domain.DocOwnerList, "list-1")
	if firmado.ChangesRequestedAt != nil || firmado.ChangesRequestNote != "" {
		t.Errorf("firmar tenía que quitar los cambios pedidos: %+v", firmado)
	}
}

// Sin revisión pedida, el aviso va al responsable; nunca a quien los pide; y
// sin nota no hay veredicto.
//
// Roturas que atrapa: perder el aviso cuando nadie pidió la revisión; avisarse
// a uno mismo; aceptar un «corrige» sin decir qué (sólo espacios incluidos).
func TestRequestedChangesGoToTheMaintainerAndNeedANote(t *testing.T) {
	db, cleanup := reviewDB(t)
	defer cleanup()
	campana := &captaAvisos{}
	svc := NewDocService(repository.NewDocRepository(db)).WithNotifier(campana)

	quien := "u-resp"
	if _, err := svc.Patch("org-1", domain.DocOwnerList, "list-1", "u-jose", domain.PatchDocRequest{MaintainerID: &quien}); err != nil {
		t.Fatal(err)
	}

	if _, err := svc.RequestChanges("org-1", domain.DocOwnerList, "list-1", "u-jose",
		domain.ChangesRequest{Note: "   "}); !errors.Is(err, ErrChangesNeedANote) {
		t.Errorf("sin nota tenía que negarse, salió %v", err)
	}
	if d, _ := svc.Get(domain.DocOwnerList, "list-1"); d.ChangesRequestedAt != nil {
		t.Errorf("negarse no deja nada apuntado: %+v", d)
	}

	if _, err := svc.RequestChanges("org-1", domain.DocOwnerList, "list-1", "u-jose",
		domain.ChangesRequest{Note: "Falta el dueño de la base."}); err != nil {
		t.Fatal(err)
	}
	if len(campana.avisos) != 1 || campana.avisos[0].UserID != "u-resp" {
		t.Errorf("sin revisión pedida, el aviso es del responsable: %+v", campana.avisos)
	}

	// El responsable pide cambios en su propio doc: nadie a quien avisar.
	campana.avisos = nil
	if _, err := svc.RequestChanges("org-1", domain.DocOwnerList, "list-1", "u-resp",
		domain.ChangesRequest{Note: "Me lo apunto."}); err != nil {
		t.Fatal(err)
	}
	if len(campana.avisos) != 0 {
		t.Errorf("nadie se avisa a sí mismo: %+v", campana.avisos)
	}
}

// Un documento sin texto, sin responsable y sin línea fijada, pero con cambios
// pedidos, sale en el mapa de contexto, con el nombre de quien los pidió.
//
// Roturas que atrapa: esconderlo del mapa por estar vacío; no resolver el nombre
// de quien pidió en la consulta de nombres (sale vacío).
func TestRequestedChangesShowEvenOnAnEmptyDoc(t *testing.T) {
	db, cleanup := reviewDB(t)
	defer cleanup()
	svc := NewDocService(repository.NewDocRepository(db))
	if _, err := svc.RequestChanges("org-1", domain.DocOwnerList, "list-9", "u-jose",
		domain.ChangesRequest{Note: "Está vacío."}); err != nil {
		t.Fatal(err)
	}
	marcas, err := svc.HasDoc("org-1")
	if err != nil {
		t.Fatal(err)
	}
	m, ok := marcas["list:list-9"]
	if !ok || m.ChangesRequested == nil {
		t.Fatalf("el doc vacío con cambios pedidos no sale en el mapa: %+v", marcas)
	}
	if m.ChangesRequested.Note != "Está vacío." || m.ChangesRequested.ByName == "" {
		t.Errorf("faltan la nota o el nombre: %+v", m.ChangesRequested)
	}
}
