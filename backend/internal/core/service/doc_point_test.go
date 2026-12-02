package service

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// Responder a una página compartida (command-and-control-577, plan v2 P3).
// Todas con Postgres de verdad: sin DB_HOST se saltan.

const proposal = `# Propuesta

| # | Página | Título |
|---|---|---|
| [[1.1 aprobar]] | Inicio | Cirugía en Mérida |
| [[1.2 aprobar]] | Blog | Rinoplastia |

## [[2 elegir:A,B]] Portada

A o B.

- [[3 dato]] ¿Qué foto va en la portada?
`

func respondKey(n int) string { return strings.Repeat(string(rune('a'+n)), 43) }

// respondShare: un enlace de responder a la página, que ve lo suyo o la página.
func (f *shareFixture) respondShare(t *testing.T, p *domain.DocPage, sees, audience string) *domain.DocShareResponse {
	t.Helper()
	doc, err := f.docs.FindByID(p.DocID)
	if err != nil {
		t.Fatal(err)
	}
	sh, err := f.svc.CreateWith(doc, p.ID, "u-host", domain.CreateDocShareRequest{
		TTLHours: 168, Mode: domain.DocShareModeRespond, Sees: sees, Audience: audience,
		Roster: []string{"Ana", "Pato"},
	})
	if err != nil {
		t.Fatal(err)
	}
	return sh
}

func (f *shareFixture) save(t *testing.T, p *domain.DocPage, body string) *domain.DocPage {
	t.Helper()
	fresh, err := f.docs.FindPage(p.DocID, p.ID)
	if err != nil {
		t.Fatal(err)
	}
	ds := NewDocService(f.docs)
	out, err := ds.SavePage(domain.DocOwnerList, f.list.ID, p.ID,
		domain.SaveDocPageRequest{Body: &body, BaseHash: &fresh.BodyHash}, "u-author")
	if err != nil {
		t.Fatal(err)
	}
	return out
}

func (f *shareFixture) answer(t *testing.T, link string, key int, a domain.PointAnswer) *domain.PublicPointMessage {
	t.Helper()
	out, err := f.svc.Respond(link, respondKey(key), a, 0, nil)
	if err != nil {
		t.Fatalf("answer %+v: %v", a, err)
	}
	return out
}

func pointErrCode(err error) string {
	if pe, ok := domain.AsPointError(err); ok {
		return pe.Code
	}
	return ""
}

func (f *shareFixture) registry(t *testing.T, pageID string) map[string]domain.DocPagePoint {
	t.Helper()
	rows, err := repository.NewDocPointRepository(f.db).Points([]string{pageID})
	if err != nil {
		t.Fatal(err)
	}
	out := map[string]domain.DocPagePoint{}
	for _, r := range rows {
		out[r.PointID] = r
	}
	return out
}

// Un punto que se borra del cuerpo con respuestas no las pierde: queda
// retirado con su último texto, se sigue viendo en el enlace, y si su id
// vuelve se des-retira **la misma fila**, con sus respuestas.
//
// Roturas que atrapa: borrar las filas del registro que ya no están; crear
// una fila nueva al volver; esconder un retirado que tiene respuestas.
func TestARetiredPointKeepsItsAnswersAndComesBackWithItsId(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	sh := f.respondShare(t, p, domain.DocShareSeesLink, "")
	f.answer(t, sh.Link, 0, domain.PointAnswer{PageID: p.ID, Point: "1.2", Name: "Ana", Verdict: strp("approve"), BaseHash: p.BodyHash})
	first := f.registry(t, p.ID)["1.2"].FirstSeenAt

	without := strings.Replace(proposal, "| [[1.2 aprobar]] | Blog | Rinoplastia |\n", "", 1)
	f.save(t, p, without)
	reg := f.registry(t, p.ID)
	if r, ok := reg["1.2"]; !ok || r.RetiredAt == nil || r.Text == "" {
		t.Fatalf("1.2 was not kept as retired with its text: %+v (present %v)", r, ok)
	}
	got, err := f.svc.Public(sh.Link, respondKey(0))
	if err != nil {
		t.Fatal(err)
	}
	var retired *domain.PublicPoint
	for i, pt := range got.Pages[0].Points {
		if pt.ID == "1.2" {
			retired = &got.Pages[0].Points[i]
		}
	}
	if retired == nil || !retired.Retired || retired.Consensus.State != domain.ConsensusApproved {
		t.Fatalf("the retired point with an answer is not shown as such: %+v", retired)
	}

	f.save(t, p, proposal)
	back := f.registry(t, p.ID)["1.2"]
	if back.RetiredAt != nil || !back.FirstSeenAt.Equal(first) {
		t.Fatalf("1.2 came back as another row or still retired: %+v (first seen %v)", back, first)
	}
	got, _ = f.svc.Public(sh.Link, respondKey(0))
	if len(got.Messages) != 1 || got.Messages[0].Point != "1.2" {
		t.Fatalf("the answer did not stay with 1.2: %+v", got.Messages)
	}
}

