package service

import (
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
)

// PresenceChangedEvent is the event type announcing that somebody showed up.
const PresenceChangedEvent = "presence:changed"

type lastSeenWriter interface {
	TouchLastSeenWrote(userID string) bool
}

// NewPresenceRecorder records that a person is around and, only when the mark
// actually moved (the repository throttles it to once every five minutes),
// tells the people of their organizations so they do not have to wait for the
// next poll. A nil hub still records.
func NewPresenceRecorder(repo lastSeenWriter, hub *events.Hub) func(userID string, orgIDs []string) {
	if hub == nil {
		return newPresenceRecorder(repo, func(events.Event) {})
	}
	return newPresenceRecorder(repo, hub.Publish)
}

func newPresenceRecorder(repo lastSeenWriter, publish func(events.Event)) func(userID string, orgIDs []string) {
	return func(userID string, orgIDs []string) {
		if !repo.TouchLastSeenWrote(userID) {
			return
		}
		data := domain.PresenceChangedData{UserID: userID, LastSeenAt: time.Now().UTC()}
		// Publishing waits up to 3 s per organization when the bus stalls, and
		// this runs inside every authenticated request.
		go func() {
			for _, orgID := range orgIDs {
				publish(events.Event{Type: PresenceChangedEvent, OrgID: orgID, Data: data})
			}
		}()
	}
}
