package http

import (
	"bufio"
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// A phone that loses the computer has its stream ended at once, cannot open
// another, and nobody else is signed out.
func TestLosingTheComputerEndsThePhonesOpenStream(t *testing.T) {
	cuts := map[string]func(f *pcFixture, owner device, pc testPC, linkID string) (int, []byte){
		"the phone is removed": func(f *pcFixture, owner device, pc testPC, linkID string) (int, []byte) {
			return f.authCall("DELETE", "/api/v1/linked-pc/"+pc.id+"/phones/"+linkID, owner.access, "", "")
		},
		"the computer says no after it entered": func(f *pcFixture, owner device, pc testPC, linkID string) (int, []byte) {
			return f.authCall("POST", "/api/v1/linked-pc/"+pc.id+"/links/"+linkID+"/reject", owner.access, "", "")
		},
		"the computer is disconnected": func(f *pcFixture, owner device, pc testPC, _ string) (int, []byte) {
			return f.authCall("DELETE", "/api/v1/linked-pc/"+pc.id, owner.access, "", "")
		},
	}
	for name, cut := range cuts {
		t.Run(name, func(t *testing.T) {
			f := deviceSetup(t)
			f.withStream()
			owner := f.signIn(t, "ana", firefoxLinux, `,"client":"web"`)
			pc := f.connect(t)
			code, phone := f.renew("", "", device{refresh: f.phone(t, pc)})
			if code != http.StatusOK {
				t.Fatalf("the phone does not renew: %d", code)
			}
			code, raw := f.authCall("GET", "/api/v1/linked-pc/"+pc.id+"/phones", owner.access, "", "")
			var phones domain.APIResponse[[]domain.PCPhoneView]
			if err := json.Unmarshal(raw, &phones); err != nil || code != http.StatusOK || len(phones.Data) != 1 {
				t.Fatalf("phones: %d %s", code, raw)
			}
			linkID := phones.Data[0].ID
			server := httptest.NewServer(f.r)
			defer server.Close()
			ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
			defer cancel()
			req, _ := http.NewRequestWithContext(ctx, "GET", server.URL+streamRoute, nil)
			req.Header.Set("Authorization", "Bearer "+phone.access)
			res, err := http.DefaultClient.Do(req)
			if err != nil {
				t.Fatal(err)
			}
			defer res.Body.Close()
			lines := bufio.NewScanner(res.Body)
			if res.StatusCode != http.StatusOK || !lines.Scan() {
				t.Fatalf("the stream did not open: %d", res.StatusCode)
			}

			if code, raw := cut(f, owner, pc, linkID); code != http.StatusOK {
				t.Fatalf("cut: %d %s", code, raw)
			}

			var seen []string
			for lines.Scan() {
				seen = append(seen, lines.Text())
			}
			if lines.Err() != nil || !strings.Contains(strings.Join(seen, "\n"), "event: "+service.SessionRevokedEvent) {
				t.Fatalf("the stream stays open: %v %q", lines.Err(), seen)
			}

			// Already cancelled: a stream that opens anyway returns at once with 200.
			gone, stop := context.WithCancel(context.Background())
			stop()
			reopen := func(access string) int {
				again := httptest.NewRequest("GET", streamRoute, nil).WithContext(gone)
				again.Header.Set("Authorization", "Bearer "+access)
				w := httptest.NewRecorder()
				f.r.ServeHTTP(w, again)
				return w.Code
			}
			if got := reopen(phone.access); got != http.StatusUnauthorized {
				t.Errorf("the phone opens another stream: %d", got)
			}
			if code, _ := f.renew("", "", phone); code != http.StatusUnauthorized {
				t.Errorf("the phone renews: %d", code)
			}
			if got := reopen(owner.access); got != http.StatusOK {
				t.Errorf("the owner cannot reopen: %d", got)
			}
			if code, _ := f.renew("", "", owner); code != http.StatusOK {
				t.Errorf("the owner was signed out: %d", code)
			}
		})
	}
}

// What the desktop app says before deleting a damaged access.
func TestConnectingAgainKeepsThePhones(t *testing.T) {
	f := deviceSetup(t)
	pc := f.connect(t)
	f.phone(t, pc)
	again := f.connect(t)
	_, raw := f.authCall("GET", "/api/v1/linked-pc/"+again.id+"/phones", f.ana, "", "")
	var phones domain.APIResponse[[]domain.PCPhoneView]
	if err := json.Unmarshal(raw, &phones); err != nil || again.id != pc.id || len(phones.Data) != 1 {
		t.Fatalf("connecting again: %v %s", err, raw)
	}
}