// Si la sincronización del registro falla, el cuerpo **no** se guarda: van en
// la misma transacción.
//
// Rotura que atrapa: sincronizar después de confirmar el guardado, o tragarse
// el error como hacen las secciones.
func TestSavingThePageSyncsThePointsInTheSameTransaction(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", "nada", nil)
	if err := f.db.Exec(`ALTER TABLE doc_page_points ADD CONSTRAINT no_two CHECK (point_id <> '2')`).Error; err != nil {
		t.Fatal(err)
	}
	body := proposal
	ds := NewDocService(f.docs)
	if _, err := ds.SavePage(domain.DocOwnerList, f.list.ID, p.ID,
		domain.SaveDocPageRequest{Body: &body, BaseHash: &p.BodyHash}, "u-author"); err == nil {
		t.Fatal("the save went through although the registry could not be written")
	}
	fresh, _ := f.docs.FindPage(p.DocID, p.ID)
	if fresh.Body != "nada" {
		t.Fatalf("the body was saved without its points: %q", fresh.Body)
	}
	if n := len(f.registry(t, p.ID)); n != 0 {
		t.Fatalf("half a registry was left: %d", n)
	}
	// Y lo mismo al añadir al final.
	if _, err := ds.AppendPage(domain.DocOwnerList, f.list.ID, p.ID, "## [[2 elegir:A,B]] Otra", "u-author"); err == nil {
		t.Fatal("the append went through although the registry could not be written")
	}
	if fresh, _ := f.docs.FindPage(p.DocID, p.ID); fresh.Body != "nada" {
		t.Fatalf("the append was saved without its points: %q", fresh.Body)
	}
}

// Una respuesta enviada contra una versión vieja de la página se acepta, se
// pega a su punto por el id aunque el punto se haya movido de sitio, y queda
// marcada.
//
// Roturas que atrapa: rechazar por el `baseHash`; resolver el punto por su
// posición; fiarse del hash que manda el cliente.
func TestAnAnswerAgainstAnOldVersionSticksToItsPoint(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	sh := f.respondShare(t, p, domain.DocShareSeesLink, "")
	old := p.BodyHash
	// El agente mueve la 1.2 arriba y cambia el texto de la 1.1.
	moved := strings.Replace(strings.Replace(proposal,
		"| [[1.2 aprobar]] | Blog | Rinoplastia |\n", "", 1),
		"| [[1.1 aprobar]] | Inicio | Cirugía en Mérida |\n",
		"| [[1.2 aprobar]] | Blog | Rinoplastia |\n| [[1.1 aprobar]] | Inicio | Cirugía estética en Mérida |\n", 1)
	f.save(t, p, moved)

	out := f.answer(t, sh.Link, 0, domain.PointAnswer{PageID: p.ID, Point: "1.2", Name: "Ana", Verdict: strp("approve"), BaseHash: old})
	if out.Point != "1.2" || !out.Stale {
		t.Fatalf("the late answer did not stick to 1.2 marked stale: %+v", out)
	}
	var m domain.DocPointMessage
	f.db.First(&m, "id = ?", out.ID)
	if m.PointHash != f.registry(t, p.ID)["1.2"].Hash {
		t.Fatalf("the point hash is not the registry's: %q", m.PointHash)
	}
	fresh, _ := f.docs.FindPage(p.DocID, p.ID)
	cur := f.answer(t, sh.Link, 1, domain.PointAnswer{PageID: p.ID, Point: "1.1", Name: "Pato", Verdict: strp("reject"), BaseHash: fresh.BodyHash})
	if cur.Stale {
		t.Fatalf("an answer against the current version is marked stale: %+v", cur)
	}
}

// Un id que nunca existió es 422 con su motivo; uno retirado se acepta.
func TestAnUnknownPointIs422AndARetiredOneIsAccepted(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	sh := f.respondShare(t, p, domain.DocShareSeesLink, "")
	_, err := f.svc.Respond(sh.Link, respondKey(0), domain.PointAnswer{PageID: p.ID, Point: "9.9", Name: "Ana", Verdict: strp("approve")}, 0, nil)
	if pointErrCode(err) != domain.PointErrUnknown {
		t.Fatalf("an unknown point: %v", err)
	}
	f.save(t, p, strings.Replace(proposal, "- [[3 dato]] ¿Qué foto va en la portada?\n", "", 1))
	f.answer(t, sh.Link, 0, domain.PointAnswer{PageID: p.ID, Point: "3", Name: "Ana", Body: strp("la del faro")})
	// Una página que no es del árbol contesta lo mismo que un enlace malo.
	other := f.page(t, f.list, "Otra", proposal, nil)
	if _, err := f.svc.Respond(sh.Link, respondKey(0), domain.PointAnswer{PageID: other.ID, Point: "1.1", Name: "Ana", Verdict: strp("approve")}, 0, nil); !errors.Is(err, ErrDocShareInvalid) {
		t.Fatalf("a page outside the tree: %v", err)
	}
}

// Los números no tienen huecos ni se confirman al revés aunque lleguen veinte
// respuestas a la vez: quien lee con `since` en mitad no se salta ninguna.
//
// Rotura que atrapa: cambiar el `FOR UPDATE` por un `max()+1` sin bloqueo
// (chocan en el índice único y se pierden) o por un número que salta.
func TestTheSeqHasNoGapsUnderConcurrentAnswers(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	sh := f.respondShare(t, p, domain.DocShareSeesPage, "")
	const n = 20
	var wg sync.WaitGroup
	errs := make(chan error, n)
	mid := make(chan int64, 1)
	for i := 0; i < n; i++ {
		wg.Add(1)
		go func(i int) {
			defer wg.Done()
			_, err := f.svc.Respond(sh.Link, respondKey(i), domain.PointAnswer{
				PageID: p.ID, Point: "1.1", Name: "Persona", Verdict: strp("approve"), BaseHash: p.BodyHash}, 0, nil)
			errs <- err
			if i == n/2 {
				a, _ := f.svc.Activity(sh.Link, "", 0)
				if a != nil {
					mid <- a.Cursor
				}
			}
		}(i)
	}
	wg.Wait()
	close(errs)
	for err := range errs {
		if err != nil {
			t.Fatalf("a concurrent answer failed: %v", err)
		}
	}
	cursor := <-mid
	before, _ := f.svc.Activity(sh.Link, "", 0)
	after, _ := f.svc.Activity(sh.Link, "", cursor)
	seen := map[int64]bool{}
	for i, m := range before.Messages {
		if m.Seq != int64(i+1) {
			t.Fatalf("seq %d at position %d: there is a gap", m.Seq, i)
		}
	}
	for _, m := range after.Messages {
		seen[m.Seq] = true
	}
	for s := cursor + 1; s <= n; s++ {
		if !seen[s] {
			t.Errorf("reading from %d missed %d", cursor, s)
		}
	}
	if len(before.Messages) != n || before.Cursor != n {
		t.Fatalf("%d messages, cursor %d", len(before.Messages), before.Cursor)
	}
}

