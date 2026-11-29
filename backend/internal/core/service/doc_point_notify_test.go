package service

import (
	"encoding/json"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// Los avisos de lo que contestan a una página compartida
// (command-and-control-577, plan v2 P5). Con Postgres de verdad.

// withInbox: el servicio con la campana y el diario de verdad.
func (f *shareFixture) withInbox(t *testing.T) {
	t.Helper()
	SetEventJournal(NewEventJournal(repository.NewUserEventRepository(f.db), events.NewHub()))
	t.Cleanup(func() { SetEventJournal(nil) })
	f.svc.WithEvents(events.NewHub(), NewNotificationService(repository.NewNotificationRepository(f.db)))
}

func (f *shareFixture) unread(t *testing.T, userID string) []domain.Notification {
	t.Helper()
	var out []domain.Notification
	if err := f.db.Where("user_id = ? AND read_at IS NULL", userID).Order("created_at").Find(&out).Error; err != nil {
		t.Fatal(err)
	}
	return out
}

// Una respuesta de fuera avisa a quien abrió el enlace y a quien sigue su
// tarea, **una vez** mientras siga el aviso sin leer; leído, la siguiente
// vuelve a avisar. Y en el diario va como `external: true`, con la clase, la
// página y el número.
//
// Roturas que atrapa: avisar en cada respuesta; perder `External` camino del
// diario; olvidar a quien sigue la tarea.
func TestAnOutsideAnswerNotifiesOnceWhileUnreadAndIsExternal(t *testing.T) {
	f := newShareFixture(t)
	f.withInbox(t)
	task := &domain.Item{OrgID: shareOrg, SpaceID: f.list.SpaceID, ListID: f.list.ID, Seq: 7, Title: "Propuestas SEO", Status: domain.ReportInProgress}
	if err := f.db.Create(task).Error; err != nil {
		t.Fatal(err)
	}
	f.db.Create(&domain.ItemWatcher{ItemID: task.ID, UserID: "u-watcher"})
	f.db.Create(&domain.ItemWatcher{ItemID: task.ID, UserID: "u-host"})
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	doc := f.docOf(t, p)
	sh, err := f.svc.CreateWith(doc, p.ID, "u-host", domain.CreateDocShareRequest{
		TTLHours: 168, Mode: domain.DocShareModeRespond, Audience: "Equipo", TaskID: &task.ID})
	if err != nil {
		t.Fatal(err)
	}

	f.answer(t, sh.Link, 0, domain.PointAnswer{PageID: p.ID, Point: "1.1", Name: "Ana", Verdict: strp("approve")})
	f.answer(t, sh.Link, 1, domain.PointAnswer{PageID: p.ID, Point: "1.2", Name: "Pato", Verdict: strp("reject")})
	for _, who := range []string{"u-host", "u-watcher"} {
		got := f.unread(t, who)
		if len(got) != 1 || got[0].Kind != domain.DocResponseKind || got[0].GroupKey != domain.DocResponsesGroup(sh.ID) {
			t.Fatalf("%s: two answers while unread are not one notice: %+v", who, got)
		}
	}

	page, err := journalOut.Read("u-host", 0, 10, map[string]bool{shareOrg: true}, "")
	if err != nil {
		t.Fatal(err)
	}
	if len(page.Events) != 1 {
		t.Fatalf("the journal has %d events", len(page.Events))
	}
	e := page.Events[0]
	var data map[string]any
	_ = json.Unmarshal(e.Data, &data)
	if !e.External || data["kind"] != domain.DocResponseKind || data["pageId"] != p.ID || data["seq"] != float64(1) {
		t.Fatalf("the journal event: external=%v %v", e.External, data)
	}

	f.db.Model(&domain.Notification{}).Where("user_id = ?", "u-host").Update("read_at", f.clock)
	f.answer(t, sh.Link, 0, domain.PointAnswer{PageID: p.ID, Point: "3", Name: "Ana", Body: strp("la del faro")})
	if got := f.unread(t, "u-host"); len(got) != 1 {
		t.Fatalf("once read, the next answer does not notify: %+v", got)
	}
	if got := f.unread(t, "u-watcher"); len(got) != 1 {
		t.Fatalf("the watcher who did not read got another: %+v", got)
	}
}

// Lo que escribe un miembro, o un cambio de estado, no avisa a nadie.
func TestAMemberReplyNotifiesNobody(t *testing.T) {
	f := newShareFixture(t)
	f.withInbox(t)
	p := f.page(t, f.list, "Propuesta", proposal, nil)
	doc := f.docOf(t, p)
	f.respondShare(t, p, domain.DocShareSeesPage, "")
	if _, err := f.svc.Reply(doc, p.ID, "1.1", agent, "¿lo dejamos?", nil); err != nil {
		t.Fatal(err)
	}
	applied := domain.PointApplied
	if _, err := f.svc.SetPoint(doc, p.ID, "1.1", MemberAuthor{UserID: "u-other"}, domain.SetPointRequest{Status: &applied}); err != nil {
		t.Fatal(err)
	}
	// Y aunque un camino nuevo le pasara a la campana un mensaje de dentro, no
	// avisa: lo de dentro no es una respuesta de fuera.
	sh, _ := f.svc.repo.FindByID(f.respondShare(t, p, domain.DocShareSeesLink, "").ID)
	member := "u-member"
	f.svc.notifyResponse(sh, p, &domain.DocPointMessage{PageID: p.ID, PointID: "1.1", AuthorUserID: &member, NameAtTime: "Jose"})
	var n int64
	f.db.Model(&domain.Notification{}).Count(&n)
	if n != 0 {
		t.Fatalf("a member's message notified %d times", n)
	}
}
