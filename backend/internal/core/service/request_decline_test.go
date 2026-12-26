package service

import (
	"strings"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

func TestADeclineIsAnnouncedAndReadableByAnOlderReader(t *testing.T) {
	f := newRequestFixture(t)
	v := f.create(t, "it-0", "u-ana", "ana", domain.ViaMCP, domain.RequestRun, `{"command":"make x","where":"w","expected":"e"}`)
	if !v.CanDecline {
		t.Fatal("an open run does not say it can be declined")
	}
	out, err := f.svc.Answer(f.find(t, v.Code), "u-ana", false, domain.RequestAnswer{Declined: true, Reason: "not today"})
	if err != nil {
		t.Fatal(err)
	}
	if out.CanDecline || !out.Answer.Declined || !strings.Contains(out.Answer.Note, "not today") {
		t.Fatalf("%+v", out.Answer)
	}
}

func TestAChatAnswerKeepsWhichSessionRecordedIt(t *testing.T) {
	f := newRequestFixture(t)
	ask := func(what string) string {
		return f.create(t, "it-0", "u-ana", "ana", domain.ViaMCP, domain.RequestObtain, `{"what":"`+what+`","from":"x"}`).Code
	}
	chat, err := f.svc.Answer(f.find(t, ask("a")), "u-ana", true, domain.RequestAnswer{Note: "yes", Session: "sess-1"})
	if err != nil || chat.AnsweredSession != "sess-1" || chat.Answer.Session != "" {
		t.Fatalf("%v %+v", err, chat)
	}
	button, err := f.svc.Answer(f.find(t, ask("b")), "u-ana", false, domain.RequestAnswer{Note: "yes", Session: "forged"})
	if err != nil || button.AnsweredSession != "" {
		t.Fatalf("%v %q", err, button.AnsweredSession)
	}
}

func TestTheCommentIsShownOnTheRequestItDoesNotAnswer(t *testing.T) {
	f := newRequestFixture(t)
	code := f.create(t, "it-0", "u-ana", "ana", domain.ViaMCP, domain.RequestRun, `{"command":"make x","where":"w","expected":"e"}`).Code
	if _, _, err := f.svc.AnswerFromBasecamp("org-1", "it-0", "u-ana", "go ahead\n\nhttps://3.basecamp.com/1/buckets/2/messages/33"); err != nil {
		t.Fatal(err)
	}
	c := f.svc.View(f.find(t, code), "u-ana", false).ThreadComment
	if c == nil || c.Excerpt != "go ahead" || !strings.HasPrefix(c.URL, "https://3.basecamp.com/") {
		t.Fatalf("%+v", c)
	}
}