func walkJSON(v any, visit func(key string, val any)) {
	switch x := v.(type) {
	case map[string]any:
		for k, val := range x {
			visit(k, val)
			walkJSON(val, visit)
		}
	case []any:
		for _, val := range x {
			walkJSON(val, visit)
		}
	}
}

func publicJSON(t *testing.T, v any) (string, map[string]bool) {
	t.Helper()
	raw, err := json.Marshal(v)
	if err != nil {
		t.Fatal(err)
	}
	var tree any
	_ = json.Unmarshal(raw, &tree)
	keys := map[string]bool{}
	walkJSON(tree, func(k string, _ any) { keys[k] = true })
	return string(raw), keys
}

// El destino oculto y el sha no salen nunca por la puerta pública: ni en el
// árbol, ni en el sondeo, ni en lo que devuelve contestar.
//
// Rotura que atrapa: añadir `target` o `appliedSha` a una vista pública.
func TestTheHiddenTargetNeverReachesThePublic(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	const target = "src/content/blog/rino.md-seoTitle"
	ds := NewDocService(f.docs)
	body := proposal
	if _, err := ds.SavePage(domain.DocOwnerList, f.list.ID, p.ID, domain.SaveDocPageRequest{
		Body: &body, BaseHash: &p.BodyHash, PointTargets: map[string]string{"1.2": target}}, "u-author"); err != nil {
		t.Fatal(err)
	}
	if got := f.registry(t, p.ID)["1.2"].Target; got == nil || *got != target {
		t.Fatalf("the target was not stored: %v", got)
	}
	f.db.Model(&domain.DocPagePoint{}).Where("page_id = ? AND point_id = ?", p.ID, "1.2").
		Updates(map[string]any{"status": "applied", "applied_sha": "c0ffee1234"})
	sh := f.respondShare(t, p, domain.DocShareSeesLink, "")
	ans := f.answer(t, sh.Link, 0, domain.PointAnswer{PageID: p.ID, Point: "1.2", Name: "Ana", Verdict: strp("approve")})
	pub, _ := f.svc.Public(sh.Link, respondKey(0))
	act, _ := f.svc.Activity(sh.Link, respondKey(0), 0)
	for name, v := range map[string]any{"Public": pub, "Activity": act, "Respond": ans} {
		raw, keys := publicJSON(t, v)
		if keys["target"] || keys["appliedSha"] || strings.Contains(raw, "rino.md") || strings.Contains(raw, "c0ffee") {
			t.Errorf("%s carries the hidden target or the sha: %s", name, raw)
		}
	}
}

// Lo que sale por la puerta pública no lleva ni organización, ni documento,
// ni enlace, ni quién responde, ni usuario.
func TestPublicAnswersCarryNoInternalIds(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	sh := f.respondShare(t, p, domain.DocShareSeesPage, "")
	ans := f.answer(t, sh.Link, 0, domain.PointAnswer{PageID: p.ID, Point: "1.1", Name: "Ana", Verdict: strp("approve")})
	member := "u-member-1"
	f.db.Create(&domain.DocPointMessage{ID: "00000000-0000-0000-0000-00000000aaaa", OrgID: shareOrg, DocID: p.DocID,
		PageID: p.ID, PointID: "1.1", Seq: 99, AuthorUserID: &member, Body: strp("¿seguro?"), NameAtTime: "Jose"})
	var responder domain.DocShareResponder
	f.db.First(&responder)
	pub, _ := f.svc.Public(sh.Link, respondKey(0))
	act, _ := f.svc.Activity(sh.Link, respondKey(0), 0)
	for name, v := range map[string]any{"Public": pub, "Activity": act, "Respond": ans} {
		raw, keys := publicJSON(t, v)
		for _, k := range []string{"orgId", "docId", "shareId", "responderId", "authorUserId", "createdBy"} {
			if keys[k] {
				t.Errorf("%s carries %s", name, k)
			}
		}
		for what, id := range map[string]string{"org": shareOrg, "doc": p.DocID, "share": sh.ID,
			"responder": responder.ID, "member": member, "sharer": "u-host"} {
			if strings.Contains(raw, id) {
				t.Errorf("%s carries the %s id", name, what)
			}
		}
	}
	if len(pub.Messages) != 2 || !pub.Messages[1].Team || pub.Messages[0].Team {
		t.Fatalf("the member message is not marked as the team's: %+v", pub.Messages)
	}
}

