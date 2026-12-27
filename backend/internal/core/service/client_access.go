package service

import (
	"context"
	"errors"
	"slices"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"gorm.io/gorm"
)

var (
	ErrClientSpaces   = errors.New("unknown-space")
	ErrClientIsMember = errors.New("already-a-member")
)

type ClientAccessService struct {
	repo     *repository.ClientAccessRepository
	reports  *repository.ReportRepository
	orgs     *repository.OrganizationRepository
	accounts *AccountService
	replies  *ReportService
	hub      *events.Hub
}

func NewClientAccessService(repo *repository.ClientAccessRepository, reports *repository.ReportRepository,
	orgs *repository.OrganizationRepository, accounts *AccountService, replies *ReportService, hub *events.Hub) *ClientAccessService {
	return &ClientAccessService{repo: repo, reports: reports, orgs: orgs, accounts: accounts, replies: replies, hub: hub}
}

// requireAdmin lee la membresía de la base y no del token: quien dejó de ser
// admin no sigue repartiendo accesos hasta que caduque su sesión.
func (s *ClientAccessService) requireAdmin(orgID, callerID string, superadmin bool) error {
	if superadmin {
		return nil
	}
	m, err := s.orgs.GetMembership(orgID, callerID)
	if errors.Is(err, repository.ErrMembershipNotFound) || (err == nil && m.Role != domain.OrgRoleAdmin) {
		return ErrForbidden
	}
	return err
}

func (s *ClientAccessService) checkSpaces(orgID string, ids []string) ([]string, error) {
	ids = slices.Compact(slices.Sorted(slices.Values(ids)))
	n, err := s.repo.AssignableSpaces(orgID, ids)
	if err != nil {
		return nil, err
	}
	if n != int64(len(ids)) {
		return nil, ErrClientSpaces
	}
	return ids, nil
}

func (s *ClientAccessService) checkNotMember(orgID, userID string) error {
	_, err := s.orgs.GetMembership(orgID, userID)
	if err == nil {
		return ErrClientIsMember
	}
	if errors.Is(err, repository.ErrMembershipNotFound) {
		return nil
	}
	return err
}

// pendingEmail: el correo que falta confirmar antes de que una concesión nueva
// valga. Vacío si ya está confirmado, o si la cuenta la está estrenando esta
// misma organización.
func (s *ClientAccessService) pendingEmail(orgID string, u *domain.User) (string, error) {
	if u.EmailConfirmed() {
		return "", nil
	}
	if u.SetupPending {
		own, err := s.repo.CreatedHere(orgID, u.ID)
		if err != nil || own {
			return "", err
		}
	}
	return repository.NormalizeEmail(u.Email), nil
}

// hangUp cierra los streams abiertos de esa persona: al reconectar pasan otra
// vez por el portero.
func (s *ClientAccessService) hangUp(userID string) {
	if s.hub != nil {
		s.hub.Publish(events.Event{Type: SessionRevokedEvent, UserID: userID})
	}
}

func (s *ClientAccessService) List(orgID, callerID string, superadmin bool) ([]domain.OrgClient, error) {
	if err := s.requireAdmin(orgID, callerID, superadmin); err != nil {
		return nil, err
	}
	return s.repo.ListForOrg(orgID)
}

