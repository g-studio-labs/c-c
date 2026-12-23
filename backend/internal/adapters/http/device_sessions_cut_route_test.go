package http

import (
	"bufio"
	"context"
	"net/http"
	"net/http/httptest"
	"sort"
	"strings"
	"sync"
	"testing"
	"time"

	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/adapters/handler"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

/*
What closing a device cuts besides the API (command-and-control-743): open
streams, URL tickets, the QR sign-in and the push notifications.
*/

const streamRoute = "/test/events"

func (f *pcFixture) withStream() {
	f.r.Get(streamRoute, handler.NewEventsHandler(f.hub, nil, nil).Stream)
}

func (f *pcFixture) close(t *testing.T, by device, closing device) {
	t.Helper()
	id := current(t, f.devices(t, closing)).ID
	if code, raw := f.authCall("DELETE", sessionsRoute+"/"+id, by.access, "", ""); code != http.StatusOK {
		t.Fatalf("close: %d %s", code, raw)
	}
}

func (f *pcFixture) ticket(t *testing.T, d device) string {
	t.Helper()
	code, data, raw := f.call("POST", "/api/v1/auth/url-ticket?scope=events", d.access, "", nil)
	if code != http.StatusOK {
		t.Fatalf("ticket: %d %s", code, raw)
	}
	return str(data, "ticket")
}

func TestClosingADeviceEndsItsOpenStreams(t *testing.T) {
	f := deviceSetup(t)
	f.withStream()
	web := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)
	android := f.signIn(t, "ana", "", phone)
	server := httptest.NewServer(f.r)
	defer server.Close()
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	req, _ := http.NewRequestWithContext(ctx, "GET", server.URL+streamRoute, nil)
	req.Header.Set("Authorization", "Bearer "+android.access)
	res, err := http.DefaultClient.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	defer res.Body.Close()
	lines := bufio.NewScanner(res.Body)
	if res.StatusCode != http.StatusOK || !lines.Scan() {
		t.Fatalf("the stream did not open: %d", res.StatusCode)
	}

	f.close(t, web, android)

	var seen []string
	for lines.Scan() {
		seen = append(seen, lines.Text())
	}
	if lines.Err() != nil || !strings.Contains(strings.Join(seen, "\n"), "event: "+service.SessionRevokedEvent) {
		t.Fatalf("the stream of the closed device stays open: %v %q", lines.Err(), seen)
	}
}

func TestAClosedDeviceCannotOpenAStreamWithItsTicketOrItsToken(t *testing.T) {
	f := deviceSetup(t)
	f.withStream()
	web := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)
	android := f.signIn(t, "ana", "", phone)
	ticket := f.ticket(t, android)
	f.close(t, web, android)

	// Already cancelled: a stream that opens anyway returns at once with 200.
	gone, cancel := context.WithCancel(context.Background())
	cancel()
	open := func(query, bearer string) int {
		req := httptest.NewRequest("GET", streamRoute+query, nil).WithContext(gone)
		if bearer != "" {
			req.Header.Set("Authorization", "Bearer "+bearer)
		}
		w := httptest.NewRecorder()
		f.r.ServeHTTP(w, req)
		return w.Code
	}
	if got := open("?token="+ticket, ""); got != http.StatusUnauthorized {
		t.Errorf("a ticket from the closed device opens a stream: %d", got)
	}
	if got := open("", android.access); got != http.StatusUnauthorized {
		t.Errorf("the closed device's token opens a stream: %d", got)
	}
	if got := open("?token="+f.ticket(t, web), ""); got != http.StatusOK {
		t.Errorf("the open device cannot use its ticket: %d", got)
	}
}

func TestClosingAPhoneThatEnteredByQRRemovesItFromTheComputer(t *testing.T) {
	f := deviceSetup(t)
	web := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)
	pc := f.connect(t)
	f.phone(t, pc)
	code, renewed := f.renew("", "", device{refresh: f.phone(t, pc)})
	if code != http.StatusOK {
		t.Fatalf("the phone does not renew: %d", code)
	}
	phones := func() int {
		list, _ := f.must(t, 200, "GET", "/api/v1/linked-pc/"+pc.id+"/phones", f.ana, "", nil)["list"].([]any)
		return len(list)
	}
	before := phones()

	f.close(t, web, renewed)

	if got := phones(); got != before-1 {
		t.Fatalf("the computer lists %d phones, had %d before closing one", got, before)
	}
}