// Un enlace que ve lo suyo no ve lo que contestó la otra audiencia, ni en los
// mensajes ni en el recuento; sí lo del equipo.
func TestALinkThatSeesItsOwnDoesNotSeeTheOtherAudience(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	team := f.respondShare(t, p, domain.DocShareSeesPage, "Equipo Demo")
	client := f.respondShare(t, p, domain.DocShareSeesLink, "Dra. Demo")
	f.answer(t, team.Link, 0, domain.PointAnswer{PageID: p.ID, Point: "1.1", Name: "Pato", Verdict: strp("reject"), Body: strp("debate interno")})
	f.answer(t, client.Link, 1, domain.PointAnswer{PageID: p.ID, Point: "1.1", Name: "Dra. Demo", Verdict: strp("approve")})
	member := "u-member-1"
	f.db.Create(&domain.DocPointMessage{ID: "00000000-0000-0000-0000-00000000bbbb", OrgID: shareOrg, DocID: p.DocID,
		PageID: p.ID, PointID: "1.1", Seq: 50, AuthorUserID: &member, Body: strp("lo vemos"), NameAtTime: "Jose"})

	got, _ := f.svc.Public(client.Link, respondKey(1))
	raw, _ := json.Marshal(got)
	for _, m := range got.Messages {
		if m.Name == "Pato" {
			t.Fatalf("the client link sees the team's answers: %+v", m)
		}
	}
	if strings.Contains(string(raw), "debate interno") {
		t.Fatalf("the client link sees the team's answers: %s", raw)
	}
	if len(got.Messages) != 2 || !strings.Contains(string(raw), "lo vemos") {
		t.Fatalf("the client link does not see its own and the team's: %+v", got.Messages)
	}
	if c := got.Pages[0].Points[0].Consensus; c.State != domain.ConsensusApproved || len(c.Votes) != 1 {
		t.Fatalf("the client's consensus counts a vote it cannot see: %+v", c)
	}
	act, _ := f.svc.Activity(client.Link, respondKey(1), 0)
	if raw, _ := json.Marshal(act); strings.Contains(string(raw), "debate interno") {
		t.Fatalf("the client's poll sees the team's answers: %s", raw)
	}
}

// Un enlace que ve la página ve lo de todas las audiencias.
func TestALinkThatSeesThePageSeesAllAudiences(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	team := f.respondShare(t, p, domain.DocShareSeesPage, "Equipo Demo")
	client := f.respondShare(t, p, domain.DocShareSeesLink, "Dra. Demo")
	f.answer(t, team.Link, 0, domain.PointAnswer{PageID: p.ID, Point: "1.1", Name: "Pato", Verdict: strp("reject")})
	f.answer(t, client.Link, 1, domain.PointAnswer{PageID: p.ID, Point: "1.1", Name: "Dra. Demo", Verdict: strp("approve")})
	got, _ := f.svc.Public(team.Link, respondKey(0))
	if len(got.Messages) != 2 {
		t.Fatalf("the team link does not see the client: %+v", got.Messages)
	}
	if c := got.Pages[0].Points[0].Consensus; c.State != domain.ConsensusDisagreement {
		t.Fatalf("Pato no and the client yes is not a disagreement: %+v", c)
	}
	if !got.Messages[0].Mine || got.Messages[1].Mine {
		t.Fatalf("mine is not who is looking: %+v", got.Messages)
	}
}

// El fichero de una respuesta sólo se abre con un enlace que ve su mensaje.
func TestAMessageAttachmentOpensOnlyWhereItsMessageIsVisible(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	team := f.respondShare(t, p, domain.DocShareSeesPage, "Equipo")
	client := f.respondShare(t, p, domain.DocShareSeesLink, "Cliente")
	other := f.respondShare(t, p, domain.DocShareSeesLink, "Otro")
	upload := func(docID string) (*StoredFile, error) {
		return &StoredFile{Path: "docs/" + docID + "/responses/x.jpg", FileName: "faro.jpg", ContentType: "image/jpeg", Bytes: 10}, nil
	}
	out, err := f.svc.Respond(client.Link, respondKey(1), domain.PointAnswer{PageID: p.ID, Point: "3", Name: "Dr."}, 10, upload)
	if err != nil {
		t.Fatal(err)
	}
	if out.Attachment == nil || out.Attachment.FileName != "faro.jpg" {
		t.Fatalf("the answer has no attachment: %+v", out)
	}
	if _, err := f.svc.PublicMessageAttachment(client.Link, out.ID, 0); err != nil {
		t.Errorf("its own link: %v", err)
	}
	if _, err := f.svc.PublicMessageAttachment(team.Link, out.ID, 0); err != nil {
		t.Errorf("a link that sees the page: %v", err)
	}
	if _, err := f.svc.PublicMessageAttachment(other.Link, out.ID, 0); !errors.Is(err, ErrDocShareInvalid) {
		t.Errorf("another audience opens it: %v", err)
	}
	if _, err := f.svc.PublicMessageAttachment(client.Link, "00000000-0000-0000-0000-000000000000", 0); !errors.Is(err, ErrDocShareInvalid) {
		t.Errorf("an unknown message: %v", err)
	}
	if _, err := f.svc.PublicMessageAttachment(client.Link, out.ID, 1); !errors.Is(err, ErrDocShareInvalid) {
		t.Errorf("a file past the last one: %v", err)
	}
	// El comentario general de la página sigue sin fichero, y no se sube.
	called := false
	_, err = f.svc.Respond(client.Link, respondKey(1), domain.PointAnswer{PageID: p.ID, Name: "Dr.", Body: strp("bien")}, 10,
		func(string) (*StoredFile, error) { called = true; return nil, nil })
	if pointErrCode(err) != domain.PointErrFieldNotAllowed || called {
		t.Errorf("a file on the general comment: %v (uploaded %v)", err, called)
	}
}

func fakeUpload(name string, discarded *int) Uploader {
	return func(docID string) (*StoredFile, error) {
		return &StoredFile{Path: "docs/" + docID + "/responses/" + name, FileName: name, ContentType: "image/jpeg", Bytes: 10,
			Discard: func() {
				if discarded != nil {
					*discarded++
				}
			}}, nil
	}
}

