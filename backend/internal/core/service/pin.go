package service

import (
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// PinChangedEvent: un pin nuevo o quitado, o una página fijada que cambió.
// Lo escucha el panel «En vivo» para releer sin sondear.
const PinChangedEvent = "pin:changed"

// PinService: lo fijado y lo que se trabaja ahora (ver domain/pin.go).
type PinService struct {
	repo *repository.PinRepository
	hub  *events.Hub
}

func NewPinService(repo *repository.PinRepository, hub *events.Hub) *PinService {
	return &PinService{repo: repo, hub: hub}
}

func (s *PinService) List(orgID string) ([]domain.PinView, error) { return s.repo.List(orgID) }

func (s *PinService) WorkingNow(orgID string) ([]domain.WorkingNow, error) {
	return s.repo.WorkingNow(orgID, time.Now())
}

func (s *PinService) Pin(sp *domain.TaskSpace, req domain.PinRequest, userID string) (*domain.Pin, error) {
	if !req.Kind.IsValid() {
		return nil, domain.ErrPinKind
	}
	if !s.repo.TargetInOrg(sp.OrgID, sp.ID, req.Kind, req.TargetID) {
		return nil, domain.ErrPinTarget
	}
	p, err := s.repo.Pin(sp.OrgID, req, userID)
	if err != nil {
		return nil, err
	}
	s.publish(sp.OrgID, p.ID, p.Kind, p.TargetID)
	return p, nil
}

func (s *PinService) Find(id string) (*domain.Pin, error) { return s.repo.Find(id) }

func (s *PinService) Unpin(p *domain.Pin) error {
	if err := s.repo.Unpin(p.ID); err != nil {
		return err
	}
	s.publish(p.OrgID, p.ID, p.Kind, p.TargetID)
	return nil
}

// PageChanged: se guardó una página; si está fijada, el panel relee.
func (s *PinService) PageChanged(orgID, pageID string) {
	if s == nil || !s.repo.PinnedPage(orgID, pageID) {
		return
	}
	s.publish(orgID, "", domain.PinDocPage, pageID)
}

func (s *PinService) publish(orgID, pinID string, kind domain.PinKind, targetID string) {
	if s.hub == nil {
		return
	}
	s.hub.Publish(events.Event{Type: PinChangedEvent, OrgID: orgID,
		Data: map[string]string{"pinId": pinID, "kind": string(kind), "targetId": targetID}})
}
