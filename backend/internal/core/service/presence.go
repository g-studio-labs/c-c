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
	return func(userID string, orgIDs []string) {
		if !repo.TouchLastSeenWrote(userID) || hub == nil {
			return
		}
		data := domain.PresenceChangedData{UserID: userID, LastSeenAt: time.Now().UTC()}
		for _, orgID := range orgIDs {
			hub.Publish(events.Event{Type: PresenceChangedEvent, OrgID: orgID, Data: data})
		}
	}
}
