package http

import (
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/binary"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/go-webauthn/webauthn/protocol/webauthncbor"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

/*
Passkeys seen from outside, with a virtual authenticator that signs for real:
the same bytes a browser would send, so the whole verification runs.
*/

const (
	webOrigin = "https://cac.guz-studio.dev"
	rpID      = "cac.guz-studio.dev"

	userPresent  = 0x01
	userVerified = 0x04
	attested     = 0x40
)

var b64 = base64.RawURLEncoding.EncodeToString

type authenticator struct {
	key    *ecdsa.PrivateKey
	id     []byte
	handle string
	count  uint32
	// What a test bends.
	origin, rp string
	flags      byte
}

func newAuthenticator(t *testing.T, handle string) *authenticator {
	t.Helper()
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	id := make([]byte, 32)
	_, _ = rand.Read(id)
	return &authenticator{key: key, id: id, handle: handle, origin: webOrigin, rp: rpID, flags: userPresent | userVerified}
}

func (a *authenticator) clientData(kind, challenge string) []byte {
	raw, _ := json.Marshal(map[string]any{"type": kind, "challenge": challenge, "origin": a.origin, "crossOrigin": false})
	return raw
}

func (a *authenticator) authData(flags byte) []byte {
	hash := sha256.Sum256([]byte(a.rp))
	out := append(hash[:], flags)
	return binary.BigEndian.AppendUint32(out, a.count)
}

func (a *authenticator) create(t *testing.T, challenge string) string {
	t.Helper()
	point, err := a.key.PublicKey.Bytes()
	if err != nil {
		t.Fatal(err)
	}
	cose, err := webauthncbor.Marshal(map[int]any{1: 2, 3: -7, -1: 1, -2: point[1:33], -3: point[33:]})
	if err != nil {
		t.Fatal(err)
	}
	data := a.authData(a.flags | attested)
	data = append(data, make([]byte, 16)...)
	data = binary.BigEndian.AppendUint16(data, uint16(len(a.id)))
	data = append(append(data, a.id...), cose...)
	object, err := webauthncbor.Marshal(map[string]any{"fmt": "none", "attStmt": map[string]any{}, "authData": data})
	if err != nil {
		t.Fatal(err)
	}
	return a.envelope(map[string]any{
		"clientDataJSON": b64(a.clientData("webauthn.create", challenge)), "attestationObject": b64(object), "transports": []string{"internal"},
	})
}

func (a *authenticator) get(t *testing.T, challenge string) string {
	t.Helper()
	data := a.authData(a.flags)
	client := a.clientData("webauthn.get", challenge)
	clientHash := sha256.Sum256(client)
	digest := sha256.Sum256(append(append([]byte{}, data...), clientHash[:]...))
	sig, err := ecdsa.SignASN1(rand.Reader, a.key, digest[:])
	if err != nil {
		t.Fatal(err)
	}
	return a.envelope(map[string]any{
		"clientDataJSON": b64(client), "authenticatorData": b64(data), "signature": b64(sig), "userHandle": b64([]byte(a.handle)),
	})
}

func (a *authenticator) envelope(response map[string]any) string {
	raw, _ := json.Marshal(map[string]any{
		"id": b64(a.id), "rawId": b64(a.id), "type": "public-key", "response": response, "clientExtensionResults": map[string]any{},
	})
	return string(raw)
}

type ceremony struct{ id, challenge, raw string }

func (f *desktopFixture) ceremony(t *testing.T, path, body, bearer string) ceremony {
	t.Helper()
	rec := f.post(t, path, body, "", bearer)
	var out struct {
		Data struct {
			CeremonyID string `json:"ceremonyId"`
			Options    struct {
				PublicKey struct {
					Challenge string `json:"challenge"`
				} `json:"publicKey"`
			} `json:"options"`
		} `json:"data"`
	}
	_ = json.Unmarshal(rec.Body.Bytes(), &out)
	if rec.Code != http.StatusOK || out.Data.CeremonyID == "" || out.Data.Options.PublicKey.Challenge == "" {
		t.Fatalf("%s → %d %s", path, rec.Code, rec.Body.String())
	}
	return ceremony{out.Data.CeremonyID, out.Data.Options.PublicKey.Challenge, rec.Body.String()}
}

func answer(c ceremony, credential string) string {
	return fmt.Sprintf(`{"ceremonyId":%q,"credential":%s,"client":"web"}`, c.id, credential)
}

func passwordProof(password string) string { return fmt.Sprintf(`{"password":%q}`, password) }

// accessOf signs in with the password and returns the access token.
func (f *desktopFixture) accessOf(t *testing.T, user, password string) string {
	t.Helper()
	rec := f.post(t, "login", fmt.Sprintf(`{"username":%q,"password":%q,"client":"web"}`, user, password), "", "")
	return sessionOf(t, rec).AccessToken
}

func (f *desktopFixture) addPasskey(t *testing.T, bearer, password string, a *authenticator, name string) domain.PasskeyInfo {
	t.Helper()
	c := f.ceremony(t, "passkeys/options", passwordProof(password), bearer)
	rec := f.post(t, "passkeys", fmt.Sprintf(`{"ceremonyId":%q,"name":%q,"credential":%s}`, c.id, name, a.create(t, c.challenge)), "", bearer)
	var out domain.APIResponse[domain.PasskeyInfo]
	_ = json.Unmarshal(rec.Body.Bytes(), &out)
	if rec.Code != http.StatusCreated || out.Data.ID == "" {
		t.Fatalf("add → %d %s", rec.Code, rec.Body.String())
	}
	return out.Data
}

func (f *desktopFixture) passkeyLogin(t *testing.T, a *authenticator) *httptest.ResponseRecorder {
	t.Helper()
	c := f.ceremony(t, "passkey/options", "{}", "")
	return f.post(t, "passkey/login", answer(c, a.get(t, c.challenge)), "", "")
}

func (f *desktopFixture) passkeys(t *testing.T, bearer string) []domain.PasskeyInfo {
	t.Helper()
	rec := f.send(t, http.MethodGet, "passkeys", "", bearer)
	var out domain.APIResponse[[]domain.PasskeyInfo]
	_ = json.Unmarshal(rec.Body.Bytes(), &out)
	if rec.Code != http.StatusOK {
		t.Fatalf("list → %d %s", rec.Code, rec.Body.String())
	}
	return out.Data
}

func (f *desktopFixture) send(t *testing.T, method, path, body, bearer string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(method, "/api/v1/auth/"+path, strings.NewReader(body))
	req.RemoteAddr = "203.0.113.7:1234"
	if bearer != "" {
		req.Header.Set("Authorization", "Bearer "+bearer)
	}
	rec := httptest.NewRecorder()
	f.r.ServeHTTP(rec, req)
	return rec
}

func (f *desktopFixture) addBob(t *testing.T) {
	t.Helper()
	hash, _ := repository.HashPassword("bob-password")
	if err := f.db.Exec(`INSERT INTO users (id, username, email, name, password, created_at, updated_at)
		VALUES ('u-bob','bob','bob@x.io','Bob',?,now(),now())`, hash).Error; err != nil {
		t.Fatal(err)
	}
}

func wantError(t *testing.T, what string, rec *httptest.ResponseRecorder, status int, code string) {
	t.Helper()
	if rec.Code != status || errorOf(rec) != code {
		t.Errorf("%s → %d %s, want %d %s", what, rec.Code, rec.Body.String(), status, code)
	}
}

func TestAPasskeyIsRegisteredAndSignsIn(t *testing.T) {
	f := desktopSetup(t)
	ana := f.accessOf(t, "ana", anaPassword)
	a := newAuthenticator(t, "u-ana")

	options := f.ceremony(t, "passkeys/options", passwordProof(anaPassword), ana)
	for _, want := range []string{`"userVerification":"required"`, `"residentKey":"required"`, `"id":"cac.guz-studio.dev"`, `"name":"ana"`, `"displayName":"Ana"`} {
		if !strings.Contains(options.raw, want) {
			t.Errorf("registration options lack %s: %s", want, options.raw)
		}
	}
	added := f.addPasskey(t, ana, anaPassword, a, "  1Password  ")
	if list := f.passkeys(t, ana); len(list) != 1 || list[0].Name != "1Password" || list[0].ID != added.ID || list[0].LastUsedAt != nil {
		t.Fatalf("list: %+v", list)
	}
	login := f.ceremony(t, "passkey/options", "{}", "")
	if !strings.Contains(login.raw, `"userVerification":"required"`) || strings.Contains(login.raw, "allowCredentials") {
		t.Errorf("sign-in options must ask for verification and name nobody: %s", login.raw)
	}
	out := sessionOf(t, f.post(t, "passkey/login", answer(login, a.get(t, login.challenge)), "", ""))
	if out.Session.Username != "ana" || out.RefreshToken == "" {
		t.Fatalf("session: %+v", out.Session)
	}
	var family domain.SessionFamily
	if err := f.db.Where("user_id = 'u-ana'").Order("signed_in_at desc").First(&family).Error; err != nil || family.Kind != "web" {
		t.Errorf("the session is not a web device: %+v %v", family, err)
	}
	if list := f.passkeys(t, ana); list[0].LastUsedAt == nil {
		t.Error("last use was not recorded")
	}
	rec := f.send(t, http.MethodPatch, "passkeys/"+added.ID, `{"name":"Laptop"}`, ana)
	if rec.Code != http.StatusOK || f.passkeys(t, ana)[0].Name != "Laptop" {
		t.Errorf("rename → %d %s", rec.Code, rec.Body.String())
	}
}

func TestAPasskeyChallengeIsAnsweredOnce(t *testing.T) {
	f := desktopSetup(t)
	a := newAuthenticator(t, "u-ana")
	f.addPasskey(t, f.accessOf(t, "ana", anaPassword), anaPassword, a, "k")

	c := f.ceremony(t, "passkey/options", "{}", "")
	body := answer(c, a.get(t, c.challenge))
	sessionOf(t, f.post(t, "passkey/login", body, "", ""))
	wantError(t, "the same answer again", f.post(t, "passkey/login", body, "", ""), http.StatusGone, "passkey-expired")

	next := f.ceremony(t, "passkey/options", "{}", "")
	wantError(t, "an old signature on a new challenge",
		f.post(t, "passkey/login", answer(next, a.get(t, c.challenge)), "", ""), http.StatusUnauthorized, "passkey-failed")
	wantError(t, "a second try after a failure",
		f.post(t, "passkey/login", answer(next, a.get(t, next.challenge)), "", ""), http.StatusGone, "passkey-expired")
}

func TestAnExpiredPasskeyChallengeIsRefused(t *testing.T) {
	f := desktopSetup(t)
	ana := f.accessOf(t, "ana", anaPassword)
	a, b := newAuthenticator(t, "u-ana"), newAuthenticator(t, "u-ana")
	f.addPasskey(t, ana, anaPassword, a, "k")
	login := f.ceremony(t, "passkey/options", "{}", "")
	add := f.ceremony(t, "passkeys/options", passwordProof(anaPassword), ana)

	f.advance(domain.PasskeyCeremonyTTL + time.Second)
	wantError(t, "sign in", f.post(t, "passkey/login", answer(login, a.get(t, login.challenge)), "", ""), http.StatusGone, "passkey-expired")
	wantError(t, "add", f.post(t, "passkeys", answer(add, b.create(t, add.challenge)), "", ana), http.StatusGone, "passkey-expired")
}

func TestAForeignOriginOrRelyingPartyIsRefused(t *testing.T) {
	f := desktopSetup(t)
	ana := f.accessOf(t, "ana", anaPassword)
	a := newAuthenticator(t, "u-ana")
	f.addPasskey(t, ana, anaPassword, a, "k")

	for _, bend := range []struct{ origin, rp string }{
		{"https://evil.example", rpID},
		{"http://cac.guz-studio.dev", rpID},
		{"https://sub.cac.guz-studio.dev", rpID},
		{webOrigin, "guz-studio.dev"},
	} {
		a.origin, a.rp = bend.origin, bend.rp
		wantError(t, fmt.Sprintf("sign in from %+v", bend), f.passkeyLogin(t, a), http.StatusUnauthorized, "passkey-failed")

		other := newAuthenticator(t, "u-ana")
		other.origin, other.rp = bend.origin, bend.rp
		c := f.ceremony(t, "passkeys/options", passwordProof(anaPassword), ana)
		wantError(t, fmt.Sprintf("add from %+v", bend),
			f.post(t, "passkeys", answer(c, other.create(t, c.challenge)), "", ana), http.StatusBadRequest, "passkey-invalid")
	}
	if n := len(f.passkeys(t, ana)); n != 1 {
		t.Errorf("%d passkeys, want 1", n)
	}
}

func TestUserVerificationIsRequired(t *testing.T) {
	f := desktopSetup(t)
	ana := f.accessOf(t, "ana", anaPassword)
	a := newAuthenticator(t, "u-ana")
	f.addPasskey(t, ana, anaPassword, a, "k")

	a.flags = userPresent
	wantError(t, "sign in without verification", f.passkeyLogin(t, a), http.StatusUnauthorized, "passkey-failed")

	proof := f.ceremony(t, "passkeys/proof-options", "{}", ana)
	wantError(t, "proof without verification",
		f.post(t, "passkeys/options", answer(proof, a.get(t, proof.challenge)), "", ana), http.StatusForbidden, "reauth-failed")

	b := newAuthenticator(t, "u-ana")
	b.flags = userPresent
	c := f.ceremony(t, "passkeys/options", passwordProof(anaPassword), ana)
	wantError(t, "add without verification",
		f.post(t, "passkeys", answer(c, b.create(t, c.challenge)), "", ana), http.StatusBadRequest, "passkey-invalid")
}

func TestASignatureCounterThatDoesNotAdvanceIsRefused(t *testing.T) {
	f := desktopSetup(t)
	a := newAuthenticator(t, "u-ana")
	a.count = 5
	f.addPasskey(t, f.accessOf(t, "ana", anaPassword), anaPassword, a, "k")

	a.count = 9
	sessionOf(t, f.passkeyLogin(t, a))
	for _, count := range []uint32{9, 4, 0} {
		a.count = count
		wantError(t, fmt.Sprintf("counter %d after 9", count), f.passkeyLogin(t, a), http.StatusUnauthorized, "passkey-failed")
	}
	a.count = 10
	sessionOf(t, f.passkeyLogin(t, a))

	// A synced passkey never counts.
	synced := newAuthenticator(t, "u-ana")
	f.addPasskey(t, f.accessOf(t, "ana", anaPassword), anaPassword, synced, "s")
	sessionOf(t, f.passkeyLogin(t, synced))
	sessionOf(t, f.passkeyLogin(t, synced))
}

func TestAPendingAccountDoesNotSignInWithAPasskey(t *testing.T) {
	f := desktopSetup(t)
	a := newAuthenticator(t, "u-ana")
	f.addPasskey(t, f.accessOf(t, "ana", anaPassword), anaPassword, a, "k")
	f.db.Exec("UPDATE users SET setup_pending = true WHERE id = 'u-ana'")
	wantError(t, "pending account", f.passkeyLogin(t, a), http.StatusUnauthorized, "passkey-failed")
}

func TestAnotherPersonsPasskeyIsNotMine(t *testing.T) {
	f := desktopSetup(t)
	f.addBob(t)
	ana := f.accessOf(t, "ana", anaPassword)
	bob := f.accessOf(t, "bob", "bob-password")
	bobKey := newAuthenticator(t, "u-bob")
	bobs := f.addPasskey(t, bob, "bob-password", bobKey, "bob's")
	f.addPasskey(t, ana, anaPassword, newAuthenticator(t, "u-ana"), "ana's")

	if list := f.passkeys(t, ana); len(list) != 1 || list[0].Name != "ana's" {
		t.Errorf("ana sees %+v", list)
	}
	wantError(t, "rename it", f.send(t, http.MethodPatch, "passkeys/"+bobs.ID, `{"name":"mine"}`, ana), http.StatusNotFound, "passkey-not-found")
	wantError(t, "remove it", f.post(t, "passkeys/"+bobs.ID+"/remove", passwordProof(anaPassword), "", ana), http.StatusNotFound, "passkey-not-found")

	proof := f.ceremony(t, "passkeys/proof-options", "{}", ana)
	wantError(t, "prove with it",
		f.post(t, "passkeys/options", answer(proof, bobKey.get(t, proof.challenge)), "", ana), http.StatusForbidden, "reauth-failed")
	bobsProof := f.ceremony(t, "passkeys/proof-options", "{}", bob)
	wantError(t, "answer bob's proof",
		f.post(t, "passkeys/options", answer(bobsProof, bobKey.get(t, bobsProof.challenge)), "", ana), http.StatusForbidden, "reauth-failed")
	bobsAdd := f.ceremony(t, "passkeys/options", passwordProof("bob-password"), bob)
	wantError(t, "finish bob's registration",
		f.post(t, "passkeys", answer(bobsAdd, newAuthenticator(t, "u-bob").create(t, bobsAdd.challenge)), "", ana), http.StatusGone, "passkey-expired")

	bobKey.handle = "u-ana"
	wantError(t, "bob's key claiming to be ana", f.passkeyLogin(t, bobKey), http.StatusUnauthorized, "passkey-failed")

	c := f.ceremony(t, "passkeys/options", passwordProof(anaPassword), ana)
	stolen := *bobKey
	wantError(t, "registering a credential that exists",
		f.post(t, "passkeys", answer(c, stolen.create(t, c.challenge)), "", ana), http.StatusConflict, "passkey-exists")
	if list := f.passkeys(t, bob); len(list) != 1 || list[0].Name != "bob's" {
		t.Errorf("bob's passkey changed: %+v", list)
	}
}

func TestAddingAndRemovingAskForThePasswordOrAPasskey(t *testing.T) {
	f := desktopSetup(t)
	ana := f.accessOf(t, "ana", anaPassword)
	a := newAuthenticator(t, "u-ana")

	wantError(t, "no passkey to prove with", f.post(t, "passkeys/proof-options", "{}", "", ana), http.StatusConflict, "passkey-none")
	first := f.addPasskey(t, ana, anaPassword, a, "first")
	wantError(t, "add with nothing", f.post(t, "passkeys/options", "{}", "", ana), http.StatusForbidden, "reauth-failed")
	wantError(t, "add with a wrong password", f.post(t, "passkeys/options", passwordProof("not-the-one"), "", ana), http.StatusForbidden, "reauth-failed")
	wantError(t, "remove with nothing", f.post(t, "passkeys/"+first.ID+"/remove", "{}", "", ana), http.StatusForbidden, "reauth-failed")

	login := f.ceremony(t, "passkey/options", "{}", "")
	wantError(t, "a sign-in challenge as proof",
		f.post(t, "passkeys/options", answer(login, a.get(t, login.challenge)), "", ana), http.StatusForbidden, "reauth-failed")
	proof := f.ceremony(t, "passkeys/proof-options", "{}", ana)
	wantError(t, "a proof challenge as sign-in",
		f.post(t, "passkey/login", answer(proof, a.get(t, proof.challenge)), "", ""), http.StatusGone, "passkey-expired")

	// With the passkey instead of the password: add a second, remove the first.
	proof = f.ceremony(t, "passkeys/proof-options", "{}", ana)
	c := f.ceremony(t, "passkeys/options", answer(proof, a.get(t, proof.challenge)), ana)
	b := newAuthenticator(t, "u-ana")
	if rec := f.post(t, "passkeys", answer(c, b.create(t, c.challenge)), "", ana); rec.Code != http.StatusCreated {
		t.Fatalf("add after a passkey proof → %d %s", rec.Code, rec.Body.String())
	}
	proof = f.ceremony(t, "passkeys/proof-options", "{}", ana)
	if rec := f.post(t, "passkeys/"+first.ID+"/remove", answer(proof, b.get(t, proof.challenge)), "", ana); rec.Code != http.StatusOK {
		t.Fatalf("remove → %d %s", rec.Code, rec.Body.String())
	}
	wantError(t, "a removed passkey", f.passkeyLogin(t, a), http.StatusUnauthorized, "passkey-failed")
	sessionOf(t, f.passkeyLogin(t, b))
}

func TestPasskeyManagementIsForThePersonOnly(t *testing.T) {
	f := desktopSetup(t)
	for _, route := range []struct{ method, path string }{
		{http.MethodGet, "passkeys"}, {http.MethodPost, "passkeys"}, {http.MethodPost, "passkeys/options"},
		{http.MethodPost, "passkeys/proof-options"}, {http.MethodPatch, "passkeys/x"}, {http.MethodPost, "passkeys/x/remove"},
	} {
		if rec := f.send(t, route.method, route.path, "{}", ""); rec.Code != http.StatusUnauthorized {
			t.Errorf("%s %s without a session → %d", route.method, route.path, rec.Code)
		}
	}
}

func TestAtMostTwentyPasskeys(t *testing.T) {
	f := desktopSetup(t)
	ana := f.accessOf(t, "ana", anaPassword)
	for i := range domain.MaxPasskeys {
		f.db.Create(&domain.Passkey{ID: fmt.Sprint("p", i), UserID: "u-ana", CredentialID: []byte{byte(i), 1}, PublicKey: []byte{1}})
	}
	wantError(t, "one too many", f.post(t, "passkeys/options", passwordProof(anaPassword), "", ana), http.StatusConflict, "passkey-limit")
}

func TestWrongPasswordsGivenForAPasskeyLockTheAccount(t *testing.T) {
	f := desktopSetup(t)
	ana := f.accessOf(t, "ana", anaPassword)
	for range 8 {
		f.post(t, "passkeys/options", passwordProof("not-the-one"), "", ana)
	}
	wantError(t, "ninth proof", f.post(t, "passkeys/options", passwordProof(anaPassword), "", ana), http.StatusTooManyRequests, "rate-limited")
	wantError(t, "the login shares the count",
		f.post(t, "login", `{"username":"ana","password":"`+anaPassword+`"}`, "198.51.100.1", ""), http.StatusTooManyRequests, "rate-limited")
}

func TestFailedPasskeySignInsAreThrottledByIP(t *testing.T) {
	f := desktopSetup(t)
	a := newAuthenticator(t, "u-ana")
	f.addPasskey(t, f.accessOf(t, "ana", anaPassword), anaPassword, a, "k")
	stranger := newAuthenticator(t, "u-ana")
	for range 30 {
		f.passkeyLogin(t, stranger)
	}
	wantError(t, "after thirty failures", f.passkeyLogin(t, a), http.StatusTooManyRequests, "rate-limited")
	c := f.ceremony(t, "passkey/options", "{}", "")
	sessionOf(t, f.post(t, "passkey/login", answer(c, a.get(t, c.challenge)), "198.51.100.2", ""))
}

func TestAskingForPasskeyChallengesIsCappedByIP(t *testing.T) {
	f := desktopSetup(t)
	for range 120 {
		f.ceremony(t, "passkey/options", "{}", "")
	}
	wantError(t, "one more", f.post(t, "passkey/options", "{}", "", ""), http.StatusTooManyRequests, "rate-limited")
}

func TestAPasskeyApprovesTheDesktop(t *testing.T) {
	f := desktopSetup(t)
	a := newAuthenticator(t, "u-ana")
	f.addPasskey(t, f.accessOf(t, "ana", anaPassword), anaPassword, a, "k")
	v := verifierFor("passkey")
	request, other := f.start(t, v), f.start(t, verifierFor("other"))
	approve := func(requestID string, c ceremony) *httptest.ResponseRecorder {
		return f.post(t, "desktop/passkey/approve",
			fmt.Sprintf(`{"requestId":%q,"ceremonyId":%q,"credential":%s}`, requestID, c.id, a.get(t, c.challenge)), "", "")
	}
	ask := func(requestID string) ceremony {
		return f.ceremony(t, "desktop/passkey/options", fmt.Sprintf(`{"requestId":%q}`, requestID), "")
	}

	wantError(t, "a challenge for another request", approve(request, ask(other)), http.StatusGone, "passkey-expired")
	wantError(t, "a sign-in challenge", approve(request, f.ceremony(t, "passkey/options", "{}", "")), http.StatusGone, "passkey-expired")
	d := ask(request)
	wantError(t, "a desktop challenge as a web sign-in",
		f.post(t, "passkey/login", answer(d, a.get(t, d.challenge)), "", ""), http.StatusGone, "passkey-expired")

	a.origin = "https://evil.example"
	wantError(t, "foreign origin", approve(request, ask(request)), http.StatusUnauthorized, "passkey-failed")
	a.origin = webOrigin

	rec := approve(request, ask(request))
	var out domain.APIResponse[domain.ApproveDesktopSignInResponse]
	_ = json.Unmarshal(rec.Body.Bytes(), &out)
	if rec.Code != http.StatusOK || !strings.HasPrefix(out.Data.Redirect, "http://127.0.0.1:51234/callback?") {
		t.Fatalf("approve → %d %s", rec.Code, rec.Body.String())
	}
	session := sessionOf(t, f.exchange(t, codeOf(t, out.Data.Redirect), v))
	if session.Session.Username != "ana" {
		t.Errorf("session of %q", session.Session.Username)
	}
	var n int64
	f.db.Model(&domain.SessionFamily{}).Where("user_id = 'u-ana' AND kind = 'desktop'").Count(&n)
	if n != 1 {
		t.Errorf("%d desktop devices, want 1", n)
	}
	wantError(t, "approving twice", approve(request, ask(request)), http.StatusConflict, "already-approved")
}

func TestDeletingSomeoneDeletesTheirPasskeys(t *testing.T) {
	f := desktopSetup(t)
	f.addBob(t)
	f.addPasskey(t, f.accessOf(t, "ana", anaPassword), anaPassword, newAuthenticator(t, "u-ana"), "k")
	f.addPasskey(t, f.accessOf(t, "bob", "bob-password"), "bob-password", newAuthenticator(t, "u-bob"), "k")
	if _, err := repository.NewAuthRepository(f.db).DeleteUser("u-bob"); err != nil {
		t.Fatal(err)
	}
	var rows []domain.Passkey
	f.db.Find(&rows)
	if len(rows) != 1 || rows[0].UserID != "u-ana" {
		t.Errorf("left: %+v", rows)
	}
}

func TestAPersonalTokenDoesNotManagePasskeys(t *testing.T) {
	f := desktopSetup(t)
	// Only the desktop makes personal tokens.
	desktop := sessionOf(t, f.post(t, "login", `{"username":"ana","password":"`+anaPassword+`"}`, "", "")).AccessToken
	rec := f.post(t, "tokens", `{"name":"agent","scopes":[]}`, "", desktop)
	var out domain.APIResponse[map[string]any]
	_ = json.Unmarshal(rec.Body.Bytes(), &out)
	pat, _ := out.Data["value"].(string)
	if pat == "" {
		t.Fatalf("no token: %d %s", rec.Code, rec.Body.String())
	}
	for _, route := range []struct{ method, path string }{
		{http.MethodGet, "passkeys"}, {http.MethodPost, "passkeys"}, {http.MethodPost, "passkeys/options"},
		{http.MethodPost, "passkeys/proof-options"}, {http.MethodPatch, "passkeys/x"}, {http.MethodPost, "passkeys/x/remove"},
	} {
		// The token scopes already stop the writes; the handler stops the read.
		if rec := f.send(t, route.method, route.path, "{}", pat); rec.Code != http.StatusForbidden {
			t.Errorf("%s %s with a personal token → %d %s", route.method, route.path, rec.Code, rec.Body.String())
		}
	}
}

// A passkey sign-in is one more device: listed with its browser, and closing it
// shuts it out while the passkey stays.
func TestADeviceThatEnteredWithAPasskeyIsListedAndCanBeClosed(t *testing.T) {
	f := desktopSetup(t)
	ana := f.accessOf(t, "ana", anaPassword)
	a := newAuthenticator(t, "u-ana")
	f.addPasskey(t, ana, anaPassword, a, "laptop")
	c := f.ceremony(t, "passkey/options", "{}", "")
	req := httptest.NewRequest(http.MethodPost, "/api/v1/auth/passkey/login", strings.NewReader(answer(c, a.get(t, c.challenge))))
	req.Header.Set("User-Agent", firefoxLinux)
	login := httptest.NewRecorder()
	f.r.ServeHTTP(login, req)
	entered := sessionOf(t, login)

	rec := f.send(t, http.MethodGet, "sessions", "", entered.AccessToken)
	var out domain.APIResponse[[]domain.DeviceSession]
	_ = json.Unmarshal(rec.Body.Bytes(), &out)
	var id string
	for _, s := range out.Data {
		if s.Current && s.Kind == domain.SessionKindWeb && s.DeviceName == "Firefox" {
			id = s.ID
		}
	}
	if id == "" {
		t.Fatalf("the passkey session is not listed as web: %d %s", rec.Code, rec.Body.String())
	}
	if rec := f.send(t, http.MethodDelete, "sessions/"+id, "", ana); rec.Code != http.StatusOK {
		t.Fatalf("close → %d %s", rec.Code, rec.Body.String())
	}
	if rec := f.send(t, http.MethodGet, "passkeys", "", entered.AccessToken); rec.Code != http.StatusUnauthorized {
		t.Fatalf("the closed device still sees the passkeys: %d", rec.Code)
	}
	if got := len(f.passkeys(t, ana)); got != 1 {
		t.Fatalf("closing a device removed passkeys: %d", got)
	}
}