// P13: un sí con fotos. Cualquier punto admite ficheros (aquí uno de aprobar
// y uno de elegir), varios por respuesta, en el orden en que llegaron; el
// dueño los ve todos con su ruta, y un mensaje de antes (con el fichero en
// las columnas viejas) se sigue leyendo como uno.
//
// Roturas que atrapa: volver a negar el fichero en aprobar o elegir; guardar
// sólo el primero; perder el orden; dejar de leer el fichero de un mensaje
// viejo.
func TestAnAnswerCarriesSeveralFilesOnAnyPointAndAnOldOneStillReads(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	sh := f.respondShare(t, p, domain.DocShareSeesLink, "Equipo")
	out, err := f.svc.Respond(sh.Link, respondKey(0),
		domain.PointAnswer{PageID: p.ID, Point: "1.1", Name: "Ana", Verdict: strp("approve"), Body: strp("con nuestra foto")}, 30,
		fakeUpload("a.jpg", nil), fakeUpload("b.jpg", nil), fakeUpload("c.jpg", nil))
	if err != nil {
		t.Fatal(err)
	}
	if len(out.Attachments) != 3 || out.Attachments[0].FileName != "a.jpg" || out.Attachments[2].FileName != "c.jpg" ||
		out.Attachment == nil || out.Attachment.FileName != "a.jpg" || out.Attachments[0].URL != "" {
		t.Fatalf("the answer's files: %+v / %+v", out.Attachments, out.Attachment)
	}
	for n, want := range []string{"a.jpg", "b.jpg", "c.jpg"} {
		file, err := f.svc.PublicMessageAttachment(sh.Link, out.ID, n)
		if err != nil || !strings.HasSuffix(file.Path, "/"+want) {
			t.Errorf("file %d: %+v %v", n, file, err)
		}
		if _, member, err := f.svc.MemberMessageAttachment(out.ID, n); err != nil || member.FileName != want {
			t.Errorf("member file %d: %+v %v", n, member, err)
		}
	}
	if _, err := f.svc.Respond(sh.Link, respondKey(0),
		domain.PointAnswer{PageID: p.ID, Point: "2", Name: "Ana", Choice: strp("A")}, 10, fakeUpload("d.jpg", nil)); err != nil {
		t.Fatalf("a file on a choose point: %v", err)
	}

	old := &domain.DocPointMessage{ID: "11111111-1111-1111-1111-111111111111", Seq: 100, OrgID: p.OrgID, DocID: p.DocID, PageID: p.ID, PointID: "3", ShareID: &sh.ID,
		ResponderID: strp("legacy"), NameAtTime: "Pato", AttachmentPath: strp("docs/x/responses/old.pdf"),
		AttachmentName: strp("old.pdf"), AttachmentContentType: strp("application/pdf"), AttachmentBytes: 7}
	if err := f.db.Create(old).Error; err != nil {
		t.Fatal(err)
	}
	if file, err := f.svc.PublicMessageAttachment(sh.Link, old.ID, 0); err != nil || file.Path != "docs/x/responses/old.pdf" || file.ContentType != "application/pdf" {
		t.Errorf("the old message's file: %+v %v", file, err)
	}
	pts, err := f.svc.MemberPoints(f.docOf(t, p), p.ID, 0, false, "")
	if err != nil {
		t.Fatal(err)
	}
	seen := map[string][]domain.PointAttachment{}
	for _, pt := range pts.Points {
		for _, m := range pt.Messages {
			if len(m.Attachments) > 0 {
				seen[pt.ID] = m.Attachments
			}
		}
	}
	if got := seen["1.1"]; len(got) != 3 || got[1].URL != "/api/v1/doc-point-messages/"+out.ID+"/attachments/1" {
		t.Errorf("the owner sees: %+v", got)
	}
	if got := seen["3"]; len(got) != 1 || got[0].FileName != "old.pdf" || got[0].URL != "/api/v1/doc-point-messages/"+old.ID+"/attachments/0" {
		t.Errorf("the owner sees the old file: %+v", got)
	}
}

// Todo o nada: si el segundo fichero no sube, el primero se borra, el tercero
// no se intenta y no queda mensaje.
//
// Rotura que atrapa: guardar el mensaje con los que subieron, o dejarlos
// huérfanos en el almacén.
func TestAFailedUploadTakesTheOthersWithIt(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	sh := f.respondShare(t, p, domain.DocShareSeesLink, "")
	discarded, third := 0, false
	_, err := f.svc.Respond(sh.Link, respondKey(0), domain.PointAnswer{PageID: p.ID, Point: "3", Name: "Ana"}, 30,
		fakeUpload("a.jpg", &discarded),
		func(string) (*StoredFile, error) { return nil, &domain.PointError{Code: "file-rejected", Reason: "no"} },
		func(string) (*StoredFile, error) { third = true; return nil, nil })
	if pointErrCode(err) != "file-rejected" || discarded != 1 || third {
		t.Fatalf("a failed upload: %v (deleted %d, third tried %v)", err, discarded, third)
	}
	var n int64
	f.db.Model(&domain.DocPointMessage{}).Count(&n)
	if n != 0 {
		t.Fatalf("%d messages were stored", n)
	}
}

// Más de ocho ficheros no entran, y no se sube ninguno.
func TestNineFilesAreRefusedBeforeUploading(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	sh := f.respondShare(t, p, domain.DocShareSeesLink, "")
	uploaded := 0
	ups := make([]Uploader, domain.MaxAnswerFiles+1)
	for i := range ups {
		ups[i] = func(string) (*StoredFile, error) { uploaded++; return &StoredFile{Path: "x", Bytes: 1}, nil }
	}
	_, err := f.svc.Respond(sh.Link, respondKey(0), domain.PointAnswer{PageID: p.ID, Point: "3", Name: "Ana"}, 9, ups...)
	if pointErrCode(err) != "too-many-files" || uploaded != 0 {
		t.Fatalf("nine files: %v (uploaded %d)", err, uploaded)
	}
	if _, err := f.svc.Respond(sh.Link, respondKey(0), domain.PointAnswer{PageID: p.ID, Point: "3", Name: "Ana"}, 8, ups[1:]...); err != nil {
		t.Fatalf("eight files: %v", err)
	}
}

