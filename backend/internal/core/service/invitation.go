package service

import (
	"time"

	"github.com/google/uuid"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// invitationTTL is how long a pending invitation stays acceptable.
const invitationTTL = 14 * 24 * time.Hour

type InvitationService struct {
	repo *repository.InvitationRepository
}

func NewInvitationService(repo *repository.InvitationRepository) *InvitationService {
	return &InvitationService{repo: repo}
}

// Create issues a pending invitation. Caller authorization (org admin or
// superadmin) is enforced in the handler.
func (s *InvitationService) Create(orgID, invitedUserID, inviterID string, role domain.OrgRole) error {
	return s.create(orgID, invitedUserID, inviterID, role, "")
}

// CreateByEmail: la de quien se identificó por su correo.
func (s *InvitationService) CreateByEmail(orgID, invitedUserID, inviterID string, role domain.OrgRole, email string) error {
	return s.create(orgID, invitedUserID, inviterID, role, email)
}

func (s *InvitationService) create(orgID, invitedUserID, inviterID string, role domain.OrgRole, email string) error {
	inv := &domain.OrgInvitation{
		Email:           email,
		OrgID:           orgID,
		InvitedUserID:   invitedUserID,
		Role:            role,
		InvitedByUserID: inviterID,
		Status:          domain.InvitePending,
		ExpiresAt:       time.Now().Add(invitationTTL),
	}
	inv.ID = uuid.NewString()
	return s.repo.Create(inv)
}

func (s *InvitationService) ListForUser(userID string) ([]domain.InvitationResponse, error) {
	return s.repo.ListForUser(userID)
}

func (s *InvitationService) ListForOrg(orgID string) ([]domain.InvitationResponse, error) {
	return s.repo.ListForOrg(orgID)
}

// Accept verifies the invitation belongs to the caller, then joins them to the
// org. Returns ErrForbidden if the invitation is for someone else.
func (s *InvitationService) Accept(invitationID, callerID string) error {
	inv, err := s.repo.FindByID(invitationID)
	if err != nil {
		return err
	}
	if inv.InvitedUserID != callerID {
		return ErrForbidden
	}
	if !inv.ExpiresAt.IsZero() && inv.ExpiresAt.Before(time.Now()) {
		return repository.ErrInvitationNotFound // expired — treat as gone
	}
	ok, err := s.repo.UsableByEmail(inv)
	if err != nil {
		return err
	}
	if !ok {
		return repository.ErrInvitationNotFound
	}
	return s.repo.Accept(inv)
}

// Decline verifies ownership then marks the invitation declined.
func (s *InvitationService) Decline(invitationID, callerID string) error {
	inv, err := s.repo.FindByID(invitationID)
	if err != nil {
		return err
	}
	if inv.InvitedUserID != callerID {
		return ErrForbidden
	}
	return s.repo.SetStatus(invitationID, domain.InviteDeclined)
}

// Renew reinicia el plazo de una invitación. Es lo que «Reenviar» significa
// aquí: como se aceptan dentro de la app y no por correo, no hay nada que
// volver a mandar — lo que se hace es devolverle vigencia a la que caducó.
// orgID guarda contra renovar la invitación de otra organización.
func (s *InvitationService) Renew(invitationID, orgID string) error {
	inv, err := s.repo.FindByID(invitationID)
	if err != nil {
		return err
	}
	if inv.OrgID != orgID {
		return repository.ErrInvitationNotFound
	}
	return s.repo.Renew(invitationID, time.Now().Add(invitationTTL))
}

// Revoke marks an invitation revoked. The handler verifies the caller admins
// the invitation's org (route is nested under the org). orgID guards against
// revoking an invitation from a different org via a mismatched URL.
func (s *InvitationService) Revoke(invitationID, orgID string) error {
	inv, err := s.repo.FindByID(invitationID)
	if err != nil {
		return err
	}
	if inv.OrgID != orgID {
		return repository.ErrInvitationNotFound
	}
	return s.repo.SetStatus(invitationID, domain.InviteRevoked)
}