func TestARefreshCrossingACloseGetsNothing(t *testing.T) {
	f := deviceSetup(t)
	web := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)
	android := f.signIn(t, "ana", "", phone)
	id := current(t, f.devices(t, android)).ID

	var renewed, closed int
	// The refresh stops after claiming its token and before saving the next one.
	f.interleave(t, "users",
		func() { renewed, _ = f.renew("", "", android) },
		func() { closed, _ = f.authCall("DELETE", sessionsRoute+"/"+id, web.access, "", "") })

	if closed != http.StatusOK || renewed == http.StatusOK {
		t.Fatalf("close %d, renewal %d: a closed session renewed", closed, renewed)
	}
}

type pushes struct {
	mu   sync.Mutex
	sent []string
}

func (p *pushes) Send(sub domain.PushSubscription, _ []byte, _ string, _ service.PushOptions) (int, error) {
	p.mu.Lock()
	defer p.mu.Unlock()
	p.sent = append(p.sent, sub.Endpoint[strings.LastIndex(sub.Endpoint, "/")+1:])
	return http.StatusCreated, nil
}

func (f *pcFixture) withPush() (notified func(user string) string) {
	transport := &pushes{}
	push := service.NewPushService(repository.NewPushRepository(f.db), "", "", "").WithTransport(transport, "public")
	InitNotificationRoutes(f.db, f.r, f.hub, push)
	return func(user string) string {
		transport.sent = nil
		push.Send(user, domain.PushMessage{Title: "hola"}, service.PushOptions{})
		sort.Strings(transport.sent)
		return strings.Join(transport.sent, " ")
	}
}

func (f *pcFixture) subscribe(d device, name string) int {
	code, _ := f.authCall("POST", "/api/v1/notifications/push/subscriptions", d.access, "",
		`{"endpoint":"https://fcm.googleapis.com/fcm/send/`+name+`","keys":{"p256dh":"p","auth":"a"}}`)
	return code
}

func (f *pcFixture) mustSubscribe(t *testing.T, d device, names ...string) {
	t.Helper()
	for _, name := range names {
		if code := f.subscribe(d, name); code != http.StatusNoContent {
			t.Fatalf("subscribe %s: %d", name, code)
		}
	}
}

// A row from before sessions were recorded.
func (f *pcFixture) oldSubscription(t *testing.T, user, name string) {
	t.Helper()
	err := f.db.Exec(`INSERT INTO push_subscriptions (id, user_id, endpoint, p256dh, auth, created_at, updated_at)
		VALUES (?, ?, ?, 'p', 'a', now(), now())`, "old-"+name, user, "https://fcm.googleapis.com/fcm/send/"+name).Error
	if err != nil {
		t.Fatal(err)
	}
}

func TestAClosedDeviceStopsGettingPushes(t *testing.T) {
	f := deviceSetup(t)
	notified := f.withPush()
	web := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)
	android := f.signIn(t, "ana", "", phone)
	tablet := f.signIn(t, "ana", "", phone)
	f.mustSubscribe(t, web, "web")
	f.mustSubscribe(t, android, "phone")
	f.mustSubscribe(t, tablet, "tablet")

	f.close(t, web, android)

	if got := notified("u-ana"); got != "tablet web" {
		t.Fatalf("after closing the phone, pushes go to %q", got)
	}
}

func TestClosingTheOthersLeavesPushesOnlyHere(t *testing.T) {
	f := deviceSetup(t)
	notified := f.withPush()
	web := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)
	android := f.signIn(t, "ana", "", phone)
	bea := f.signIn(t, "bea", firefoxLinux, `,"client":"web"`)
	f.mustSubscribe(t, web, "web")
	f.mustSubscribe(t, android, "phone")
	f.mustSubscribe(t, bea, "bea")
	f.oldSubscription(t, "u-ana", "forgotten")

	if code, raw := f.authCall("DELETE", sessionsRoute, web.access, "", ""); code != http.StatusOK {
		t.Fatalf("close the others: %d %s", code, raw)
	}

	if got := notified("u-ana"); got != "web" {
		t.Fatalf("after closing the others, pushes go to %q", got)
	}
	if got := notified("u-bea"); got != "bea" {
		t.Fatalf("another person's pushes changed: %q", got)
	}
}

