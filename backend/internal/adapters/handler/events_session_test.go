package handler

import (
	"bufio"
	"context"
	"net/http"
	"net/http/httptest"
	"sync/atomic"
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// The notice that a session closed can get lost; the heartbeat ends the stream
// on its own.
func TestTheHeartbeatEndsTheStreamOfAClosedSession(t *testing.T) {
	var closed atomic.Bool
	UseSessionCheck(func(string) (bool, error) { return closed.Load(), nil })
	previous := latido
	latido = 5 * time.Millisecond
	t.Cleanup(func() { latido = previous; UseSessionCheck(nil) })
	tokens, err := repository.GenerateSessionTokens("family", "u-ana", "ana", false, nil, false)
	if err != nil {
		t.Fatal(err)
	}
	server := httptest.NewServer(http.HandlerFunc(NewEventsHandler(events.NewHub(), nil, nil).Stream))
	defer server.Close()
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	req, _ := http.NewRequestWithContext(ctx, "GET", server.URL, nil)
	req.Header.Set("Authorization", "Bearer "+tokens.AccessToken)
	res, err := http.DefaultClient.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	defer res.Body.Close()
	lines := bufio.NewScanner(res.Body)
	if res.StatusCode != http.StatusOK || !lines.Scan() {
		t.Fatalf("the stream did not open: %d", res.StatusCode)
	}

	closed.Store(true)
	for lines.Scan() {
	}
	if lines.Err() != nil {
		t.Fatalf("the stream of a closed session stays open: %v", lines.Err())
	}
}
