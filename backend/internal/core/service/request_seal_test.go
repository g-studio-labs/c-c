package service

import (
	"errors"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

const askClient = `{"draft":"Which one do you want?","destination":"thread","destinationUrl":"https://3.basecamp.com/1/buckets/2/messages/33"}`

func (f *requestFixture) askClient(t *testing.T, sources ...domain.RequestSource) (*domain.RequestView, error) {
	t.Helper()
	task, err := f.svc.ResolveTask([]string{"org-1"}, "it-0")
	if err != nil {
		t.Fatal(err)
	}
	return f.svc.Create(task, "u-ana", domain.ViaMCP, domain.CreateRequestRequest{TaskID: "it-0",
		Kind: domain.RequestApproveMessage, Summary: "s", Body: []byte(askClient), RequestedOf: "ana",
		Rules: domain.RequestRules, Session: "author", Sources: sources,
		Context: &domain.RequestContext{Checked: "read"}})
}

func TestTheSealComesFromAnotherSessionAndGoesWithANewComment(t *testing.T) {
	f := newRequestFixture(t)
	if _, err := f.askClient(t); !errors.Is(err, domain.ErrSourcesMissing) {
		t.Fatalf("a client question without sources: %v", err)
	}
	v, err := f.askClient(t, domain.RequestSource{Kind: "hub", Name: "Client hub", Found: "nothing"})
	if err != nil {
		t.Fatal(err)
	}
	check := func(session string) (*domain.RequestView, error) {
		return f.svc.CheckSources(f.find(t, v.Code), "u-ana", domain.SourceCheckRequest{Verdict: "PASA", What: "read it", Session: session})
	}
	if v.Seal == nil || v.Seal.State != domain.SealPending {
		t.Fatalf("%+v", v.Seal)
	}
	if _, err := check("author"); !errors.Is(err, domain.ErrSourceCheckOwn) {
		t.Fatalf("its own session: %v", err)
	}
	got, err := check("reviewer")
	if err != nil || got.Seal.State != domain.SealChecked {
		t.Fatalf("%v %+v", err, got)
	}

	// Somebody who expects no reply writes on the thread: it still counts.
	thread := &domain.BasecampThread{OrgID: "org-1", RecordingID: 33, ProjectID: 2}
	thread.Apply(domain.BasecampThreadWrite{Touched: true, Said: true, External: true, NoReply: true,
		AuthorName: "Marta", Excerpt: "leave it", At: time.Now().UTC().Add(time.Minute)})
	if err := f.db.Create(thread).Error; err != nil {
		t.Fatal(err)
	}
	after := f.svc.View(f.find(t, v.Code), "u-ana", false)
	if after.Seal.State != domain.SealStale || after.Seal.Change == nil || after.Seal.Change.Who != "Marta" {
		t.Fatalf("%+v", after.Seal)
	}
	yes := true
	if _, err := f.svc.Answer(f.find(t, v.Code), "u-ana", true, domain.RequestAnswer{Approved: &yes}); !errors.Is(err, domain.ErrSealStale) {
		t.Fatalf("approved over a new comment: %v", err)
	}
	out, err := f.svc.Answer(f.find(t, v.Code), "u-ana", false, domain.RequestAnswer{Approved: &yes, FinalText: "My own words?"})
	if err != nil || out.Status != domain.RequestAnswered {
		t.Fatalf("the person's own text: %v", err)
	}
}

func TestAChangedTextLosesTheCheck(t *testing.T) {
	f := newRequestFixture(t)
	v, err := f.askClient(t, domain.RequestSource{Kind: "cerebro", Name: "Cerebro"})
	if err != nil {
		t.Fatal(err)
	}
	if _, err := f.svc.CheckSources(f.find(t, v.Code), "u-ana", domain.SourceCheckRequest{Verdict: "PASA", What: "w", Session: "r"}); err != nil {
		t.Fatal(err)
	}
	out, err := f.svc.Update(f.find(t, v.Code), "u-ana", domain.ViaMCP, domain.UpdateRequestRequest{
		Body: []byte(`{"draft":"Another question?","destination":"thread"}`)})
	if err != nil || out.Seal.State != domain.SealPending || out.Seal.Check != nil {
		t.Fatalf("%v %+v", err, out.Seal)
	}
}
