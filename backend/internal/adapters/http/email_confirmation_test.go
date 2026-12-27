package http_test

import (
	"context"
	"encoding/json"
	"errors"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/google/uuid"

	adapterhttp "github.com/guz-studio/cac/backend/internal/adapters/http"
	"github.com/guz-studio/cac/backend/internal/core/domain"
)

type outbox struct {
	mu   sync.Mutex
	sent []domain.Email
	down bool
}

func (o *outbox) setDown(v bool) {
	o.mu.Lock()
	defer o.mu.Unlock()
	o.down = v
}

// last: el último correo a esa dirección.
func (o *outbox) last(to string) domain.Email {
	o.mu.Lock()
	defer o.mu.Unlock()
	for i := len(o.sent) - 1; i >= 0; i-- {
		if o.sent[i].To == to {
			return o.sent[i]
		}
	}
	return domain.Email{}
}

func (o *outbox) Send(_ context.Context, e domain.Email) error {
	o.mu.Lock()
	defer o.mu.Unlock()
	if o.down {
		return errors.New("mail is down")
	}
	o.sent = append(o.sent, e)
	return nil
}

// token espera el enlace de esa clase mandado a ese correo. Vacío si no llega.
func (o *outbox) token(to, page string, wait time.Duration) string {
	for end := time.Now().Add(wait); ; time.Sleep(20 * time.Millisecond) {
		o.mu.Lock()
		for i := len(o.sent) - 1; i >= 0; i-- {
			if _, rest, ok := strings.Cut(o.sent[i].Text, "/app/"+page+"#"); ok && o.sent[i].To == to {
				o.mu.Unlock()
				tok, _, _ := strings.Cut(rest, "\n")
				return tok
			}
		}
		o.mu.Unlock()
		if time.Now().After(end) {
			return ""
		}
	}
}

func newMailRig(t *testing.T) (*clientRig, *outbox) {
	t.Helper()
	box := &outbox{}
	t.Cleanup(adapterhttp.UseMailer(box))
	return newClientRig(t), box
}

// signUp: el alta completa de un cliente por el enlace que le llega.
func (r *clientRig) signUp(box *outbox, space, email, username string) (string, string) {
	r.t.Helper()
	code, body := r.invite(email, space)
	var out domain.APIResponse[domain.CreateAccountResponse]
	_ = json.Unmarshal([]byte(body), &out)
	link := box.token(email, "welcome", time.Second)
	if code != 201 || link == "" {
		r.t.Fatalf("invite → %d %s", code, body)
	}
	_, body = r.call("POST", "/api/v1/public/account/welcome", "",
		`{"token":"`+link+`","username":"`+username+`","password":"longpassword1"}`)
	var a domain.APIResponse[domain.AuthResponse]
	_ = json.Unmarshal([]byte(body), &a)
	return out.Data.UserID, a.Data.AccessToken
}

func (r *clientRig) invite(email, space string) (int, string) {
	return r.call("POST", "/api/v1/organizations/"+r.org+"/clients", r.admin,
		`{"name":"Someone","email":"`+email+`","spaceIds":["`+space+`"]}`)
}

func (r *clientRig) addMember(email string) (int, string) {
	return r.call("POST", "/api/v1/organizations/"+r.org+"/accounts", r.admin,
		`{"name":"Someone","email":"`+email+`","role":"member"}`)
}

func (r *clientRig) invitations(token string) []domain.InvitationResponse {
	r.t.Helper()
	_, body := r.call("GET", "/api/v1/invitations/", token, "")
	var out domain.APIResponse[[]domain.InvitationResponse]
	_ = json.Unmarshal([]byte(body), &out)
	return out.Data
}

func (r *clientRig) itemsOf(space, token string) int {
	code, _ := r.call("GET", "/api/v1/client/spaces/"+space+"/items", token, "")
	return code
}

func (r *clientRig) emailOf(userID string) string {
	var u domain.User
	if err := r.db.First(&u, "id = ?", userID).Error; err != nil {
		r.t.Fatal(err)
	}
	return u.Email
}

func (r *clientRig) confirm(token, link string) int {
	code, _ := r.call("POST", "/api/v1/auth/confirm-email", token, `{"token":"`+link+`"}`)
	return code
}

// El correo nuevo no cuenta hasta abrir el enlace que llega a él: lo que se
// asigne a ese correo mientras tanto no cae en esta cuenta.
func TestAnEmailChangeNeedsTheLinkSentToTheNewAddress(t *testing.T) {
	r, box := newMailRig(t)
	id, tok := r.signUp(box, r.spaceA, "first@blue.test", "first")
	before := r.emailOf(id)

	if code, body := r.call("PATCH", "/api/v1/auth/me", tok, `{"email":"Wanted@green.test"}`); code != 200 {
		t.Fatalf("patch → %d %s", code, body)
	}
	link := box.token("wanted@green.test", "confirm-email", 5*time.Second)
	if link == "" || r.emailOf(id) != before {
		t.Fatalf("link %q, email now %q", link, r.emailOf(id))
	}
	code, body := r.invite("wanted@green.test", r.spaceB)
	var out domain.APIResponse[domain.CreateAccountResponse]
	_ = json.Unmarshal([]byte(body), &out)
	if code != 201 || out.Data.UserID == id || r.itemsOf(r.spaceB, tok) != 404 {
		t.Fatalf("the space went to the wrong account: %d %s → %d", code, body, r.itemsOf(r.spaceB, tok))
	}
	// El enlace ya no puede quedarse con un correo que tiene dueño.
	if code := r.confirm(tok, link); code != 409 {
		t.Fatalf("confirming a taken address → %d", code)
	}
}

