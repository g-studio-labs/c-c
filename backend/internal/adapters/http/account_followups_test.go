package http_test

import (
	"encoding/json"
	"strings"
	"testing"
	"time"

	"github.com/google/uuid"

	adapterhttp "github.com/guz-studio/cac/backend/internal/adapters/http"
	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// secondOrg: otra organización, con la sesión de su admin.
func (r *clientRig) secondOrg() (string, string) {
	org := &domain.Organization{Name: "Other", Slug: "o-" + uuid.NewString()[:8]}
	org.ID = uuid.NewString()
	r.create(org)
	admin := r.user("boss")
	r.create(&domain.OrgMembership{OrgID: org.ID, UserID: admin, Role: domain.OrgRoleAdmin})
	return org.ID, r.token(admin, domain.OrgMembershipClaim{OrgID: org.ID, Role: domain.OrgRoleAdmin})
}

func account(body string) domain.CreateAccountResponse {
	var out domain.APIResponse[domain.CreateAccountResponse]
	_ = json.Unmarshal([]byte(body), &out)
	return out.Data
}

// forgetThrottle: como si el último enlace hubiera salido hace una hora.
func (r *clientRig) forgetThrottle(userID string) {
	if err := r.db.Model(&domain.AccountLink{}).Where("user_id = ?", userID).
		Update("created_at", time.Now().Add(-time.Hour)).Error; err != nil {
		r.t.Fatal(err)
	}
}

// Restablecer la contraseña cierra lo que había; confirmar un correo desde la
// propia sesión, no.
func TestResettingThePasswordClosesTokensAndPasskeys(t *testing.T) {
	r, box := newMailRig(t)
	id := r.confirmedUser("team")
	session := r.token(id)
	code, body := r.call("POST", "/api/v1/auth/tokens", session, `{"name":"laptop","scopes":[]}`)
	var minted domain.APIResponse[domain.CreateTokenResult]
	_ = json.Unmarshal([]byte(body), &minted)
	pat := minted.Data.Value
	if pat == "" {
		t.Fatalf("token → %d %s", code, body)
	}
	r.create(&domain.Passkey{ID: uuid.NewString(), UserID: id, CredentialID: []byte("cred"), PublicKey: []byte("key")})
	me := func() int { c, _ := r.call("GET", "/api/v1/auth/me", pat, ""); return c }

	r.call("PATCH", "/api/v1/auth/me", session, `{"email":"moved@blue.test"}`)
	if code := r.confirm(session, box.token("moved@blue.test", "confirm-email", time.Second)); code != 200 || me() != 200 {
		t.Fatalf("confirming from the session → %d, token %d", code, me())
	}

	r.call("POST", "/api/v1/public/account/forgot", "", `{"login":"moved@blue.test"}`)
	link := box.token("moved@blue.test", "reset-password", 5*time.Second)
	_, body = r.call("POST", "/api/v1/public/account/inspect", "", `{"token":"`+link+`"}`)
	if !strings.Contains(body, `"name":"laptop"`) || !strings.Contains(body, `"passkeys":1`) {
		t.Fatalf("the page is not told what closes: %s", body)
	}
	if code, body := r.call("POST", "/api/v1/public/account/reset", "", `{"token":"`+link+`","password":"longpassword2"}`); code != 200 {
		t.Fatalf("reset → %d %s", code, body)
	}
	var keys int64
	r.db.Model(&domain.Passkey{}).Where("user_id = ?", id).Count(&keys)
	if me() != 401 || keys != 0 {
		t.Fatalf("after reset: token %d, passkeys %d", me(), keys)
	}
}

func TestASharedAccountsSignUpLinkIsNotHandedOut(t *testing.T) {
	for _, mail := range []string{"off", "down"} {
		t.Run(mail, func(t *testing.T) {
			box := &outbox{down: true}
			if mail == "off" {
				t.Cleanup(adapterhttp.UseMailer(nil))
			} else {
				t.Cleanup(adapterhttp.UseMailer(box))
			}
			r := newClientRig(t)
			_, body := r.invite("new@blue.test", r.spaceA)
			first := account(body)
			if first.Link == "" {
				t.Fatalf("the only organization gets the link: %s", body)
			}
			org, admin := r.secondOrg()
			code, body := r.call("POST", "/api/v1/organizations/"+org+"/accounts", admin,
				`{"name":"Someone","email":"new@blue.test","role":"member"}`)
			if got := account(body); code != 201 || got.Link != "" || !got.LinkWithheld {
				t.Fatalf("second organization → %d %s", code, body)
			}
			// The link given before the second organization added them is dead too.
			_, link, _ := strings.Cut(first.Link, "#")
			if code, body := r.call("POST", "/api/v1/public/account/welcome", "",
				`{"token":"`+link+`","username":"newperson","password":"longpassword1"}`); code != 410 {
				t.Fatalf("the earlier link → %d %s", code, body)
			}
		})
	}
}

func TestAddingASpaceToAnUnconfirmedAccountSendsTheLinkOrSaysSo(t *testing.T) {
	r, box := newMailRig(t)
	id := r.user("old")
	email := r.emailOf(id)
	r.invite(email, r.spaceA)
	first := box.token(email, "confirm-email", time.Second)
	r.forgetThrottle(id)

	put := func() (int, domain.CreateAccountResponse) {
		code, body := r.call("PUT", "/api/v1/organizations/"+r.org+"/clients/"+id, r.admin,
			`{"spaceIds":["`+r.spaceA+`","`+r.spaceB+`"]}`)
		return code, account(body)
	}
	code, got := put()
	if code != 200 || got.Status != domain.ClientAwaiting || !got.EmailSent || box.token(email, "confirm-email", time.Second) == first {
		t.Fatalf("with mail → %d %+v", code, got)
	}

	r.call("PUT", "/api/v1/organizations/"+r.org+"/clients/"+id, r.admin, `{"spaceIds":["`+r.spaceA+`"]}`)
	r.forgetThrottle(id)
	box.setDown(true)
	if code, got := put(); code != 200 || got.Status != domain.ClientAwaiting || got.EmailSent {
		t.Fatalf("without mail → %d %+v", code, got)
	}
}

func TestWaitingForConfirmationIsExplained(t *testing.T) {
	r, box := newMailRig(t)
	inviter := "admin"
	client, member := r.user("client"), r.user("member")
	for id, send := range map[string]func(string){
		client: func(email string) { r.invite(email, r.spaceA) },
		member: func(email string) { r.addMember(email) },
	} {
		email, tok := r.emailOf(id), r.token(id)
		waiting := func() bool {
			_, body := r.call("GET", "/api/v1/auth/awaiting", tok, "")
			return strings.Contains(body, `"waiting":true`)
		}
		if waiting() {
			t.Fatal("waiting before anyone invited")
		}
		send(email)
		mail := box.last(email)
		if !strings.Contains(mail.Text, inviter) || !strings.Contains(mail.Text, "Acme") {
			t.Fatalf("who and what are missing: %s", mail.Text)
		}
		if !waiting() {
			t.Fatal("not told it is waiting")
		}
		if code := r.confirm(tok, box.token(email, "confirm-email", time.Second)); code != 200 || waiting() {
			t.Fatalf("after confirming → %d, waiting %v", code, waiting())
		}
	}
}

func TestAFailedConfirmationEmailIsReported(t *testing.T) {
	r, box := newMailRig(t)
	id, tok := r.signUp(box, r.spaceA, "first@blue.test", "first")
	taken := r.emailOf(r.user("someone"))
	patch := func(email string) (int, string) {
		return r.call("PATCH", "/api/v1/auth/me", tok, `{"email":"`+email+`"}`)
	}

	box.setDown(true)
	c1, b1 := patch("next@blue.test")
	c2, b2 := patch(taken)
	if c1 != 503 || !strings.Contains(b1, "email-not-sent") || c1 != c2 || b1 != b2 {
		t.Fatalf("free %d %s / taken %d %s", c1, b1, c2, b2)
	}
	box.setDown(false)
	if code, body := patch("next@blue.test"); code != 200 || box.token("next@blue.test", "confirm-email", time.Second) == "" {
		t.Fatalf("retry → %d %s", code, body)
	}
	r.forgetThrottle(id)
	patch(taken)
	if mail := box.last(taken); mail.To == "" || strings.Contains(mail.Text, "confirm-email#") {
		t.Fatalf("the owner of the address gets a notice without a link: %q", mail.Text)
	}
}