func TestOldSubscriptionsStayUntilTheirOwnerClosesSomething(t *testing.T) {
	f := deviceSetup(t)
	notified := f.withPush()
	web := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)
	android := f.signIn(t, "ana", "", phone)
	f.oldSubscription(t, "u-ana", "old-ana")
	f.oldSubscription(t, "u-bea", "old-bea")
	f.mustSubscribe(t, web, "web")
	if got := notified("u-ana"); got != "old-ana web" {
		t.Fatalf("nobody closed anything, pushes go to %q", got)
	}

	f.close(t, web, android)

	if got := notified("u-ana"); got != "web" {
		t.Fatalf("an old subscription may be the closed device: %q", got)
	}
	if got := notified("u-bea"); got != "old-bea" {
		t.Fatalf("someone who closed nothing lost pushes: %q", got)
	}
}

func TestSubscribingAgainMovesThePushToTheNewSession(t *testing.T) {
	f := deviceSetup(t)
	notified := f.withPush()
	before := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)
	after := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)
	f.mustSubscribe(t, before, "browser")
	f.mustSubscribe(t, after, "browser")

	f.close(t, after, before)

	if got := notified("u-ana"); got != "browser" {
		t.Fatalf("the browser is signed in again and got %q", got)
	}
}

func TestASubscriptionCrossingACloseDoesNotSurviveIt(t *testing.T) {
	f := deviceSetup(t)
	notified := f.withPush()
	web := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)
	android := f.signIn(t, "ana", "", phone)
	id := current(t, f.devices(t, android)).ID

	var closed int
	// It stops inside the transaction, after the session was checked: an earlier
	// read of the table would let the close finish before the check.
	inTransaction := func(db *gorm.DB) bool {
		_, ok := db.Statement.ConnPool.(gorm.TxCommitter)
		return ok && db.Statement.Table == "push_subscriptions"
	}
	f.interleaveWhen(t, inTransaction, "push_subscriptions",
		func() { f.subscribe(android, "phone") },
		func() { closed, _ = f.authCall("DELETE", sessionsRoute+"/"+id, web.access, "", "") })

	if got := notified("u-ana"); closed != http.StatusOK || got != "" {
		t.Fatalf("close %d, and the closed phone still gets pushes: %q", closed, got)
	}
}

// A subscription saved with a token from before sessions were recorded has none,
// so a close drops it: the one who closes sends it again and keeps exactly that.
func TestTheOneWhoClosesKeepsOnePushAfterSendingItAgain(t *testing.T) {
	for _, others := range []bool{false, true} {
		f := deviceSetup(t)
		notified := f.withPush()
		here := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)
		gone := f.signIn(t, "ana", "", phone)
		f.mustSubscribe(t, gone, "gone")
		f.oldSubscription(t, "u-ana", "here")
		code, here := f.renew(firefoxLinux, "", here)
		if code != http.StatusOK {
			t.Fatalf("renew: %d", code)
		}

		if others {
			if code, raw := f.authCall("DELETE", sessionsRoute, here.access, "", ""); code != http.StatusOK {
				t.Fatalf("close the others: %d %s", code, raw)
			}
		} else {
			f.close(t, here, gone)
		}
		f.mustSubscribe(t, here, "here")

		if got := notified("u-ana"); got != "here" {
			t.Fatalf("closing others=%v, pushes go to %q", others, got)
		}
	}
}

// The family row already shuts a closed session out; the mark on its tokens is
// what keeps it shut after device_sessions.sql drops that table.
func TestClosingADeviceRevokesItsRefreshTokens(t *testing.T) {
	f := deviceSetup(t)
	web := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)
	android := f.signIn(t, "ana", "", phone)
	id := current(t, f.devices(t, android)).ID

	f.close(t, web, android)

	var live int64
	if err := f.db.Raw("SELECT count(*) FROM refresh_sessions WHERE family_id = ? AND revoked_at IS NULL", id).
		Scan(&live).Error; err != nil || live != 0 {
		t.Fatalf("%d refresh tokens of the closed device still work (%v)", live, err)
	}
}

func TestClosingTheOthersWithNoneLeftStillClearsStrayPushes(t *testing.T) {
	f := deviceSetup(t)
	notified := f.withPush()
	web := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)
	f.mustSubscribe(t, web, "web")
	f.oldSubscription(t, "u-ana", "stray")

	if code, raw := f.authCall("DELETE", sessionsRoute, web.access, "", ""); code != http.StatusOK {
		t.Fatalf("close the others: %d %s", code, raw)
	}

	if got := notified("u-ana"); got != "web" {
		t.Fatalf("pushes go to %q", got)
	}
}