func TestConfirmingAnEmailTakesTheSessionOfThatAccount(t *testing.T) {
	r, box := newMailRig(t)
	id, tok := r.signUp(box, r.spaceA, "first@blue.test", "first")
	_, stranger := r.signUp(box, r.spaceA, "second@blue.test", "second")

	r.call("PATCH", "/api/v1/auth/me", tok, `{"email":"new@blue.test"}`)
	link := box.token("new@blue.test", "confirm-email", 5*time.Second)
	if code := r.confirm(stranger, link); code != 410 {
		t.Fatalf("another account used the link → %d", code)
	}
	if code := r.confirm("", link); code != 401 {
		t.Fatalf("without a session → %d", code)
	}
	if code := r.confirm(tok, link); code != 200 || r.emailOf(id) != "new@blue.test" {
		t.Fatalf("owner → %d, email %q", code, r.emailOf(id))
	}
}

// Una cuenta que ya existía y nunca confirmó su correo no recibe nada de otra
// organización hasta confirmarlo; lo que ya tenía lo conserva.
func TestAnUnconfirmedAccountMustConfirmBeforeASpaceArrives(t *testing.T) {
	r, box := newMailRig(t)
	id := r.user("old")
	email := r.emailOf(id)
	tok := r.token(id)

	code, body := r.invite(email, r.spaceB)
	if code != 201 || !strings.Contains(body, domain.ClientAwaiting) || r.itemsOf(r.spaceB, tok) == 200 {
		t.Fatalf("invite → %d %s, reads %d", code, body, r.itemsOf(r.spaceB, tok))
	}
	if _, body := r.call("GET", "/api/v1/client/spaces/", tok, ""); strings.Contains(body, r.spaceB) {
		t.Fatalf("spaces before confirming → %s", body)
	}
	if code, body := r.call("GET", "/api/v1/client/spaces/"+r.spaceB+"/items/"+r.other, tok, ""); code != 404 {
		t.Fatalf("item before confirming → %d %s", code, body)
	}
	// Una concesión a la espera no le cambia nada a la cuenta.
	if code, _ := r.call("GET", "/api/v1/task-spaces/", tok, ""); code == 403 {
		t.Fatal("waiting for a confirmation already restricted the account")
	}
	_, list := r.call("GET", "/api/v1/organizations/"+r.org+"/clients", r.admin, "")
	if !strings.Contains(list, `"awaitingConfirmation":true`) {
		t.Fatalf("list → %s", list)
	}
	link := box.token(email, "confirm-email", time.Second)
	if code := r.confirm(tok, link); code != 200 {
		t.Fatalf("confirm → %d", code)
	}
	if got := r.itemsOf(r.spaceB, tok); got != 200 {
		t.Fatalf("after confirming → %d", got)
	}
	// Ya confirmado, la siguiente es inmediata.
	if _, body := r.invite(email, r.spaceA); !strings.Contains(body, `"`+domain.ClientAssigned+`"`) || r.itemsOf(r.spaceA, tok) != 200 {
		t.Fatalf("second invite → %s", body)
	}
}

func TestAMemberInvitationByEmailWaitsForTheConfirmation(t *testing.T) {
	r, box := newMailRig(t)
	id := r.user("outsider")
	email := r.emailOf(id)
	tok := r.token(id)

	if code, body := r.addMember(email); code != 201 {
		t.Fatalf("add → %d %s", code, body)
	}
	var inv domain.OrgInvitation
	if err := r.db.First(&inv, "invited_user_id = ?", id).Error; err != nil {
		t.Fatal(err)
	}
	if n := len(r.invitations(tok)); n != 0 {
		t.Fatalf("visible before confirming: %d", n)
	}
	if code, body := r.call("POST", "/api/v1/invitations/"+inv.ID+"/accept", tok, "{}"); code != 404 {
		t.Fatalf("accept before confirming → %d %s", code, body)
	}
	link := box.token(email, "confirm-email", time.Second)
	// Volver a invitar manda el enlace otra vez en lugar de fallar.
	if err := r.db.Model(&domain.AccountLink{}).Where("user_id = ?", id).
		Update("created_at", time.Now().Add(-time.Hour)).Error; err != nil {
		t.Fatal(err)
	}
	if code, body := r.addMember(email); code != 201 || box.token(email, "confirm-email", time.Second) == link {
		t.Fatalf("invite again → %d %s", code, body)
	}
	if code := r.confirm(tok, box.token(email, "confirm-email", time.Second)); code != 200 {
		t.Fatalf("confirm → %d", code)
	}
	if n := len(r.invitations(tok)); n != 1 {
		t.Fatalf("after confirming: %d", n)
	}
	// Cambiar de correo deja la invitación sin efecto.
	r.db.Model(&domain.User{}).Where("id = ?", id).Update("email", "else@blue.test")
	if code, _ := r.call("POST", "/api/v1/invitations/"+inv.ID+"/accept", tok, "{}"); code != 404 {
		t.Fatalf("accept with another address → %d", code)
	}
}

