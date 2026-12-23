package http

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

/*
Signed-in devices (command-and-control-743), seen from outside: real sign-in,
real middleware, real migration.
*/

const (
	firefoxLinux  = "Mozilla/5.0 (X11; Linux x86_64; rv:152.0) Gecko/20100101 Firefox/152.0"
	sessionsRoute = "/api/v1/auth/sessions"
)

type device struct{ access, refresh string }

func deviceSetup(t *testing.T) *pcFixture {
	t.Helper()
	f := pcSetup(t)
	hashed, err := repository.HashPassword("una-buena-8")
	if err != nil {
		t.Fatal(err)
	}
	if err := f.db.Exec("UPDATE users SET password = ?", hashed).Error; err != nil {
		t.Fatal(err)
	}
	return f
}

func (f *pcFixture) authCall(method, path, bearer, userAgent, body string) (int, []byte) {
	req := httptest.NewRequest(method, path, strings.NewReader(body))
	req.RemoteAddr = "203.0.113.9:4000"
	if userAgent != "" {
		req.Header.Set("User-Agent", userAgent)
	}
	if bearer != "" {
		req.Header.Set("Authorization", "Bearer "+bearer)
	}
	w := httptest.NewRecorder()
	f.r.ServeHTTP(w, req)
	return w.Code, w.Body.Bytes()
}

func (f *pcFixture) signIn(t *testing.T, user, userAgent, extra string) device {
	t.Helper()
	code, raw := f.authCall("POST", "/api/v1/auth/login", "", userAgent,
		`{"username":"`+user+`","password":"una-buena-8"`+extra+`}`)
	var out domain.APIResponse[domain.AuthResponse]
	if err := json.Unmarshal(raw, &out); err != nil || code != http.StatusOK {
		t.Fatalf("sign in: %d %s", code, raw)
	}
	return device{out.Data.AccessToken, out.Data.RefreshToken}
}

func (f *pcFixture) renew(userAgent, body string, d device) (int, device) {
	code, raw := f.authCall("POST", "/api/v1/auth/refresh", d.refresh, userAgent, body)
	var out domain.APIResponse[domain.AuthRefreshResponse]
	_ = json.Unmarshal(raw, &out)
	return code, device{out.Data.AccessToken, out.Data.RefreshToken}
}

func (f *pcFixture) devices(t *testing.T, d device) []domain.DeviceSession {
	t.Helper()
	code, raw := f.authCall("GET", sessionsRoute, d.access, "", "")
	var out domain.APIResponse[[]domain.DeviceSession]
	if err := json.Unmarshal(raw, &out); err != nil || code != http.StatusOK {
		t.Fatalf("list devices: %d %s", code, raw)
	}
	return out.Data
}

func current(t *testing.T, list []domain.DeviceSession) domain.DeviceSession {
	t.Helper()
	var found []domain.DeviceSession
	for _, s := range list {
		if s.Current {
			found = append(found, s)
		}
	}
	if len(found) != 1 {
		t.Fatalf("want exactly one current device, got %+v", list)
	}
	return found[0]
}

func (f *pcFixture) alive(d device) int {
	code, _ := f.authCall("GET", "/api/v1/auth/me", d.access, "", "")
	return code
}

const phone = `,"device":{"kind":"android","name":"Pixel de Ana","os":"android","version":"0.3.0"}`

func TestTheListShowsEachDeviceAndMarksTheOneAsking(t *testing.T) {
	f := deviceSetup(t)
	web := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)
	android := f.signIn(t, "ana", "", phone)
	f.signIn(t, "bea", firefoxLinux, `,"client":"web"`)

	list := f.devices(t, web)
	if len(list) != 2 {
		t.Fatalf("ana sees her two devices and none of bea's: %+v", list)
	}
	mine := current(t, list)
	if mine.Kind != "web" || mine.DeviceName != "Firefox" || mine.DeviceOS != "linux" || mine.Version != "152" {
		t.Fatalf("the web session: %+v", mine)
	}
	other := current(t, f.devices(t, android))
	if other.ID == mine.ID || other.Kind != "android" || other.DeviceName != "Pixel de Ana" || other.Version != "0.3.0" {
		t.Fatalf("the phone: %+v", other)
	}
	if other.SignedInAt.IsZero() || other.LastUsedAt.IsZero() {
		t.Fatalf("no dates: %+v", other)
	}
	_, raw := f.authCall("GET", sessionsRoute, web.access, "", "")
	if strings.Contains(string(raw), "203.0.113.9") {
		t.Fatalf("an IP address is kept: %s", raw)
	}
}

