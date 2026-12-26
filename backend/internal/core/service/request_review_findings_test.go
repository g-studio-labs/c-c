package service

import (
	"errors"
	"sync"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

func TestAFinishedTaskNeverRetiresWhatTouchesProductionOrAccess(t *testing.T) {
	class := func(c int16) *int16 { return &c }
	for name, c := range map[string]struct {
		q    domain.Request
		want bool
	}{
		"no class declared":    {domain.Request{}, true},
		"production data":      {domain.Request{ActionClass: class(2), Action: "prod.data_change", Surface: "dwit:prod:db"}, true},
		"production surface":   {domain.Request{ActionClass: class(3), Action: "merge", Surface: "internal:prod:api"}, true},
		"access":               {domain.Request{ActionClass: class(3), Action: "secret.obtain"}, true},
		"client":               {domain.Request{ActionClass: class(3), Surface: "client:x"}, true},
		"internal, class four": {domain.Request{ActionClass: class(4), Action: "merge"}, true},
		"internal decision":    {domain.Request{ActionClass: class(3), Action: "decision.technical", Surface: "internal:repo"}, false},
	} {
		if got := protected(&c.q); got != c.want {
			t.Errorf("%s: protected = %v", name, got)
		}
	}
}

func TestOnlyTheTextThatWentOutAfterItWasAskedRetiresAMessage(t *testing.T) {
	f := newRequestFixture(t)
	const body = `{"draft":"Reminder.","destination":"thread"}`
	ask := func() string {
		return f.create(t, "it-0", "u-ana", "ana", domain.ViaMCP, domain.RequestApproveMessage, body).Code
	}
	publish := func(code, finalText string, at time.Time) {
		f.db.Exec("UPDATE requests SET status = 'answered', published_url = 'https://x.test/1', published_at = ?, answer = ? WHERE code = ?",
			at, `{"approved":true,"finalText":"`+finalText+`"}`, code)
	}
	// Last month's identical reminder says nothing about this one.
	publish(ask(), "Reminder.", time.Now().Add(-time.Hour))
	again := ask()
	if _, open := f.openCodes(t)[again]; !open {
		t.Fatal("retired by an older publication")
	}
	// The person rewrote it: the draft never went out.
	other := ask()
	publish(other, "Something else.", time.Now().Add(time.Minute))
	if _, open := f.openCodes(t)[again]; !open {
		t.Fatal("retired by a publication with another text")
	}
}

func TestWhoeverRewroteTheTextDoesNotCheckIt(t *testing.T) {
	f := newRequestFixture(t)
	v, err := f.askClient(t, domain.RequestSource{Kind: "hub", Name: "Hub"})
	if err != nil {
		t.Fatal(err)
	}
	if _, err := f.svc.Update(f.find(t, v.Code), "u-ana", domain.ViaMCP, domain.UpdateRequestRequest{
		Body: []byte(`{"draft":"Another?","destination":"thread"}`), Session: "editor"}); err != nil {
		t.Fatal(err)
	}
	_, err = f.svc.CheckSources(f.find(t, v.Code), "u-ana", domain.SourceCheckRequest{Verdict: "PASA", What: "w", Session: "editor"})
	if !errors.Is(err, domain.ErrSourceCheckOwn) {
		t.Fatalf("%v", err)
	}
}

func TestPublishingItsOwnMessageKeepsTheSeal(t *testing.T) {
	f := newRequestFixture(t)
	v, err := f.askClient(t, domain.RequestSource{Kind: "hub", Name: "Hub"})
	if err != nil {
		t.Fatal(err)
	}
	if _, err := f.svc.CheckSources(f.find(t, v.Code), "u-ana", domain.SourceCheckRequest{Verdict: "PASA", What: "w", Session: "r"}); err != nil {
		t.Fatal(err)
	}
	yes := true
	if _, err := f.svc.Answer(f.find(t, v.Code), "u-ana", false, domain.RequestAnswer{Approved: &yes}); err != nil {
		t.Fatal(err)
	}
	thread := &domain.BasecampThread{OrgID: "org-1", RecordingID: 33, ProjectID: 2}
	thread.Apply(domain.BasecampThreadWrite{Touched: true, AuthorName: "DWIT", Excerpt: "Which one do you want?", At: time.Now().Add(time.Minute)})
	if err := f.db.Create(thread).Error; err != nil {
		t.Fatal(err)
	}
	if seal := f.svc.View(f.find(t, v.Code), "u-ana", false).Seal; seal.State != domain.SealChecked {
		t.Fatalf("%+v", seal)
	}
}

func TestSimultaneousCreationsLeaveOneOpenRequest(t *testing.T) {
	f := newRequestFixture(t)
	task, err := f.svc.ResolveTask([]string{"org-1"}, "it-0")
	if err != nil {
		t.Fatal(err)
	}
	var wg sync.WaitGroup
	errs := make([]error, 8)
	for i := range errs {
		wg.Add(1)
		go func() {
			defer wg.Done()
			_, errs[i] = f.svc.Create(task, "u-ana", domain.ViaMCP, domain.CreateRequestRequest{TaskID: "it-0",
				Kind: domain.RequestObtain, Summary: "s", Body: []byte(`{"what":"w","from":"x"}`), RequestedOf: "ana",
				Rules: domain.RequestRules, Context: &domain.RequestContext{Checked: "read"}})
		}()
	}
	wg.Wait()
	made := 0
	for _, err := range errs {
		switch {
		case err == nil:
			made++
		case !errors.Is(err, domain.ErrRequestDuplicate):
			t.Fatal(err)
		}
	}
	if made != 1 {
		t.Fatalf("%d open requests", made)
	}
}
