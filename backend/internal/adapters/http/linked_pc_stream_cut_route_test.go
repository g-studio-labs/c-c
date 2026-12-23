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

// The stream of a phone that lost the computer must end at once: the heartbeat
// (25 s) would otherwise let notices through in the meantime.
func TestLosingTheComputerEndsThePhonesOpenStream(t *testing.T) {
	cuts := map[string]func(f *pcFixture, owner device, pc testPC, linkID string) (int, []byte){
		"the phone is removed": func(f *pcFixture, owner device, pc testPC, linkID string) (int, []byte) {
			return f.authCall("DELETE", "/api/v1/linked-pc/"+pc.id+"/phones/"+linkID, owner.access, "", "")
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
		})
	}
}
