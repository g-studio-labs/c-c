package service

import (
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
)

// SessionClosed: whether the family an access token came from was closed.
func (s *AuthService) SessionClosed(familyID string) (bool, error) {
	return s.repo.SessionClosed(familyID)
}

// ListSessions: the caller's signed-in devices, marking the one asking.
func (s *AuthService) ListSessions(userID, current string) ([]domain.DeviceSession, error) {
	out, err := s.repo.ListSessions(userID, s.now())
	for i := range out {
		out[i].Current = out[i].ID == current
	}
	return out, err
}

func (s *AuthService) CloseSession(userID, sessionID string) error {
	if err := s.repo.CloseSession(userID, sessionID, s.now()); err != nil {
		return err
	}
	s.cutStreams(userID)
	return nil
}

func (s *AuthService) CloseOtherSessions(userID, current string) error {
	if err := s.repo.CloseOtherSessions(userID, current, s.now()); err != nil {
		return err
	}
	s.cutStreams(userID)
	return nil
}

// cutStreams drops every open stream of a person: the ones whose session is
// still good reconnect, the closed ones are turned away.
func (s *AuthService) cutStreams(userID string) {
	if s.hub != nil {
		s.hub.Publish(events.Event{Type: SessionRevokedEvent, UserID: userID})
	}
}
