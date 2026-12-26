package service

import (
	"errors"
	"strings"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

func TestAQuestionReachesTheSessionThatAskedAndAnswersNothing(t *testing.T) {
	f := newRequestFixture(t)
	pcs := NewLinkedPCService(repository.NewLinkedPCRepository(f.db), NewAuthService(repository.NewAuthRepository(f.db)), f.tasks, f.hub)
	v := f.create(t, "it-0", "u-ana", "ana", domain.ViaMCP, domain.RequestObtain, `{"what":"w","from":"x"}`)
	f.db.Exec("UPDATE requests SET creator_session = 'sess-maker'")

	if _, err := f.svc.Ask(pcs, f.find(t, v.Code), "u-ana", "why?"); !errors.Is(err, ErrNoLinkedPC) {
		t.Fatalf("with no computer: %v", err)
	}
	pc := &domain.LinkedPC{UserID: "u-ana", Name: "laptop", TokenHash: []byte("t")}
	if err := f.db.Create(pc).Error; err != nil {
		t.Fatal(err)
	}
	other, err := pcs.Register(pc, "", domain.RegisterPCSessionRequest{SessionID: "sess-other", Name: "other", Primary: true})
	if err != nil {
		t.Fatal(err)
	}
	maker, err := pcs.Register(pc, "", domain.RegisterPCSessionRequest{SessionID: "sess-maker", Name: "maker"})
	if err != nil {
		t.Fatal(err)
	}
	if _, err := f.svc.Ask(pcs, f.find(t, v.Code), "u-bea", "why?"); !errors.Is(err, ErrRequestNotYours) {
		t.Fatalf("somebody else: %v", err)
	}
	got, err := f.svc.Ask(pcs, f.find(t, v.Code), "u-ana", "why?")
	if err != nil {
		t.Fatal(err)
	}
	if len(got.Questions) != 1 || got.Questions[0].Text != "why?" || !got.Questions[0].ByCreator || got.Status != domain.RequestOpen {
		t.Fatalf("%+v %s", got.Questions, got.Status)
	}
	if in, err := pcs.Next(pc, "sess-other", other.Key); err != nil || len(in.Messages) != 0 {
		t.Fatalf("another session got it: %v %+v", err, in)
	}
	in, err := pcs.Next(pc, "sess-maker", maker.Key)
	if err != nil || len(in.Messages) != 1 || !strings.Contains(in.Messages[0].Body, v.Code) ||
		!strings.Contains(in.Messages[0].Body, "approves nothing") {
		t.Fatalf("the maker did not get it: %v %+v", err, in)
	}
	if _, err := pcs.Reply(pc, "sess-maker", maker.Key, domain.PCReplyRequest{ReplyTo: in.Messages[0].ID, Body: "because"}); err != nil {
		t.Fatal(err)
	}
	after := f.svc.View(f.find(t, v.Code), "u-ana", false)
	if after.Status != domain.RequestOpen || after.Questions[0].Reply == nil || after.Questions[0].Reply.Text != "because" ||
		after.Questions[0].State != domain.PCStateAnswered {
		t.Fatalf("%+v", after.Questions[0])
	}
	if seen := f.svc.View(f.find(t, v.Code), "u-bea", true); len(seen.Questions) != 0 {
		t.Fatal("a teammate reads the thread")
	}
}
