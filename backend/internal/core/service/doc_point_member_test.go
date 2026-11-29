package service

import (
	"context"
	"strings"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
)

// La puerta de los miembros y del agente (command-and-control-577, plan v2
// P4). Con Postgres de verdad: sin DB_HOST se saltan.

func (f *shareFixture) docOf(t *testing.T, p *domain.DocPage) *domain.Doc {
	t.Helper()
	doc, err := f.docs.FindByID(p.DocID)
	if err != nil {
		t.Fatal(err)
	}
	return doc
}

func memberPoint(mp *domain.MemberPoints, id string) *domain.MemberPoint {
	for i := range mp.Points {
		if mp.Points[i].ID == id {
			return &mp.Points[i]
		}
	}
	return nil
}

var agent = MemberAuthor{UserID: "u-agent", ViaAgent: true}

// Leer con `since` trae sólo lo nuevo, y un cambio de estado **es** nuevo:
// avanza el cursor para el agente y para quien respondió desde fuera.
//
// Rotura que atrapa: cambiar el estado sin dejar su línea en el hilo (el
// cursor no se mueve y nadie se entera de que se aplicó).
func TestSinceReturnsOnlyWhatIsNewIncludingStatusChanges(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	doc := f.docOf(t, p)
	sh := f.respondShare(t, p, domain.DocShareSeesLink, "Equipo")
	f.answer(t, sh.Link, 0, domain.PointAnswer{PageID: p.ID, Point: "1.1", Name: "Ana", Verdict: strp("approve")})

	first, err := f.svc.MemberPoints(doc, p.ID, 0, false, "")
	if err != nil {
		t.Fatal(err)
	}
	if first.Cursor != 1 || len(memberPoint(first, "1.1").Messages) != 1 {
		t.Fatalf("the first read: cursor %d, %+v", first.Cursor, memberPoint(first, "1.1"))
	}
	if m := memberPoint(first, "1.1").Messages[0]; !m.Author.External || m.Author.Verified || m.Author.Audience != "Equipo" {
		t.Fatalf("an outside message is not marked as such: %+v", m.Author)
	}

	applied := domain.PointApplied
	if _, err := f.svc.SetPoint(doc, p.ID, "1.1", agent, domain.SetPointRequest{Status: &applied, SHA: strp("a1b2c3d"), Note: strp("en el título")}); err != nil {
		t.Fatal(err)
	}
	next, _ := f.svc.MemberPoints(doc, p.ID, first.Cursor, false, "")
	if next.Cursor != 2 {
		t.Fatalf("a status change did not move the cursor: %d", next.Cursor)
	}
	var news []domain.MemberPointMessage
	for _, pt := range next.Points {
		news = append(news, pt.Messages...)
	}
	if len(news) != 1 || news[0].Kind != domain.PointMsgStatus || news[0].Status == nil || *news[0].Status != applied {
		t.Fatalf("since %d brings %+v", first.Cursor, news)
	}
	if pt := memberPoint(next, "1.1"); pt.Status != applied || pt.AppliedSHA != "a1b2c3d" {
		t.Fatalf("the point after applying: %+v", pt)
	}

	act, _ := f.svc.Activity(sh.Link, respondKey(0), 1)
	if len(act.Messages) != 1 || act.Messages[0].Status == nil || act.Cursor != 2 {
		t.Fatalf("whoever answered does not see it applied in the poll: %+v", act)
	}
	if st := act.Pages[0].Points[0]; st.Status != domain.PointStateApplied || st.StatusNote != "en el título" {
		t.Fatalf("the public state: %+v", st)
	}
	if again, _ := f.svc.MemberPoints(doc, p.ID, next.Cursor, false, ""); len(again.General) != 0 || len(memberPoint(again, "1.1").Messages) != 0 {
		t.Fatalf("reading from the cursor again brings something: %+v", again)
	}
}

// `pending` deja los puntos con algo de fuera después de su último cambio de
// estado; contestar desde dentro no lo despacha, marcarlo sí.
//
// Roturas que atrapa: contar como pendiente lo que ya se marcó; olvidar uno
// que se marcó y volvió a recibir respuesta; dar por atendido lo que sólo se
// comentó desde dentro.
func TestPendingListsPointsWithOutsideMessagesAfterTheirLastStatus(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	doc := f.docOf(t, p)
	sh := f.respondShare(t, p, domain.DocShareSeesLink, "")
	f.answer(t, sh.Link, 0, domain.PointAnswer{PageID: p.ID, Point: "1.1", Name: "Ana", Verdict: strp("approve")})
	f.answer(t, sh.Link, 0, domain.PointAnswer{PageID: p.ID, Point: "1.2", Name: "Ana", Verdict: strp("reject")})

	ids := func() string {
		mp, err := f.svc.MemberPoints(doc, p.ID, 0, true, "")
		if err != nil {
			t.Fatal(err)
		}
		var out []string
		for _, pt := range mp.Points {
			out = append(out, pt.ID)
		}
		return strings.Join(out, ",")
	}
	if got := ids(); got != "1.1,1.2" {
		t.Fatalf("pending at first: %q", got)
	}
	discarded := domain.PointDiscarded
	if _, err := f.svc.SetPoint(doc, p.ID, "1.1", agent, domain.SetPointRequest{Status: &discarded, Note: strp("no aplica")}); err != nil {
		t.Fatal(err)
	}
	if _, err := f.svc.Reply(doc, p.ID, "1.2", agent, "¿lo dejamos como estaba?", nil); err != nil {
		t.Fatal(err)
	}
	if got := ids(); got != "1.2" {
		t.Fatalf("after discarding 1.1 and commenting 1.2: %q", got)
	}
	f.answer(t, sh.Link, 1, domain.PointAnswer{PageID: p.ID, Point: "1.1", Name: "Pato", Body: strp("yo sí lo quiero")})
	if got := ids(); got != "1.1,1.2" {
		t.Fatalf("a new answer after the status does not bring 1.1 back: %q", got)
	}
}