// Quien termina el alta con un enlace que le dio a mano el admin ve lo que le
// asignaron, pero su correo sigue sin confirmar para todo lo demás.
func TestALinkHandedOverByTheAdminDoesNotConfirmTheEmail(t *testing.T) {
	r, box := newMailRig(t)
	id, _ := r.signUp(box, r.spaceA, "first@blue.test", "first")
	var u domain.User
	r.db.First(&u, "id = ?", id)
	if !u.EmailConfirmed() {
		t.Fatal("the emailed welcome link did not confirm")
	}

	// El mismo camino sin correo: el admin recibe el enlace y lo pasa.
	t.Cleanup(adapterhttp.UseMailer(nil))
	off := newClientRig(t)
	code, body := off.invite("hand@blue.test", off.spaceA)
	var out domain.APIResponse[domain.CreateAccountResponse]
	_ = json.Unmarshal([]byte(body), &out)
	_, link, _ := strings.Cut(out.Data.Link, "#")
	_, body = off.call("POST", "/api/v1/public/account/welcome", "",
		`{"token":"`+link+`","username":"handed","password":"longpassword1"}`)
	var a domain.APIResponse[domain.AuthResponse]
	_ = json.Unmarshal([]byte(body), &a)
	if code != 201 || off.itemsOf(off.spaceA, a.Data.AccessToken) != 200 {
		t.Fatalf("handed link → %d, reads %d", code, off.itemsOf(off.spaceA, a.Data.AccessToken))
	}
	var handed domain.User
	off.db.First(&handed, "id = ?", out.Data.UserID)
	if handed.EmailConfirmed() {
		t.Fatal("a link handed by the admin confirmed the address")
	}

}

func TestPendingMemberInvitationIsWithdrawnWhenInvitedAsClient(t *testing.T) {
	r := newClientRig(t)
	id := r.confirmedUser("maybe")
	email := r.emailOf(id)
	tok := r.token(id)
	r.addMember(email)
	invs := r.invitations(tok)
	if len(invs) != 1 {
		t.Fatalf("setup: %d invitations", len(invs))
	}
	if code, body := r.invite(email, r.spaceA); code != 201 {
		t.Fatalf("invite → %d %s", code, body)
	}
	if code, body := r.call("POST", "/api/v1/invitations/"+invs[0].ID+"/accept", tok, "{}"); code == 200 {
		t.Fatalf("the member invitation was still alive: %s", body)
	}
}

func TestOldNotificationsOfALeftOrganizationAreNotShown(t *testing.T) {
	r := newClientRig(t)
	other := &domain.Organization{Name: "Other", Slug: "o-" + uuid.NewString()[:8]}
	other.ID = uuid.NewString()
	r.create(other)
	id := r.confirmedUser("max")
	r.create(&domain.OrgMembership{OrgID: other.ID, UserID: id, Role: domain.OrgRoleAdmin})
	note := func(org, title string) {
		n := &domain.Notification{UserID: id, OrgID: org, Kind: "mention", Title: title}
		n.ID = uuid.NewString()
		r.create(n)
	}
	note(r.org, "old team matter")
	note(other.ID, "still mine")
	email := r.emailOf(id)
	r.invite(email, r.spaceA)

	tok := r.token(id, domain.OrgMembershipClaim{OrgID: other.ID, Role: domain.OrgRoleAdmin})
	code, body := r.call("GET", "/api/v1/notifications/", tok, "")
	if code != 200 || !strings.Contains(body, "still mine") || strings.Contains(body, "old team matter") {
		t.Fatalf("notifications → %d %s", code, body)
	}
}

func TestChangingTheEmailAnswersTheSameWhetherItIsTaken(t *testing.T) {
	r, box := newMailRig(t)
	id, tok := r.signUp(box, r.spaceA, "first@blue.test", "first")
	taken := r.emailOf(r.user("someone"))

	c1, b1 := r.call("PATCH", "/api/v1/auth/me", tok, `{"email":"`+taken+`"}`)
	c2, b2 := r.call("PATCH", "/api/v1/auth/me", tok, `{"email":"nobody@blue.test"}`)
	if c1 != 200 || c1 != c2 || b1 != b2 {
		t.Fatalf("taken %d %s / free %d %s", c1, b1, c2, b2)
	}
	if box.token("nobody@blue.test", "confirm-email", 5*time.Second) == "" {
		t.Fatal("no link to the free address")
	}
	if box.token(taken, "confirm-email", 200*time.Millisecond) != "" || r.emailOf(id) != "first@blue.test" {
		t.Fatal("something went to the taken address")
	}
}
