package service

import (
	"errors"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

func (f *requestFixture) ask(t *testing.T, kind domain.RequestKind, body string, rules int, checked string) (*domain.RequestView, error) {
	t.Helper()
	req := domain.CreateRequestRequest{TaskID: "it-0", Kind: kind, Summary: "s", Body: []byte(body), RequestedOf: "ana", Rules: rules}
	if checked != "" {
		req.Context = &domain.RequestContext{Checked: checked}
	}
	task, err := f.svc.ResolveTask([]string{"org-1"}, "it-0")
	if err != nil {
		t.Fatal(err)
	}
	return f.svc.Create(task, "u-ana", domain.ViaMCP, req)
}

func TestOneOpenRequestPerTaskAndDestination(t *testing.T) {
	f := newRequestFixture(t)
	const msg = `{"draft":"hello","destination":"thread","destinationUrl":"https://example.com/t/1"}`
	first, err := f.ask(t, domain.RequestApproveMessage, msg, domain.RequestRules, "read")
	if err != nil {
		t.Fatal(err)
	}
	var dup *domain.RequestDuplicateError
	_, err = f.ask(t, domain.RequestApproveMessage,
		`{"draft":"another text","destination":"Thread","destinationUrl":"https://example.com/t/1/"}`, domain.RequestRules, "read")
	if !errors.As(err, &dup) || dup.Code != first.Code {
		t.Fatalf("a second message to the same thread got %v", err)
	}
	if _, err := f.ask(t, domain.RequestApproveMessage,
		`{"draft":"hello","destination":"thread","destinationUrl":"https://example.com/t/2"}`, domain.RequestRules, "read"); err != nil {
		t.Fatalf("another thread was refused: %v", err)
	}
	for _, q := range []string{"Which colour?", "Which size?"} {
		if _, err := f.ask(t, domain.RequestDecide,
			`{"question":"`+q+`","options":[{"label":"a","consequence":"x"},{"label":"b","consequence":"y"}]}`, domain.RequestRules, "read"); err != nil {
			t.Fatalf("two different decisions of one task: %v", err)
		}
	}
	if _, err := f.ask(t, domain.RequestApproveMessage, msg, 0, ""); err != nil {
		t.Fatalf("an older client was refused: %v", err)
	}
	f.db.Exec("UPDATE requests SET status = 'withdrawn' WHERE code <> ?", first.Code)
	if _, err := f.svc.Withdraw(f.find(t, first.Code), "u-ana"); err != nil {
		t.Fatal(err)
	}
	if _, err := f.ask(t, domain.RequestApproveMessage, msg, domain.RequestRules, "read"); err != nil {
		t.Fatalf("after withdrawing, the destination is free: %v", err)
	}
}

func TestAWithdrawalKeepsItsReason(t *testing.T) {
	f := newRequestFixture(t)
	v, err := f.ask(t, domain.RequestObtain, `{"what":"w","from":"x"}`, 0, "")
	if err != nil {
		t.Fatal(err)
	}
	q := f.find(t, v.Code)
	_, err = f.svc.Withdraw(q, "u-ana", domain.WithdrawRequest{Reason: domain.WithdrawAnsweredInChat})
	if !errors.Is(err, domain.ErrWithdrawAnswerChat) {
		t.Fatalf("answered in chat was withdrawn: %v", err)
	}
	if _, err = f.svc.Withdraw(q, "u-ana", domain.WithdrawRequest{Reason: "because"}); !errors.Is(err, domain.ErrWithdrawReason) {
		t.Fatalf("an unknown reason: %v", err)
	}
	out, err := f.svc.Withdraw(q, "u-ana", domain.WithdrawRequest{Reason: domain.WithdrawAlreadyDone, Note: " done "})
	if err != nil || out.WithdrawReason != domain.WithdrawAlreadyDone || out.WithdrawNote != "done" {
		t.Fatalf("%v %+v", err, out)
	}
}

func TestANewClientSaysWhatItRead(t *testing.T) {
	f := newRequestFixture(t)
	const body = `{"what":"w","from":"x"}`
	if _, err := f.ask(t, domain.RequestObtain, body, domain.RequestRules, ""); !errors.Is(err, domain.ErrRequestNotRead) {
		t.Fatalf("without context.checked: %v", err)
	}
	if _, err := f.ask(t, domain.RequestObtain, body, domain.RequestRules, "the thread"); err != nil {
		t.Fatal(err)
	}
	if _, err := f.ask(t, domain.RequestObtain, `{"what":"old","from":"x"}`, 0, ""); err != nil {
		t.Fatalf("an older client: %v", err)
	}
}

func TestTheRequiredActionIsOffUntilTurnedOn(t *testing.T) {
	f := newRequestFixture(t)
	org := &domain.Organization{Name: "Org", ActionPolicyMode: domain.PolicyEnforce}
	org.ID = "org-1"
	if err := f.db.Create(org).Error; err != nil {
		t.Fatal(err)
	}
	if _, err := f.ask(t, domain.RequestObtain, `{"what":"a","from":"x"}`, domain.RequestRules, "read"); errors.Is(err, domain.ErrRequestActionMissing) {
		t.Fatalf("refused with the switch off: %v", err)
	}
	f.db.Exec("UPDATE organizations SET action_required = true WHERE id = 'org-1'")
	if _, err := f.ask(t, domain.RequestObtain, `{"what":"b","from":"x"}`, domain.RequestRules, "read"); !errors.Is(err, domain.ErrRequestActionMissing) {
		t.Fatalf("with the switch on: %v", err)
	}
}