// Esperar vuelve en el acto si ya hay algo nuevo, y si no, despierta con la
// respuesta que llega; una de otra página no la despierta.
//
// Rotura que atrapa: suscribirse al hub después de mirar la base (la
// respuesta que cae en medio se pierde y la espera dura el plazo entero).
// Sin cronometrar: la respuesta se suelta en el gancho que va justo después
// de la primera mirada.
func TestWaitReturnsAtOnceWhenSomethingIsAlreadyNewAndWakesOnAnAnswer(t *testing.T) {
	f := newShareFixture(t)
	hub := events.NewHub()
	f.svc.WithEvents(hub, nil)
	f.svc.waitCap = time.Hour
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	other := f.page(t, f.list, "Otra", proposal, nil)
	doc := f.docOf(t, p)
	sh := f.respondShare(t, p, domain.DocShareSeesLink, "")
	shOther := f.respondShare(t, other, domain.DocShareSeesLink, "")
	f.answer(t, sh.Link, 0, domain.PointAnswer{PageID: p.ID, Point: "1.1", Name: "Ana", Verdict: strp("approve")})

	now, err := f.svc.WaitPoints(context.Background(), doc, p.ID, "u-agent", 0, time.Hour)
	if err != nil || !now.New || now.Points.Cursor != 1 {
		t.Fatalf("something already new does not return at once: %+v %v", now, err)
	}

	listening := make(chan struct{}, 8)
	f.svc.afterCheck = func() { listening <- struct{}{} }
	f.svc.waitChecked = func() {
		// Entre la primera mirada y la espera: si la suscripción no estaba
		// puesta ya, esto no despierta a nadie.
		f.answer(t, shOther.Link, 1, domain.PointAnswer{PageID: other.ID, Point: "1.1", Name: "Pato", Verdict: strp("approve")})
		f.answer(t, sh.Link, 1, domain.PointAnswer{PageID: p.ID, Point: "1.2", Name: "Pato", Verdict: strp("reject")})
	}
	done := make(chan *domain.PointWait, 1)
	go func() {
		out, err := f.svc.WaitPoints(context.Background(), doc, p.ID, "u-agent", now.Points.Cursor, time.Hour)
		if err != nil {
			t.Error(err)
		}
		done <- out
	}()
	select {
	case out := <-done:
		pt := memberPoint(out.Points, "1.2")
		if !out.New || pt == nil || len(pt.Messages) != 1 || pt.Messages[0].Author.Name != "Pato" {
			t.Fatalf("woke without the answer: %+v", out)
		}
		if len(memberPoint(out.Points, "1.1").Messages) != 0 {
			t.Fatalf("brings what was already read: %+v", out.Points)
		}
	case <-time.After(10 * time.Second):
		t.Fatal("the wait did not wake with the answer")
	}

	// Y una de otra página no despierta: vuelve a escuchar.
	f.svc.waitChecked = nil
	// Un canal nuevo: el de arriba puede guardar la señal de la primera espera.
	listening = make(chan struct{}, 8)
	f.svc.afterCheck = func() { listening <- struct{}{} }
	cursor, _ := f.svc.points.Cursor(doc.ID)
	go func() {
		out, _ := f.svc.WaitPoints(context.Background(), doc, p.ID, "u-agent", cursor, time.Hour)
		done <- out
	}()
	<-listening
	f.answer(t, shOther.Link, 1, domain.PointAnswer{PageID: other.ID, Point: "1.2", Name: "Pato", Verdict: strp("approve")})
	select {
	case <-listening:
	case out := <-done:
		t.Fatalf("an answer on another page woke it: %+v", out)
	}
	f.answer(t, sh.Link, 2, domain.PointAnswer{PageID: p.ID, Point: "3", Name: "Bea", Body: strp("la del faro")})
	select {
	case out := <-done:
		if !out.New || len(memberPoint(out.Points, "3").Messages) != 1 {
			t.Fatalf("woke without the answer: %+v", out)
		}
	case <-time.After(10 * time.Second):
		t.Fatal("the wait did not wake with the answer")
	}
}