// Invite asigna espacios a quien tenga ese correo, creando la cuenta si no
// existe. Una cuenta que ya existe no cambia en nada más.
func (s *ClientAccessService) Invite(ctx context.Context, orgID, callerID string, superadmin bool, lang string, req domain.InviteClientRequest) (*domain.CreateAccountResponse, error) {
	if err := s.requireAdmin(orgID, callerID, superadmin); err != nil {
		return nil, err
	}
	spaces, err := s.checkSpaces(orgID, req.SpaceIDs)
	if err != nil {
		return nil, err
	}
	org, err := s.orgs.FindByID(orgID)
	if err != nil {
		return nil, err
	}
	inviter, err := s.accounts.users.FindByID(callerID)
	if err != nil {
		return nil, err
	}
	email := repository.NormalizeEmail(req.Email)
	u, err := s.accounts.accounts.FindByEmail(email)
	switch {
	case errors.Is(err, gorm.ErrRecordNotFound):
		if u, err = s.accounts.newPendingUser(email, req.Name); err != nil {
			return nil, err
		}
		// La concesión va antes que la cuenta: si algo falla en medio, lo que
		// queda es una fila sin cuenta y no una cuenta sin restringir.
		if err := s.repo.SetSpaces(orgID, u.ID, callerID, spaces, true, ""); err != nil {
			return nil, err
		}
		if err := s.accounts.accounts.CreatePendingUser(u); err != nil {
			return nil, err
		}
	case err != nil:
		return nil, err
	default:
		if err := s.checkNotMember(orgID, u.ID); err != nil {
			return nil, err
		}
		// Invitar suma: quitar se hace con SetSpaces.
		current, err := s.repo.GrantedSpaces(orgID, u.ID)
		if err != nil {
			return nil, err
		}
		all := slices.Compact(slices.Sorted(slices.Values(append(current, spaces...))))
		pending, err := s.pendingEmail(orgID, u)
		if err != nil {
			return nil, err
		}
		// Quien pasa a cliente no se queda con una puerta al equipo abierta.
		if err := s.repo.RevokeInvitations(orgID, u.ID); err != nil {
			return nil, err
		}
		if err := s.repo.SetSpaces(orgID, u.ID, callerID, all, false, pending); err != nil {
			return nil, err
		}
		s.hangUp(u.ID)
		if !u.SetupPending {
			if pending == "" {
				return &domain.CreateAccountResponse{Status: domain.ClientAssigned, UserID: u.ID}, nil
			}
			sent, err := s.accounts.RequestEmailConfirmation(ctx, u, pending, lang,
				&Invitation{Inviter: displayName(inviter), Org: org.Name, Client: true})
			if err != nil {
				return nil, err
			}
			return &domain.CreateAccountResponse{Status: domain.ClientAwaiting, UserID: u.ID, EmailSent: sent}, nil
		}
	}
	return s.accounts.sendWelcome(ctx, u, org, inviter, lang)
}

// SetSpaces cambia los espacios de quien ya es cliente de la organización. Con
// la lista vacía deja de serlo.
// Devuelve nil cuando no queda nada esperando: se quitó, o ya lo ve.
func (s *ClientAccessService) SetSpaces(ctx context.Context, orgID, userID, callerID string, superadmin bool, lang string, ids []string) (*domain.CreateAccountResponse, error) {
	if err := s.requireAdmin(orgID, callerID, superadmin); err != nil {
		return nil, err
	}
	ok, err := s.repo.HasGrants(orgID, userID)
	if err != nil {
		return nil, err
	}
	if !ok {
		return nil, repository.ErrClientNotFound
	}
	if len(ids) > 0 {
		if ids, err = s.checkSpaces(orgID, ids); err != nil {
			return nil, err
		}
	}
	u, err := s.accounts.users.FindByID(userID)
	if err != nil {
		return nil, err
	}
	pending, err := s.pendingEmail(orgID, u)
	if err != nil {
		return nil, err
	}
	before, err := s.repo.GrantedSpaces(orgID, userID)
	if err != nil {
		return nil, err
	}
	if err := s.repo.SetSpaces(orgID, userID, callerID, ids, false, pending); err != nil {
		return nil, err
	}
	s.hangUp(userID)
	added := slices.ContainsFunc(ids, func(id string) bool { return !slices.Contains(before, id) })
	if pending == "" || !added {
		return nil, nil
	}
	org, err := s.accounts.orgs.FindByID(orgID)
	if err != nil {
		return nil, err
	}
	inviter, err := s.accounts.users.FindByID(callerID)
	if err != nil {
		return nil, err
	}
	out := &domain.CreateAccountResponse{Status: domain.ClientAwaiting, UserID: userID}
	if u.SetupPending {
		welcome, err := s.accounts.sendWelcome(ctx, u, org, inviter, lang)
		if err != nil {
			return nil, err
		}
		welcome.Status = domain.ClientAwaiting
		return welcome, nil
	}
	out.EmailSent, err = s.accounts.RequestEmailConfirmation(ctx, u, pending, lang,
		&Invitation{Inviter: displayName(inviter), Org: org.Name, Client: true})
	return out, err
}