// El tope de ficheros por hora se cuenta en la base, de la IP en el enlace y
// del enlace entero, así que vale igual con dos réplicas; pasada la hora,
// vuelve a dejar. Y el de por vida cuenta ficheros, no mensajes.
//
// Roturas que atrapa: contar por mensaje y no por fichero; no mirar la IP;
// una ventana que no caduca; contar sólo la columna vieja.
//
// Va con el reloj del fixture: con `time.Now()` el enlace, creado con ese
// reloj, caducó el 1-dic-2026 y la prueba se puso roja sola (630).
func TestTheHourlyFileCapIsCountedInTheDatabase(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	sh := f.respondShare(t, p, domain.DocShareSeesLink, "")
	defer func(a, b, c int64) { shareIPMaxFilesPerHour, shareMaxFilesPerHour, shareMaxAttachments = a, b, c }(
		shareIPMaxFilesPerHour, shareMaxFilesPerHour, shareMaxAttachments)
	shareIPMaxFilesPerHour, shareMaxFilesPerHour = 3, 5
	send := func(key int, ip string, files int) (bool, error) {
		uploaded := false
		ups := make([]Uploader, files)
		for i := range ups {
			ups[i] = func(docID string) (*StoredFile, error) {
				uploaded = true
				return &StoredFile{Path: "docs/" + docID + "/responses/r.jpg", FileName: "r.jpg", ContentType: "image/jpeg", Bytes: 1}, nil
			}
		}
		_, err := f.svc.Respond(sh.Link, respondKey(key), domain.PointAnswer{PageID: p.ID, Point: "3", Name: "Ana", ClientIP: ip}, int64(files), ups...)
		return uploaded, err
	}
	if _, err := send(0, "203.0.113.1", 2); err != nil {
		t.Fatal(err)
	}
	if up, err := send(1, "203.0.113.1", 2); !errors.Is(err, ErrDocShareUploadRate) || up {
		t.Fatalf("a fourth file from the same IP in the hour: %v (uploaded %v)", err, up)
	}
	if _, err := send(1, "203.0.113.2", 3); err != nil {
		t.Fatalf("another IP: %v", err)
	}
	if up, err := send(2, "203.0.113.3", 1); !errors.Is(err, ErrDocShareUploadRate) || up {
		t.Fatalf("a sixth file on the link in the hour: %v (uploaded %v)", err, up)
	}
	f.clock = f.clock.Add(61 * time.Minute)
	if _, err := send(2, "203.0.113.1", 3); err != nil {
		t.Fatalf("after the hour: %v", err)
	}
	shareIPMaxFilesPerHour, shareMaxFilesPerHour, shareMaxAttachments = 100, 100, 9
	if up, err := send(3, "203.0.113.4", 2); !errors.Is(err, ErrDocShareFull) || up {
		t.Fatalf("eight files stored and two more with a lifetime cap of nine: %v (uploaded %v)", err, up)
	}
}

// El tope por hora se vuelve a contar dentro de la transacción del mensaje:
// lo que entra mientras otro sube sus ficheros cuenta para él. Sin hilos, B
// responde entero desde la subida de A, entre la cuenta previa y la de la
// transacción; A no se guarda y sus ficheros se borran.
//
// Rotura que atrapa: dejar el tope sólo en la cuenta previa, fuera de la
// transacción (la prueba de arriba va en fila y no la ve).
func TestTheHourlyFileCapIsCountedAgainInsideTheTransaction(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	sh := f.respondShare(t, p, domain.DocShareSeesLink, "")
	defer func(a int64) { shareIPMaxFilesPerHour = a }(shareIPMaxFilesPerHour)
	shareIPMaxFilesPerHour = 3
	answer := domain.PointAnswer{PageID: p.ID, Point: "3", Name: "Ana", ClientIP: "203.0.113.1"}
	var errB error
	discarded := 0
	interleave := func(docID string) (*StoredFile, error) {
		_, errB = f.svc.Respond(sh.Link, respondKey(1), answer, 20, fakeUpload("b1.jpg", nil), fakeUpload("b2.jpg", nil))
		return fakeUpload("a1.jpg", &discarded)(docID)
	}
	_, errA := f.svc.Respond(sh.Link, respondKey(0), answer, 20, interleave, fakeUpload("a2.jpg", &discarded))
	if errB != nil {
		t.Fatalf("the answer that got in first: %v", errB)
	}
	if !errors.Is(errA, ErrDocShareUploadRate) || discarded != 2 {
		t.Fatalf("the answer whose files went over the cap while it uploaded: %v (deleted %d)", errA, discarded)
	}
	var n int64
	f.db.Model(&domain.DocPointMessageFile{}).Count(&n)
	if n != 2 {
		t.Fatalf("%d files stored, want B's two", n)
	}
}

// Los topes de por vida se cuentan en la base: por enlace, por quien responde
// y de personas distintas.
func TestLifetimeCapsHoldInTheDatabase(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	sh := f.respondShare(t, p, domain.DocShareSeesLink, "")
	defer func(m, r, rm int64) { shareMaxMessages, shareMaxResponders, responderMaxMessages = m, r, rm }(
		shareMaxMessages, shareMaxResponders, responderMaxMessages)
	shareMaxMessages, shareMaxResponders, responderMaxMessages = 5, 2, 2
	a := domain.PointAnswer{PageID: p.ID, Point: "1.1", Name: "Ana", Verdict: strp("approve")}
	f.answer(t, sh.Link, 0, a)
	f.answer(t, sh.Link, 0, a)
	if _, err := f.svc.Respond(sh.Link, respondKey(0), a, 0, nil); !errors.Is(err, ErrDocShareFull) {
		t.Fatalf("a third answer from the same person: %v", err)
	}
	f.answer(t, sh.Link, 1, a)
	if _, err := f.svc.Respond(sh.Link, respondKey(2), a, 0, nil); !errors.Is(err, ErrDocShareFull) {
		t.Fatalf("a third person: %v", err)
	}
	f.answer(t, sh.Link, 1, a)
	shareMaxResponders = 10
	if _, err := f.svc.Respond(sh.Link, respondKey(3), a, 0, nil); err != nil {
		t.Fatal(err)
	}
	if _, err := f.svc.Respond(sh.Link, respondKey(4), a, 0, nil); !errors.Is(err, ErrDocShareFull) {
		t.Fatalf("the sixth answer of the link: %v", err)
	}
	var n int64
	f.db.Model(&domain.DocPointMessage{}).Count(&n)
	if n != 5 {
		t.Fatalf("%d messages stored", n)
	}
}