func TestRenewingMovesLastUseAndTheAppVersionButNotTheSignIn(t *testing.T) {
	f := deviceSetup(t)
	android := f.signIn(t, "ana", "", phone)
	before := current(t, f.devices(t, android))
	time.Sleep(5 * time.Millisecond)
	code, renewed := f.renew("", `{"device":{"kind":"android","version":"0.4.0"}}`, android)
	if code != http.StatusOK {
		t.Fatalf("renew: %d", code)
	}
	list := f.devices(t, renewed)
	after := current(t, list)
	if len(list) != 1 || after.ID != before.ID || !after.LastUsedAt.After(before.LastUsedAt) ||
		!after.SignedInAt.Equal(before.SignedInAt) || after.Version != "0.4.0" || after.DeviceName != "Pixel de Ana" {
		t.Fatalf("before %+v, after %+v", before, list)
	}
}

func TestClosingADeviceCutsItAtOnceAndLeavesTheRest(t *testing.T) {
	f := deviceSetup(t)
	web := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)
	android := f.signIn(t, "ana", "", phone)
	id := current(t, f.devices(t, android)).ID

	if code, raw := f.authCall("DELETE", sessionsRoute+"/"+id, web.access, "", ""); code != http.StatusOK {
		t.Fatalf("close: %d %s", code, raw)
	}
	code, raw := f.authCall("GET", "/api/v1/auth/me", android.access, "", "")
	if code != http.StatusUnauthorized || !strings.Contains(string(raw), "expired-token") {
		t.Fatalf("the closed device keeps its access token: %d %s", code, raw)
	}
	if code, _ := f.renew("", "", android); code != http.StatusUnauthorized {
		t.Fatalf("the closed device renews: %d", code)
	}
	if code, _ := f.authCall("POST", "/api/v1/auth/url-ticket?scope=events", android.access, "", ""); code != http.StatusUnauthorized {
		t.Fatalf("the closed device gets a stream ticket: %d", code)
	}
	if got := f.alive(web); got != http.StatusOK {
		t.Fatalf("the other device fell too: %d", got)
	}
	if list := f.devices(t, web); len(list) != 1 {
		t.Fatalf("the closed one is still listed: %+v", list)
	}
}

func TestNobodySeesOrClosesAnotherPersonsDevices(t *testing.T) {
	f := deviceSetup(t)
	ana := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)
	// bea is a superadmin: that opens no door here.
	bea := f.signIn(t, "bea", firefoxLinux, `,"client":"web"`)
	id := current(t, f.devices(t, ana)).ID

	if code, raw := f.authCall("DELETE", sessionsRoute+"/"+id, bea.access, "", ""); code != http.StatusNotFound {
		t.Fatalf("bea closing ana's device: %d %s", code, raw)
	}
	if code, _ := f.authCall("DELETE", sessionsRoute, bea.access, "", ""); code != http.StatusOK {
		t.Fatalf("bea closing her others: %d", code)
	}
	if got := f.alive(ana); got != http.StatusOK {
		t.Fatalf("ana was signed out by bea: %d", got)
	}
	if code, _ := f.renew("", "", ana); code != http.StatusOK {
		t.Fatalf("ana cannot renew: %d", code)
	}
}

func TestClosingTheOthersKeepsThisOne(t *testing.T) {
	f := deviceSetup(t)
	web := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)
	first := f.signIn(t, "ana", "", phone)
	second := f.signIn(t, "ana", firefoxLinux, "")

	if code, raw := f.authCall("DELETE", sessionsRoute, web.access, "", ""); code != http.StatusOK {
		t.Fatalf("close the others: %d %s", code, raw)
	}
	if f.alive(first) != http.StatusUnauthorized || f.alive(second) != http.StatusUnauthorized {
		t.Fatal("another device is still in")
	}
	list := f.devices(t, web)
	if len(list) != 1 || !list[0].Current {
		t.Fatalf("what is left: %+v", list)
	}
	if code, _ := f.renew("", "", web); code != http.StatusOK {
		t.Fatalf("this device cannot renew: %d", code)
	}
}

