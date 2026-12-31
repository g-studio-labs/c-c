package service

import (
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
)

type fakeLastSeen struct{ writes bool }

func (f fakeLastSeen) TouchLastSeenWrote(string) bool { return f.writes }

func collectEvents(ch <-chan events.Event) []events.Event {
	var got []events.Event
	for {
		select {
		case e := <-ch:
			got = append(got, e)
		case <-time.After(20 * time.Millisecond):
			return got
		}
	}
}

func TestPresenceIsAnnouncedOncePerOrganizationWhenTheMarkMoves(t *testing.T) {
	hub := events.NewHub()
	ch, stop := hub.Subscribe("u-bea", []string{"org-1", "org-2"})
	defer stop()

	NewPresenceRecorder(fakeLastSeen{writes: true}, hub)("u-ana", []string{"org-1", "org-2"})

	got := collectEvents(ch)
	if len(got) != 2 {
		t.Fatalf("one event per organization expected, got %d", len(got))
	}
	for _, e := range got {
		data, ok := e.Data.(domain.PresenceChangedData)
		if e.Type != PresenceChangedEvent || !ok || data.UserID != "u-ana" || data.LastSeenAt.IsZero() {
			t.Errorf("unexpected event: %+v", e)
		}
	}
}

func TestPresenceIsNotAnnouncedWhenTheWriteWasThrottled(t *testing.T) {
	hub := events.NewHub()
	ch, stop := hub.Subscribe("u-bea", []string{"org-1"})
	defer stop()

	NewPresenceRecorder(fakeLastSeen{writes: false}, hub)("u-ana", []string{"org-1"})
	NewPresenceRecorder(fakeLastSeen{writes: true}, nil)("u-ana", []string{"org-1"})

	if got := collectEvents(ch); len(got) != 0 {
		t.Fatalf("nothing expected, got %d events", len(got))
	}
}