// Un enlace de leer no contesta, y uno sin modo (una fila de antes) es de leer.
func TestAReadLinkCannotAnswer(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	sh := f.share(t, p)
	_, err := f.svc.Respond(sh.Link, respondKey(0), domain.PointAnswer{PageID: p.ID, Point: "1.1", Name: "Ana", Verdict: strp("approve")}, 0, nil)
	if !errors.Is(err, ErrDocShareReadOnly) {
		t.Fatalf("a read link answers: %v", err)
	}
	pub, _ := f.svc.Public(sh.Link, "")
	if pub.Mode != domain.DocShareModeRead || pub.Roster != nil {
		t.Fatalf("a read link shows %q with roster %v", pub.Mode, pub.Roster)
	}
}

func TestALinkWithoutModeIsReadOnly(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	sh := f.respondShare(t, p, domain.DocShareSeesLink, "")
	f.db.Exec(`UPDATE doc_shares SET mode = '' WHERE id = ?`, sh.ID)
	_, err := f.svc.Respond(sh.Link, respondKey(0), domain.PointAnswer{PageID: p.ID, Point: "1.1", Name: "Ana", Verdict: strp("approve")}, 0, nil)
	if !errors.Is(err, ErrDocShareReadOnly) {
		t.Fatalf("a link without mode answers: %v", err)
	}
	doc, _ := f.docs.FindByID(p.DocID)
	list, _ := f.svc.List(doc, p.ID)
	if len(list) != 1 || list[0].Mode != domain.DocShareModeRead {
		t.Fatalf("a link without mode lists as %+v", list)
	}
}

// Lo que alguien de fuera escribe se guarda como dato: sin caracteres de
// control, en NFC, el nombre en una línea, y el HTML tal cual (lo pinta como
// texto quien lo enseña).
func TestAnAnswerIsStoredAsData(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	sh := f.respondShare(t, p, domain.DocShareSeesLink, "")
	out := f.answer(t, sh.Link, 0, domain.PointAnswer{PageID: p.ID, Point: "3", Name: "  Ana\n\tGil\u0007 ",
		Body: strp("<img src=x onerror=alert(1)>\u0000\u001b[31m Café\nsegunda")})
	if out.Name != "Ana Gil" {
		t.Errorf("the name: %q", out.Name)
	}
	want := "<img src=x onerror=alert(1)>[31m Café\nsegunda"
	if out.Body == nil || *out.Body != want {
		t.Errorf("the body: %q, want %q", *out.Body, want)
	}
	var m domain.DocPointMessage
	f.db.First(&m, "id = ?", out.ID)
	if *m.Body != want || m.NameAtTime != "Ana Gil" {
		t.Errorf("stored: %q %q", *m.Body, m.NameAtTime)
	}
	if _, err := f.svc.Respond(sh.Link, respondKey(0), domain.PointAnswer{PageID: p.ID, Point: "3", Name: "Ana", Body: strp(" \u0000 ")}, 0, nil); pointErrCode(err) != domain.PointErrEmpty {
		t.Errorf("an answer of only control characters: %v", err)
	}
	if _, err := f.svc.Respond(sh.Link, respondKey(0), domain.PointAnswer{PageID: p.ID, Point: "3", Name: "Ana", Body: strp(strings.Repeat("x", 4001))}, 0, nil); pointErrCode(err) != domain.PointErrTooLong {
		t.Errorf("a long answer: %v", err)
	}
}

// Toda respuesta de fuera sale sin verificar, aunque el nombre sea el de un
// miembro.
func TestEveryOutsideAnswerIsUnverified(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	sh := f.respondShare(t, p, domain.DocShareSeesLink, "")
	out := f.answer(t, sh.Link, 0, domain.PointAnswer{PageID: p.ID, Point: "1.1", Name: "Jose Guzman", Verdict: strp("approve")})
	pub, _ := f.svc.Public(sh.Link, respondKey(0))
	if out.Verified || out.Team || pub.Messages[0].Verified || pub.Messages[0].Team {
		t.Fatalf("an outside answer is verified: %+v %+v", out, pub.Messages[0])
	}
}

