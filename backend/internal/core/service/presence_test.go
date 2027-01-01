package service

import (
	"testing"
	"testing/synctest"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
)

type fakeLastSeen struct{ writes bool }

func (f fakeLastSeen) TouchLastSeenWrote(string) bool { return f.writes }

// heard returns what a listener got once every announcement has gone out.
func heard(ch <-chan events.Event) []events.Event {
	synctest.Wait()
	var got []events.Event
	for {
		select {
		case e := <-ch:
			got = append(got, e)
		default:
			return got
		}
	}
}

func TestPresenceIsAnnouncedOncePerOrganizationWhenTheMarkMoves(t *testing.T) {
	synctest.Test(t, func(t *testing.T) {
		hub := events.NewHub()
		ch, stop := hub.Subscribe("u-bea", []string{"org-1", "org-2"})
		defer stop()

		NewPresenceRecorder(fakeLastSeen{writes: true}, hub)("u-ana", []string{"org-1", "org-2"})

		orgs := map[string]int{}
		for _, e := range heard(ch) {
			data, ok := e.Data.(domain.PresenceChangedData)
			if e.Type != "presence:changed" || !ok || data.UserID != "u-ana" || data.LastSeenAt.IsZero() {
				t.Errorf("unexpected event: %+v", e)
			}
			orgs[e.OrgID]++
		}
		if len(orgs) != 2 || orgs["org-1"] != 1 || orgs["org-2"] != 1 {
			t.Errorf("one event per organization expected, got %v", orgs)
		}
	})
}

// Who is around is only for the people who share an organization with them.
// Breakages it catches: a broadcast to everybody; an announcement for an
// organization the person is not in.
func TestPresenceNeverReachesSomebodyFromAnotherOrganization(t *testing.T) {
	synctest.Test(t, func(t *testing.T) {
		hub := events.NewHub()
		colleague, stopColleague := hub.Subscribe("u-bea", []string{"org-1"})
		defer stopColleague()
		outsider, stopOutsider := hub.Subscribe("u-zoe", []string{"org-3"})
		defer stopOutsider()
		newcomer, stopNewcomer := hub.Subscribe("u-new", nil)
		defer stopNewcomer()

		NewPresenceRecorder(fakeLastSeen{writes: true}, hub)("u-ana", []string{"org-1", "org-2"})

		if got := heard(colleague); len(got) != 1 || got[0].OrgID != "org-1" {
			t.Errorf("the colleague should hear it once, from org-1: %+v", got)
		}
		if got := heard(outsider); len(got) != 0 {
			t.Errorf("somebody from another organization heard: %+v", got)
		}
		if got := heard(newcomer); len(got) != 0 {
			t.Errorf("somebody without organizations heard: %+v", got)
		}
	})
}

func TestPresenceIsNotAnnouncedWhenTheWriteWasThrottled(t *testing.T) {
	synctest.Test(t, func(t *testing.T) {
		hub := events.NewHub()
		ch, stop := hub.Subscribe("u-bea", []string{"org-1"})
		defer stop()

		NewPresenceRecorder(fakeLastSeen{writes: false}, hub)("u-ana", []string{"org-1"})
		NewPresenceRecorder(fakeLastSeen{writes: true}, nil)("u-ana", []string{"org-1"})

		if got := heard(ch); len(got) != 0 {
			t.Errorf("nothing expected, got %+v", got)
		}
	})
}

// A stalled bus must not hold the request that recorded the presence: if it
// did, nobody would be left to open the gate and synctest reports a deadlock.
func TestPresenceDoesNotWaitForTheBus(t *testing.T) {
	synctest.Test(t, func(t *testing.T) {
		gate := make(chan struct{})
		published := 0
		newPresenceRecorder(fakeLastSeen{writes: true}, func(events.Event) {
			<-gate
			published++
		})("u-ana", []string{"org-1", "org-2"})

		close(gate)
		synctest.Wait()
		if published != 2 {
			t.Errorf("2 announcements expected, got %d", published)
		}
	})
}