// El destino oculto se escribe con el cuerpo, y sólo para puntos del cuerpo
// **nuevo**: uno que no está, o que se acaba de quitar, es un 422 con la lista
// de los que hay, y entonces no se guarda nada.
//
// Roturas que atrapa: validar contra el cuerpo viejo; aceptar un destino para
// un punto que no existe; guardar el cuerpo aunque el destino no valga.
func TestTargetsMustNameAPointOfTheNewBody(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	doc := f.docOf(t, p)
	ds := NewDocService(f.docs)
	without := strings.Replace(proposal, "| [[1.2 aprobar]] | Blog | Rinoplastia |\n", "", 1)
	for name, c := range map[string]struct {
		body    string
		targets map[string]string
	}{
		"a point that never existed": {proposal, map[string]string{"9": "src/x.md"}},
		"a point the new body drops": {without, map[string]string{"1.2": "src/blog/rino.md · seoTitle"}},
	} {
		body := c.body
		_, err := ds.SavePage(domain.DocOwnerList, f.list.ID, p.ID,
			domain.SaveDocPageRequest{Body: &body, BaseHash: &p.BodyHash, PointTargets: c.targets}, "u-author")
		pe, ok := domain.AsPointError(err)
		if !ok || pe.Code != domain.PointErrUnknown || !strings.Contains(pe.Reason, "1.1") {
			t.Errorf("%s: %v", name, err)
		}
	}
	if fresh, _ := f.docs.FindPage(p.DocID, p.ID); fresh.BodyHash != p.BodyHash {
		t.Fatal("the body was saved although its target was refused")
	}
	body := without
	if _, err := ds.SavePage(domain.DocOwnerList, f.list.ID, p.ID, domain.SaveDocPageRequest{
		Body: &body, BaseHash: &p.BodyHash, PointTargets: map[string]string{"1.1": "src/index.md · title"}}, "u-author"); err != nil {
		t.Fatal(err)
	}
	mp, _ := f.svc.MemberPoints(doc, p.ID, 0, false, "")
	if pt := memberPoint(mp, "1.1"); pt == nil || pt.Target == nil || *pt.Target != "src/index.md · title" {
		t.Fatalf("the target is not in the member view: %+v", pt)
	}
	// Y por la puerta del punto, sólo a uno del registro.
	if _, err := f.svc.SetPoint(doc, p.ID, "7", agent, domain.SetPointRequest{Target: strp("x")}); pointErrCode(err) != domain.PointErrUnknown {
		t.Fatalf("a target on an unknown point: %v", err)
	}
}

// Un sha sólo va con «aplicado», y reabrir vuelve a `open`.
func TestASHAGoesOnlyWithApplied(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	doc := f.docOf(t, p)
	discarded, open := domain.PointDiscarded, domain.PointOpen
	if _, err := f.svc.SetPoint(doc, p.ID, "1.1", agent, domain.SetPointRequest{Status: &discarded, SHA: strp("a1b2c3d")}); pointErrCode(err) != domain.PointErrFieldNotAllowed {
		t.Fatalf("a sha with discarded: %v", err)
	}
	applied := domain.PointApplied
	if _, err := f.svc.SetPoint(doc, p.ID, "1.1", agent, domain.SetPointRequest{Status: &applied, SHA: strp("rm -rf /")}); pointErrCode(err) != domain.PointErrFieldNotAllowed {
		t.Fatalf("a sha with spaces: %v", err)
	}
	pt, err := f.svc.SetPoint(doc, p.ID, "1.1", agent, domain.SetPointRequest{Status: &open})
	if err != nil || pt.Status != domain.PointOpen {
		t.Fatalf("reopening: %+v %v", pt, err)
	}
}

// Una respuesta de un miembro que la base no guarda no deja su fichero en el
// almacén.
//
// Rotura que atrapa: `Reply` sin borrar lo subido cuando falla la base.
func TestAMemberReplyTheDatabaseRefusesDeletesItsFile(t *testing.T) {
	f := newShareFixture(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	doc := f.docOf(t, p)
	discarded := 0
	_, err := f.svc.Reply(doc, p.ID, "1.1", agent, "va la cotización", func(docID string) (*StoredFile, error) {
		if err := f.db.Exec(`ALTER TABLE doc_point_messages ADD CONSTRAINT test_refuses_every_message CHECK (false) NOT VALID`).Error; err != nil {
			t.Fatal(err)
		}
		return &StoredFile{Path: "docs/" + docID + "/responses/x.pdf", FileName: "x.pdf", ContentType: "application/pdf",
			Bytes: 10, Discard: func() { discarded++ }}, nil
	})
	if err == nil || discarded != 1 {
		t.Fatalf("a refused reply: %v (deleted %d times)", err, discarded)
	}
}