// Un enlace lleno no gasta almacén: con los mensajes agotados, una respuesta
// con fichero da `share-full` sin subir nada. Lo mismo con las personas y con
// lo que lleva quien responde.
//
// Rotura que atrapa: mirar antes de subir sólo los topes de adjuntos; cada
// POST dejaría 30 MB huérfanos que no cuentan en `attachment_bytes`.
func TestAFullLinkDoesNotUploadTheFile(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	sh := f.respondShare(t, p, domain.DocShareSeesLink, "")
	defer func(m, r, rm int64) { shareMaxMessages, shareMaxResponders, responderMaxMessages = m, r, rm }(
		shareMaxMessages, shareMaxResponders, responderMaxMessages)
	a := domain.PointAnswer{PageID: p.ID, Point: "1.1", Name: "Ana", Verdict: strp("approve")}
	f.answer(t, sh.Link, 0, a)
	f.answer(t, sh.Link, 1, a)
	data := domain.PointAnswer{PageID: p.ID, Point: "3", Name: "Ana"}
	for _, c := range []struct {
		what      string
		key       int
		msgs, ppl int64
		perPerson int64
	}{
		{"the link's messages", 0, 2, 100, 400},
		{"the link's people", 2, 100, 2, 400},
		{"this person's messages", 0, 100, 100, 1},
	} {
		shareMaxMessages, shareMaxResponders, responderMaxMessages = c.msgs, c.ppl, c.perPerson
		uploaded := false
		_, err := f.svc.Respond(sh.Link, respondKey(c.key), data, 10, func(string) (*StoredFile, error) {
			uploaded = true
			return &StoredFile{Path: "docs/x/responses/y.jpg", FileName: "y.jpg", ContentType: "image/jpeg", Bytes: 10}, nil
		})
		if !errors.Is(err, ErrDocShareFull) || uploaded {
			t.Errorf("%s full: %v (uploaded %v)", c.what, err, uploaded)
		}
	}
}

// Dos respuestas a la vez pueden pasar las dos la mirada previa; la que llega
// tarde a la transacción ya no cabe, y su fichero se borra.
//
// Rotura que atrapa: no borrar lo subido cuando el mensaje no se guarda.
func TestAFileWhoseMessageIsRefusedIsDeleted(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	sh := f.respondShare(t, p, domain.DocShareSeesLink, "")
	defer func(m int64) { shareMaxMessages = m }(shareMaxMessages)
	shareMaxMessages = 1
	discarded := 0
	_, err := f.svc.Respond(sh.Link, respondKey(0), domain.PointAnswer{PageID: p.ID, Point: "3", Name: "Ana"}, 10,
		func(docID string) (*StoredFile, error) {
			// La otra petición gana la carrera mientras ésta sube.
			f.answer(t, sh.Link, 1, domain.PointAnswer{PageID: p.ID, Point: "1.1", Name: "Pato", Verdict: strp("approve")})
			return &StoredFile{Path: "docs/" + docID + "/responses/y.jpg", FileName: "y.jpg", ContentType: "image/jpeg",
				Bytes: 10, Discard: func() { discarded++ }}, nil
		})
	if !errors.Is(err, ErrDocShareFull) || discarded != 1 {
		t.Fatalf("lost the race: %v (deleted %d times)", err, discarded)
	}
	ok := 0
	_, err = f.svc.Respond(sh.Link, respondKey(1), domain.PointAnswer{PageID: p.ID, Point: "3", Name: "Pato"}, 10,
		func(docID string) (*StoredFile, error) {
			return &StoredFile{Path: "docs/" + docID + "/responses/z.jpg", FileName: "z.jpg", ContentType: "image/jpeg",
				Bytes: 10, Discard: func() { ok++ }}, nil
		})
	if !errors.Is(err, ErrDocShareFull) {
		t.Fatalf("a full link: %v", err)
	}
	shareMaxMessages = 10
	if _, err = f.svc.Respond(sh.Link, respondKey(1), domain.PointAnswer{PageID: p.ID, Point: "3", Name: "Pato"}, 10,
		func(docID string) (*StoredFile, error) {
			return &StoredFile{Path: "docs/" + docID + "/responses/z.jpg", FileName: "z.jpg", ContentType: "image/jpeg",
				Bytes: 10, Discard: func() { ok++ }}, nil
		}); err != nil || ok != 0 {
		t.Fatalf("a stored answer lost its file: %v (deleted %d times)", err, ok)
	}
}

// La base guarda el sha256 de la llave de quien responde, nunca la llave: con
// una copia de la base no se contesta en nombre de nadie.
func TestTheResponderKeyIsStoredOnlyAsItsHash(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	sh := f.respondShare(t, p, domain.DocShareSeesLink, "")
	f.answer(t, sh.Link, 0, domain.PointAnswer{PageID: p.ID, Point: "1.1", Name: "Ana", Verdict: strp("approve")})
	var rows []domain.DocShareResponder
	if err := f.db.Find(&rows).Error; err != nil {
		t.Fatal(err)
	}
	sum := sha256.Sum256([]byte(respondKey(0)))
	if len(rows) != 1 || rows[0].KeyHash != hex.EncodeToString(sum[:]) {
		t.Fatalf("stored %+v, want the sha256 of the key", rows)
	}
	var leaked int64
	f.db.Raw(`SELECT count(*) FROM doc_share_responders WHERE key_hash LIKE ?`, "%"+respondKey(0)+"%").Scan(&leaked)
	if leaked != 0 {
		t.Fatal("the key itself is in the database")
	}
}

// Un enlace no se ata a una tarea de otra organización: los avisos irían a
// quien la sigue allí.
func TestALinkCannotNameATaskOfAnotherOrganization(t *testing.T) {
	f := newShareFixture(t)
	foreign := &domain.Item{OrgID: "another-org", SpaceID: f.list.SpaceID, ListID: f.list.ID, Seq: 9, Title: "Ajena", Status: domain.ReportInProgress}
	if err := f.db.Create(foreign).Error; err != nil {
		t.Fatal(err)
	}
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	doc := f.docOf(t, p)
	_, err := f.svc.CreateWith(doc, p.ID, "u-host", domain.CreateDocShareRequest{
		TTLHours: 168, Mode: domain.DocShareModeRespond, TaskID: &foreign.ID})
	if pointErrCode(err) != "bad-share" {
		t.Fatalf("a task of another organization: %v", err)
	}
	var n int64
	f.db.Model(&domain.DocShare{}).Where("task_id = ?", foreign.ID).Count(&n)
	if n != 0 {
		t.Fatal("the link was stored with the foreign task")
	}
}
