package service

import (
	"errors"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

func (f *requestFixture) openCodes(t *testing.T) map[string]domain.RequestView {
	t.Helper()
	rows, err := f.svc.List(repository.RequestFilter{OrgIDs: []string{"org-1"}, Statuses: []domain.RequestStatus{domain.RequestOpen}}, "u-ana")
	if err != nil {
		t.Fatal(err)
	}
	out := map[string]domain.RequestView{}
	for _, v := range rows {
		out[v.Code] = v
	}
	return out
}

func TestAFinishedTaskRetiresOnlyWhatItAnswers(t *testing.T) {
	f := newRequestFixture(t)
	ask := func(kind domain.RequestKind, body string) string {
		return f.create(t, "it-0", "u-ana", "ana", domain.ViaMCP, kind, body).Code
	}
	decide := ask(domain.RequestObtain, `{"what":"w","from":"x"}`)
	tested := ask(domain.RequestTest, `{"steps":["a"],"expected":"b"}`)
	msg := ask(domain.RequestApproveMessage, `{"draft":"Done.","destination":"thread"}`)
	client := ask(domain.RequestObtain, `{"what":"other","from":"x"}`)
	f.db.Exec("UPDATE requests SET surface = 'client:billing' WHERE code = ?", client)

	f.db.Exec("UPDATE requests SET action_class = 3 WHERE code IN ?", []string{decide, client})

	// Finished before the request was made: that is no news.
	past := time.Now().Add(-time.Hour)
	f.db.Exec("UPDATE items SET status = ?, resolved_at = ? WHERE id = 'it-0'", domain.ReportResolved, past)
	if got := f.openCodes(t); len(got) != 4 || got[decide].Doubt != "" {
		t.Fatalf("%+v", got)
	}

	f.db.Exec("UPDATE items SET resolved_at = ? WHERE id = 'it-0'", time.Now().Add(time.Minute))
	got := f.openCodes(t)
	if _, open := got[decide]; open || len(got) != 3 {
		t.Fatalf("%+v", got)
	}
	if got[client].Doubt != domain.DoubtTaskDone || got[msg].Doubt != domain.DoubtTaskDone || got[tested].Doubt != "" {
		t.Fatalf("doubts: %+v", got)
	}
	if q := f.find(t, decide); q.WithdrawReason != domain.WithdrawTaskDone {
		t.Fatalf("%q", q.WithdrawReason)
	}

	if _, err := f.svc.Keep(f.find(t, msg), "u-bea"); !errors.Is(err, ErrRequestNotYours) {
		t.Fatalf("somebody else: %v", err)
	}
	if v, err := f.svc.Keep(f.find(t, msg), "u-ana"); err != nil || v.Doubt != "" {
		t.Fatalf("kept: %v %+v", err, v)
	}
	if _, err := f.svc.Reopen(f.find(t, decide), "u-bea"); !errors.Is(err, ErrRequestNotYours) {
		t.Fatalf("somebody else: %v", err)
	}
	if _, err := f.svc.Reopen(f.find(t, decide), "u-ana"); err != nil {
		t.Fatal(err)
	}
	if _, open := f.openCodes(t)[decide]; !open {
		t.Fatal("retired again after the person brought it back")
	}
	if _, err := f.svc.Withdraw(f.find(t, tested), "u-ana", domain.WithdrawRequest{Reason: "other"}); err != nil {
		t.Fatal(err)
	}
	if _, err := f.svc.Reopen(f.find(t, tested), "u-ana"); !errors.Is(err, domain.ErrNotRetired) {
		t.Fatalf("a session's withdrawal: %v", err)
	}
}

func TestAMessageAlreadyPublishedIsRetired(t *testing.T) {
	f := newRequestFixture(t)
	const body = `{"draft":"Shipped.","destination":"thread"}`
	ask := func(b string) string {
		return f.create(t, "it-0", "u-ana", "ana", domain.ViaMCP, domain.RequestApproveMessage, b).Code
	}
	first, again, other := ask(body), ask(body), ask(`{"draft":"Another.","destination":"thread"}`)
	f.db.Exec("UPDATE requests SET status = 'answered', published_url = 'https://x.test/1', published_at = ?, answer = ? WHERE code = ?",
		time.Now().Add(time.Minute), `{"approved":true}`, first)
	got := f.openCodes(t)
	if _, open := got[again]; open || len(got) != 1 || got[other].Code == "" {
		t.Fatalf("%+v", got)
	}
}