func (s *ClientAccessService) Spaces(userID string) ([]domain.ClientSpace, error) {
	return s.repo.Spaces(userID)
}

func (s *ClientAccessService) Items(userID, spaceID, query string, limit, offset int) (*domain.ClientItemList, error) {
	spaces, err := s.repo.Spaces(userID)
	if err != nil {
		return nil, err
	}
	if !slices.ContainsFunc(spaces, func(sp domain.ClientSpace) bool { return sp.ID == spaceID }) {
		return nil, repository.ErrReportNotFound
	}
	list, err := s.repo.Items(userID, spaceID, query, limit, offset)
	if err != nil {
		return nil, err
	}
	for i := range list.Items {
		list.Items[i].Folio = domain.Folio(list.Items[i].Slug, list.Items[i].Seq)
	}
	return list, nil
}

func (s *ClientAccessService) Item(userID, spaceID, itemID string) (*domain.ClientItemDetail, error) {
	item, description, _, err := s.repo.Item(userID, spaceID, itemID)
	if err != nil {
		return nil, err
	}
	item.Folio = domain.Folio(item.Slug, item.Seq)
	comments, err := s.repo.Comments(userID, itemID)
	if err != nil {
		return nil, err
	}
	images, err := s.reports.ListImages(itemID)
	if err != nil {
		return nil, err
	}
	out := &domain.ClientItemDetail{ClientItem: *item, Description: domain.RedactInternalDocLinks(description),
		Images: []domain.ClientImage{}, Comments: comments}
	at := make(map[string]int, len(comments))
	for i := range comments {
		comments[i].Body = domain.RedactInternalDocLinks(comments[i].Body)
		at[comments[i].ID] = i
	}
	for _, img := range images {
		view := domain.ClientImage{ID: img.ID, FileName: img.FileName, ContentType: img.ContentType}
		if img.CommentID == nil {
			out.Images = append(out.Images, view)
		} else if i, ok := at[*img.CommentID]; ok {
			comments[i].Images = append(comments[i].Images, view)
		}
	}
	return out, nil
}

// Image: sólo una que salga en el detalle que esa cuenta ve.
func (s *ClientAccessService) Image(userID, spaceID, itemID, imageID string) (*domain.ReportImage, error) {
	detail, err := s.Item(userID, spaceID, itemID)
	if err != nil {
		return nil, err
	}
	visible := detail.Images
	for _, c := range detail.Comments {
		visible = append(visible, c.Images...)
	}
	if !slices.ContainsFunc(visible, func(i domain.ClientImage) bool { return i.ID == imageID }) {
		return nil, repository.ErrImageNotFound
	}
	return s.reports.FindImage(itemID, imageID)
}

// Reply entra como lado cliente, igual que lo que llega con la llave del canal:
// avisa al equipo y nunca se lee como respuesta suya.
func (s *ClientAccessService) Reply(ctx context.Context, userID, spaceID, itemID, body string, images []domain.IngestImage) (*domain.ClientItemDetail, error) {
	_, _, projectID, err := s.repo.Item(userID, spaceID, itemID)
	if err != nil {
		return nil, err
	}
	project, err := s.reports.ProjectForReport(itemID)
	if err != nil {
		return nil, err
	}
	u, err := s.accounts.users.FindByID(userID)
	if err != nil {
		return nil, err
	}
	if _, err := s.replies.AddProjectComment(ctx, domain.TenantAuthor{
		ProjectID: projectID, ProjectSlug: project.Slug, ProjectName: project.Name,
		ExternalID: userID, ExternalName: displayName(u),
	}, itemID, body, images); err != nil {
		return nil, err
	}
	return s.Item(userID, spaceID, itemID)
}
