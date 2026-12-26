package service

import (
	"errors"
	"sync"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

func TestACommentOnlyAnswersWhatIsDeclaredLowRisk(t *testing.T) {
	for name, c := range map[string]struct {
		set     string
		answers bool
	}{
		"no class":   {"action_class = NULL", false},
		"production": {"action_class = 2, action = 'prod.data_change'", false},
		"access":     {"action_class = 4, action = 'secret.obtain'", false},
		"money":      {"action_class = 3, action = 'money.spend'", false},
		"client":     {"action_class = 3, surface = 'client:x'", false},
		"low risk":   {"action_class = 3, action = 'human.step', surface = 'internal:x'", true},
	} {
		f := newRequestFixture(t)
		code := f.create(t, "it-0", "u-ana", "ana", domain.ViaMCP, domain.RequestRun, `{"command":"make x","where":"w","expected":"e"}`).Code
		f.db.Exec("UPDATE requests SET "+c.set+" WHERE code = ?", code)
		answered, _, err := f.svc.AnswerFromBasecamp("org-1", "it-0", "u-ana", "thanks, I will look later")
		if err != nil || answered != c.answers || (f.find(t, code).Status == domain.RequestAnswered) != c.answers {
			t.Errorf("%s: answered=%v err=%v", name, answered, err)
		}
	}
}

func TestPublishingOverAClientCommentKeepsTheSealLost(t *testing.T) {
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
	thread.Apply(domain.BasecampThreadWrite{Touched: true, AuthorName: "Marta", Excerpt: "wait, not yet", At: time.Now().Add(time.Minute)})
	if err := f.db.Create(thread).Error; err != nil {
		t.Fatal(err)
	}
	f.svc.ThreadChanged("org-1", 33)
	// Our own comment arrives next and is now the last one on the thread.
	thread.Apply(domain.BasecampThreadWrite{Touched: true, AuthorName: "DWIT", Excerpt: "Which one do you want?", At: time.Now().Add(2 * time.Minute)})
	if err := f.db.Save(thread).Error; err != nil {
		t.Fatal(err)
	}
	f.svc.ThreadChanged("org-1", 33)
	if seal := f.svc.View(f.find(t, v.Code), "u-ana", false).Seal; seal.State != domain.SealStale || seal.Change.Who != "Marta" {
		t.Fatalf("%+v %+v", seal, seal.Change)
	}
}

func TestNobodyWhoWroteAVersionChecksIt(t *testing.T) {
	f := newRequestFixture(t)
	v, err := f.askClient(t, domain.RequestSource{Kind: "hub", Name: "Hub"})
	if err != nil {
		t.Fatal(err)
	}
	summary := "another summary"
	for _, u := range []domain.UpdateRequestRequest{
		{Body: []byte(`{"draft":"Another?","destination":"thread"}`), Session: "b"},
		{Summary: &summary, Session: "c"},
	} {
		if _, err := f.svc.Update(f.find(t, v.Code), "u-ana", domain.ViaMCP, u); err != nil {
			t.Fatal(err)
		}
	}
	for _, session := range []string{"author", "b"} {
		_, err := f.svc.CheckSources(f.find(t, v.Code), "u-ana", domain.SourceCheckRequest{Verdict: "PASA", What: "w", Session: session})
		if !errors.Is(err, domain.ErrSourceCheckOwn) {
			t.Errorf("%s: %v", session, err)
		}
	}
	// It only touched the summary.
	if _, err := f.svc.CheckSources(f.find(t, v.Code), "u-ana", domain.SourceCheckRequest{Verdict: "PASA", What: "w", Session: "c"}); err != nil {
		t.Fatal(err)
	}
}

func TestSimultaneousChangesLeaveNoTwoAlike(t *testing.T) {
	f := newRequestFixture(t)
	for round := range 10 {
		var codes [2]string
		for i := range codes {
			codes[i] = f.create(t, "it-0", "u-ana", "ana", domain.ViaMCP, domain.RequestObtain,
				`{"what":"w`+string(rune('a'+round))+string(rune('a'+i))+`","from":"x"}`).Code
		}
		target := []byte(`{"what":"same` + string(rune('a'+round)) + `","from":"x"}`)
		qs := [2]*domain.Request{f.find(t, codes[0]), f.find(t, codes[1])}
		var wg sync.WaitGroup
		var errs [2]error
		for i := range qs {
			wg.Add(1)
			go func() {
				defer wg.Done()
				_, errs[i] = f.svc.Update(qs[i], "u-ana", domain.ViaMCP, domain.UpdateRequestRequest{Body: target, Session: "s"})
			}()
		}
		wg.Wait()
		if (errs[0] == nil) == (errs[1] == nil) {
			t.Fatalf("round %d: %v / %v", round, errs[0], errs[1])
		}
	}
}
