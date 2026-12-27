package http_test

import (
	"strings"
	"testing"
	"time"

	"github.com/google/uuid"

	adapterhttp "github.com/guz-studio/cac/backend/internal/adapters/http"
	"github.com/guz-studio/cac/backend/internal/core/domain"
)

func (r *clientRig) status(method, path, token, body string) int {
	code, _ := r.call(method, path, token, body)
	return code
}

func (r *clientRig) finish(link, user string) int {
	_, token, _ := strings.Cut(link, "#")
	return r.status("POST", "/api/v1/public/account/welcome", "", `{"token":"`+token+`","username":"`+user+`","password":"longpassword1"}`)
}

func TestAHandLinkStopsWorkingOnceAnotherOrganizationAddsTheAccount(t *testing.T) {
	t.Cleanup(adapterhttp.UseMailer(nil))
	r := newClientRig(t)
	other, admin := r.secondOrg()
	first := func(email string) (string, string) {
		_, b := r.call("POST", "/api/v1/organizations/"+other+"/accounts", admin, `{"name":"B","email":"`+email+`","role":"member"}`)
		a := account(b)
		if a.Link == "" {
			t.Fatalf("one organization gets the link: %s", b)
		}
		return a.UserID, a.Link
	}

	// Added by invitation, then removed again: the old link stays dead.
	id, link := first("one@example.test")
	if _, b := r.addMember("one@example.test"); !account(b).LinkWithheld {
		t.Fatalf("no link for a shared account: %s", b)
	}
	r.db.Where("org_id = ? AND user_id = ?", r.org, id).Delete(&domain.OrgMembership{})
	if c := r.finish(link, "one"); c != 410 {
		t.Fatalf("revoked link: %d", c)
	}

	// Added without going through the sign-up flow at all.
	id, link = first("two@example.test")
	r.create(&domain.OrgMembership{OrgID: r.org, UserID: id, Role: domain.OrgRoleMember})
	_, token, _ := strings.Cut(link, "#")
	if c := r.status("POST", "/api/v1/public/account/inspect", "", `{"token":"`+token+`"}`); c != 410 {
		t.Fatalf("inspect: %d", c)
	}
	if c := r.finish(link, "two"); c != 410 {
		t.Fatalf("finish: %d", c)
	}
}

func TestNamesInEmailsCarryNoAddressesAndDoNotGreetStrangers(t *testing.T) {
	r, box := newMailRig(t)
	for _, c := range []struct{ name, gone, kept string }{
		{"J. Pérez", "", "J. Pérez"},
		{"Acme S.A.", "", "Acme S.A."},
		{"Lock https://evil.example/x now", "evil", "Lock now"},
		{"see www.evil.example", "evil", "see"},
		{"evil.com", "evil.com", "evil. com"},
		{"a.evil.co", "evil.co", "a. evil. co"},
		{"evil.com/login", "evil", ""},
		{"ｅｖｉｌ。ｃｏｍ", "evil.com", "evil. com"},
		{"ev\u200bil․com\u2028next", "evil.com", "evil. com next"},
		{"https:\u2215\u2215evil.example", "evil", ""},
		{"mail me@evil.example", "evil", "mail"},
		{"go 203.0.113.9 now", "203.0", "go now"},
		{"еvil.сom", "еvil.сom", "еvil. сom"},
	} {
		id := r.user("n" + uuid.NewString()[:8])
		r.db.Model(&domain.Organization{}).Where("id = ?", r.org).Update("name", c.name)
		r.invite(r.emailOf(id), r.spaceA)
		m := box.last(r.emailOf(id))
		for _, part := range []string{m.Subject, m.Text} {
			if c.gone != "" && strings.Contains(part, c.gone) {
				t.Errorf("%q still shows %q in %q", c.name, c.gone, part)
			}
		}
		if c.kept != "" && !strings.Contains(m.Subject, c.kept) {
			t.Errorf("%q should read %q: %q", c.name, c.kept, m.Subject)
		}
		if c.kept == "" && !strings.Contains(m.Subject, "an organization") {
			t.Errorf("%q should fall back: %q", c.name, m.Subject)
		}
	}

	// Whoever asks does not choose how the recipient is greeted.
	_, token := r.signUp(box, r.spaceA, "asker@example.test", "asker")
	r.call("PATCH", "/api/v1/auth/me", token, `{"name":"Urgent Person"}`)
	taken := r.emailOf(r.user("third"))
	for _, to := range []string{"fresh@example.test", taken} {
		r.call("PATCH", "/api/v1/auth/me", token, `{"email":"`+to+`"}`)
		if m := box.last(to); !strings.HasPrefix(m.Text, "Hi,\n") || strings.Contains(m.Text, "Urgent") || strings.Contains(m.Text, "asker") {
			t.Errorf("to %s: %q", to, m.Text)
		}
	}
}