func TestSessionsFromBeforeShowAsUnknownAndStayOpen(t *testing.T) {
	f := deviceSetup(t)
	// A session as the previous version left it: a refresh row, no family row,
	// and an access token that names no session.
	old, err := repository.GenerateTokensFor("u-ana", "ana", false, nil, false)
	if err != nil {
		t.Fatal(err)
	}
	signedIn := time.Now().Add(-48 * time.Hour).UTC().Truncate(time.Second)
	if err := f.db.Create(&domain.RefreshSession{ID: old.RefreshID, UserID: "u-ana", FamilyID: old.RefreshID,
		ExpiresAt: old.RefreshExpiresAt, CreatedAt: signedIn}).Error; err != nil {
		t.Fatal(err)
	}
	legacy := device{old.AccessToken, old.RefreshToken}
	web := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)

	var unknown domain.DeviceSession
	for _, s := range f.devices(t, web) {
		if !s.Current {
			unknown = s
		}
	}
	if unknown.ID != old.RefreshID || unknown.Kind != "" || unknown.DeviceName != "" || !unknown.SignedInAt.Equal(signedIn) {
		t.Fatalf("the old session: %+v", unknown)
	}
	// Its access token still works; asking for the list sends it to renew.
	if got := f.alive(legacy); got != http.StatusOK {
		t.Fatalf("the migration signed it out: %d", got)
	}
	if code, raw := f.authCall("DELETE", sessionsRoute, legacy.access, "", ""); code != http.StatusUnauthorized ||
		!strings.Contains(string(raw), "expired-token") {
		t.Fatalf("closing the others without knowing which one asks: %d %s", code, raw)
	}
	code, renewed := f.renew("", "", legacy)
	if code != http.StatusOK {
		t.Fatalf("renew: %d", code)
	}
	after := current(t, f.devices(t, renewed))
	if after.ID != old.RefreshID || after.Kind != "" || !after.SignedInAt.Equal(signedIn) {
		t.Fatalf("after renewing: %+v", after)
	}
	// And it can be closed like any other.
	if code, raw := f.authCall("DELETE", sessionsRoute+"/"+old.RefreshID, web.access, "", ""); code != http.StatusOK {
		t.Fatalf("close the old one: %d %s", code, raw)
	}
	if code, _ := f.renew("", "", renewed); code != http.StatusUnauthorized {
		t.Fatalf("the old one renews after being closed: %d", code)
	}
}

func TestClosingTheSessionThatConnectedAComputerDisconnectsIt(t *testing.T) {
	f := deviceSetup(t)
	desktop := f.signIn(t, "ana", "", `,"device":{"kind":"desktop","name":"portatil","os":"linux"}`)
	web := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)
	connected := f.must(t, 200, "POST", "/api/v1/linked-pc", desktop.access, "", map[string]any{"name": "portatil", "os": "linux"})
	token := str(connected, "token")
	f.must(t, 200, "GET", "/api/v1/linked-pc-agent/me", token, "", nil)

	// Closing some other device leaves it connected.
	other := f.signIn(t, "ana", "", phone)
	f.must(t, 200, "DELETE", sessionsRoute+"/"+current(t, f.devices(t, other)).ID, web.access, "", nil)
	f.must(t, 200, "GET", "/api/v1/linked-pc-agent/me", token, "", nil)

	f.must(t, 200, "DELETE", sessionsRoute+"/"+current(t, f.devices(t, desktop)).ID, web.access, "", nil)
	f.must(t, 401, "GET", "/api/v1/linked-pc-agent/me", token, "", nil)
}

func TestAPersonalTokenCannotListDevices(t *testing.T) {
	f := deviceSetup(t)
	code, raw := f.authCall("POST", "/api/v1/auth/tokens", f.signIn(t, "ana", "", "").access, "",
		`{"name":"agent","scopes":[]}`)
	var out domain.APIResponse[map[string]any]
	_ = json.Unmarshal(raw, &out)
	pat, _ := out.Data["value"].(string)
	if pat == "" {
		t.Fatalf("no token: %d %s", code, raw)
	}
	if code, raw := f.authCall("GET", sessionsRoute, pat, "", ""); code != http.StatusForbidden {
		t.Fatalf("a personal token listing devices: %d %s", code, raw)
	}
}