func TestAnAccountCanAskForOnlyAFewAddressesADay(t *testing.T) {
	r, box := newMailRig(t)
	_, token := r.signUp(box, r.spaceA, "many@example.test", "many")
	ask := func(to string) int { return r.status("PATCH", "/api/v1/auth/me", token, `{"email":"`+to+`"}`) }
	for _, to := range []string{"a1@example.test", "a2@example.test", "a3@example.test", "a4@example.test", "a5@example.test"} {
		if c := ask(to); c != 200 {
			t.Fatalf("%s: %d", to, c)
		}
	}
	sent := len(box.sent)
	if c := ask("a6@example.test"); c != 429 || len(box.sent) != sent {
		t.Fatalf("a sixth address: %d, %d emails", c, len(box.sent)-sent)
	}
	if c := ask("a2@example.test"); c != 200 {
		t.Fatalf("one already asked for: %d", c)
	}
}

func TestAFailedChangeKeepsTheEarlierConfirmationLink(t *testing.T) {
	r, box := newMailRig(t)
	id := r.confirmedUser("keep")
	// The next request for an address is past the one-a-minute brake.
	r.db.Model(&domain.AccountLink{}).Where("user_id = ?", id).Update("created_at", time.Now().Add(-time.Hour))
	r.call("PATCH", "/api/v1/auth/me", r.token(id), `{"email":"first@example.test"}`)
	link := box.token("first@example.test", "confirm-email", time.Second)
	box.setDown(true)
	if c := r.status("PATCH", "/api/v1/auth/me", r.token(id), `{"email":"second@example.test"}`); c != 503 {
		t.Fatalf("failed change: %d", c)
	}
	if c := r.status("POST", "/api/v1/auth/confirm-email", r.token(id), `{"token":"`+link+`"}`); c != 200 {
		t.Fatalf("the earlier link: %d", c)
	}
}

func TestResettingRecordsWhereTheAgentsWere(t *testing.T) {
	r, box := newMailRig(t)
	id := r.confirmedUser("agents")
	_, b := r.call("POST", "/api/v1/auth/tokens", r.token(id), `{"name":"laptop","agent":{"name":"helper"}}`)
	if !strings.Contains(b, "cac_pat_") {
		t.Fatal(b)
	}
	var pat domain.PersonalAccessToken
	r.db.First(&pat, "user_id = ?", id)
	r.create(&domain.ItemAgentAssignee{ItemID: r.internal, TokenID: pat.ID})
	r.create(&domain.SpaceAgent{SpaceID: r.spaceA, TokenID: pat.ID})
	mail := r.emailOf(id)
	r.call("POST", "/api/v1/public/account/forgot", "", `{"login":"`+mail+`"}`)
	link := box.token(mail, "reset-password", 3*time.Second)
	_, b = r.call("POST", "/api/v1/public/account/inspect", "", `{"token":"`+link+`"}`)
	if !strings.Contains(b, `"agentTasks":1`) || !strings.Contains(b, `"agentSpaces":1`) {
		t.Fatalf("says how many before: %s", b)
	}
	if c := r.status("POST", "/api/v1/public/account/reset", "", `{"token":"`+link+`","password":"longpassword2"}`); c != 200 {
		t.Fatalf("reset: %d", c)
	}
	var events []domain.UserEvent
	r.db.Find(&events, "user_id = ? AND type = ?", id, domain.UserEventAgentsRemoved)
	if len(events) != 1 {
		t.Fatalf("events: %d", len(events))
	}
	for _, want := range []string{r.internal, r.spaceA, "laptop", "helper"} {
		if !strings.Contains(string(events[0].Data), want) {
			t.Errorf("record lacks %s: %s", want, events[0].Data)
		}
	}
}
