package repository

import (
	"errors"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"gorm.io/gorm"
)

var (
	ErrOrgNotFound        = errors.New("organization not found")
	ErrOrgSlugTaken       = errors.New("organization slug already in use")
	ErrOrgHasServers      = errors.New("organization still has servers")
	ErrOrgNotEmpty        = errors.New("organization still has report-projects or collections")
	ErrMembershipNotFound = errors.New("membership not found")
	ErrUserNotFound       = errors.New("user not found")
)

type OrganizationRepository struct {
	db *gorm.DB
}

func NewOrganizationRepository(db *gorm.DB) *OrganizationRepository {
	return &OrganizationRepository{db: db}
}

// CreateWithOwner creates the organization and makes the creator its admin in a
// single transaction.
func (r *OrganizationRepository) CreateWithOwner(org *domain.Organization, ownerID string) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		var count int64
		if err := tx.Model(&domain.Organization{}).Where("slug = ?", org.Slug).Count(&count).Error; err != nil {
			return err
		}
		if count > 0 {
			return ErrOrgSlugTaken
		}
		if err := tx.Create(org).Error; err != nil {
			return err
		}
		if err := tx.Create(&domain.OrgMembership{
			OrgID:  org.ID,
			UserID: ownerID,
			Role:   domain.OrgRoleAdmin,
		}).Error; err != nil {
			return err
		}

		// Superadmins join too, as ordinary admins.
		//
		// They can already see every organization, so this changes nothing about
		// what they may reach — it changes whether the rest of the platform can
		// reach *them*. Membership is what the people picker lists and what a
		// mention is checked against, so a superadmin outside every organization
		// is somebody nobody can message or name, while their own picker happily
		// offers colleagues the server then refuses. That asymmetry is what
		// "not-colleagues" turned out to be.
		var supers []string
		if err := tx.Model(&domain.User{}).
			Where("is_superadmin = ? AND id <> ?", true, ownerID).
			Pluck("id", &supers).Error; err != nil {
			return err
		}
		for _, id := range supers {
			if err := tx.Create(&domain.OrgMembership{
				OrgID: org.ID, UserID: id, Role: domain.OrgRoleAdmin,
			}).Error; err != nil {
				return err
			}
		}
		return nil
	})
}

// SlugByID returns an org's slug (used to build storage prefixes). Empty string
// if the org is missing.
func (r *OrganizationRepository) SlugByID(id string) (string, error) {
	var slug string
	err := r.db.Model(&domain.Organization{}).Where("id = ?", id).Select("slug").Scan(&slug).Error
	return slug, err
}

func (r *OrganizationRepository) FindByID(id string) (*domain.Organization, error) {
	var org domain.Organization
	if err := r.db.First(&org, "id = ?", id).Error; err != nil {
		if errors.Is(err, gorm.ErrRecordNotFound) {
			return nil, ErrOrgNotFound
		}
		return nil, err
	}
	return &org, nil
}

// Update guarda lo que se edita de una organización. Con nombre de columna
// cada uno, y **todos**: hasta el 4-oct-2026 aquí sólo se escribía el nombre,
// y el dominio, el rol por defecto de las invitaciones y las tres reglas de la
// pestaña General se perdían —la pantalla recibía la respuesta con el cambio y
// al recargar volvía lo de antes—. Lo vigila `TestEverythingTheGeneralTabEditsIsSaved`.
func (r *OrganizationRepository) Update(org *domain.Organization) error {
	return r.db.Model(&domain.Organization{}).
		Where("id = ?", org.ID).
		Updates(map[string]any{
			"name":                         org.Name,
			"domain":                       org.Domain,
			"default_invite_role":          org.DefaultInviteRole,
			"clients_see_only_their_space": org.ClientsSeeOnlyTheirSpace,
			"guests_can_use_dev_tools":     org.GuestsCanUseDevTools,
			"done_needs_subtasks_done":     org.DoneNeedsSubtasksDone,
			"timezone":                     org.Timezone,
		}).Error
}

// Delete removes the organization and its memberships. It refuses to delete an
// org that still owns servers, report-projects or collections so none of them
// become orphaned/inaccessible — the admin must reassign or delete those first.
func (r *OrganizationRepository) Delete(id string) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		var servers int64
		if err := tx.Model(&domain.Server{}).Where("org_id = ?", id).Count(&servers).Error; err != nil {
			return err
		}
		if servers > 0 {
			return ErrOrgHasServers
		}
		var projects int64
		if err := tx.Model(&domain.ReportProject{}).Where("org_id = ?", id).Count(&projects).Error; err != nil {
			return err
		}
		var collections int64
		if err := tx.Model(&domain.Collection{}).Where("org_id = ?", id).Count(&collections).Error; err != nil {
			return err
		}
		if projects > 0 || collections > 0 {
			return ErrOrgNotEmpty
		}
		if err := tx.Where("org_id = ?", id).Delete(&domain.OrgMembership{}).Error; err != nil {
			return err
		}
		return tx.Delete(&domain.Organization{}, "id = ?", id).Error
	})
}

// ListForUser returns the organizations the user belongs to, each carrying the
// user's role, so the app can render the org switcher in one round-trip.
// MemberCount is asked for on its own by the two paths that build a response
// from a single organization — create and rename — so those don't come back
// saying it has nobody in it.
func (r *OrganizationRepository) MemberCount(orgID string) int64 {
	var n int64
	r.db.Model(&domain.OrgMembership{}).Where("org_id = ?", orgID).Count(&n)
	return n
}

func (r *OrganizationRepository) ListForUser(userID string) ([]domain.OrganizationResponse, error) {
	var out []domain.OrganizationResponse
	err := r.db.Raw(`
		SELECT o.id, o.name, o.slug, o.created_at, o.domain, o.default_invite_role,
		       o.clients_see_only_their_space, o.guests_can_use_dev_tools,
		       o.done_needs_subtasks_done, o.timezone, m.role,
		       (SELECT COUNT(*) FROM org_memberships c WHERE c.org_id = o.id) AS member_count
		FROM organizations o
		JOIN org_memberships m ON m.org_id = o.id
		WHERE m.user_id = ?
		ORDER BY o.name ASC
	`, userID).Scan(&out).Error
	return out, err
}

// ListAll returns every organization, with the role fixed to admin. Used for
// superadmins, who manage all orgs regardless of membership.
func (r *OrganizationRepository) ListAll() ([]domain.OrganizationResponse, error) {
	var out []domain.OrganizationResponse
	err := r.db.Raw(`
		SELECT o.id, o.name, o.slug, o.created_at, o.domain, o.default_invite_role,
		       o.clients_see_only_their_space, o.guests_can_use_dev_tools,
		       o.done_needs_subtasks_done, o.timezone, 'admin' AS role,
		       (SELECT COUNT(*) FROM org_memberships c WHERE c.org_id = o.id) AS member_count
		FROM organizations o
		ORDER BY o.name ASC
	`).Scan(&out).Error
	return out, err
}

// GetMembership returns the caller's membership in an org, or ErrMembershipNotFound.
func (r *OrganizationRepository) GetMembership(orgID, userID string) (*domain.OrgMembership, error) {
	var m domain.OrgMembership
	err := r.db.Where("org_id = ? AND user_id = ?", orgID, userID).First(&m).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, ErrMembershipNotFound
	}
	if err != nil {
		return nil, err
	}
	return &m, nil
}

func (r *OrganizationRepository) ListMembers(orgID string) ([]domain.MemberResponse, error) {
	var out []domain.MemberResponse
	err := r.db.Raw(`
		SELECT m.user_id, u.username, u.name, u.email, m.role, u.last_seen_at, u.setup_pending
		FROM org_memberships m
		JOIN users u ON u.id = m.user_id
		WHERE m.org_id = ?
		ORDER BY u.username ASC
	`, orgID).Scan(&out).Error
	return out, err
}

// MemberIDs son sólo los ids, para repartir un aviso.
//
// Aparte de ListMembers a propósito: aquella une con `users` y ordena por
// nombre porque pinta una tabla, y esto corre en cada comentario que llega de
// un cliente. Nada de lo que cuesta allí hace falta aquí.
func (r *OrganizationRepository) MemberIDs(orgID string) ([]string, error) {
	var ids []string
	err := r.db.Raw(`SELECT user_id FROM org_memberships WHERE org_id = ?`, orgID).
		Scan(&ids).Error
	return ids, err
}

// AdminIDs: los admins de una organización, para los avisos que piden actuar
// sobre la infraestructura (un backup que falla).
func (r *OrganizationRepository) AdminIDs(orgID string) ([]string, error) {
	var ids []string
	err := r.db.Raw(`SELECT user_id FROM org_memberships WHERE org_id = ? AND role = ?`, orgID, domain.OrgRoleAdmin).
		Scan(&ids).Error
	return ids, err
}

// UpsertMember adds or updates a membership. Returns ErrUserNotFound if the
// target user does not exist.
func (r *OrganizationRepository) UpsertMember(orgID, userID string, role domain.OrgRole) error {
	var users int64
	if err := r.db.Model(&domain.User{}).Where("id = ?", userID).Count(&users).Error; err != nil {
		return err
	}
	if users == 0 {
		return ErrUserNotFound
	}
	var existing domain.OrgMembership
	err := r.db.Where("org_id = ? AND user_id = ?", orgID, userID).First(&existing).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return r.db.Create(&domain.OrgMembership{OrgID: orgID, UserID: userID, Role: role}).Error
	}
	if err != nil {
		return err
	}
	return r.db.Model(&domain.OrgMembership{}).
		Where("org_id = ? AND user_id = ?", orgID, userID).
		Update("role", role).Error
}

func (r *OrganizationRepository) UpdateMemberRole(orgID, userID string, role domain.OrgRole) error {
	res := r.db.Model(&domain.OrgMembership{}).
		Where("org_id = ? AND user_id = ?", orgID, userID).
		Update("role", role)
	if res.Error != nil {
		return res.Error
	}
	if res.RowsAffected == 0 {
		return ErrMembershipNotFound
	}
	return nil
}

// DMs: the conversations, over the same connection.
func (r *OrganizationRepository) DMs() *DMRepository { return NewDMRepository(r.db) }

// RemoveMember takes somebody out of the organization and of its private
// groups: coming back must not bring them back. It answers the line each group
// keeps.
func (r *OrganizationRepository) RemoveMember(orgID, userID string) ([]*domain.DMMessage, error) {
	var left []*domain.DMMessage
	err := r.db.Transaction(func(tx *gorm.DB) error {
		var err error
		if left, err = leaveGroupsOf(tx, userID, orgID); err != nil {
			return err
		}
		res := tx.Where("org_id = ? AND user_id = ?", orgID, userID).Delete(&domain.OrgMembership{})
		if res.Error != nil {
			return res.Error
		}
		if res.RowsAffected == 0 {
			return ErrMembershipNotFound
		}
		return nil
	})
	return left, err
}

// CountAdmins returns how many admins an org has (used to block removing the
// last admin).
func (r *OrganizationRepository) CountAdmins(orgID string) (int64, error) {
	var n int64
	err := r.db.Model(&domain.OrgMembership{}).
		Where("org_id = ? AND role = ?", orgID, domain.OrgRoleAdmin).
		Count(&n).Error
	return n, err
}

// AdministersSomeoneIn: si `targetID` está en alguna organización de la que
// `adminID` es admin. Es lo que deja a un admin mover a su gente entre sus
// organizaciones sin invitarla: ya la administra.
func (r *OrganizationRepository) AdministersSomeoneIn(adminID, targetID string) (bool, error) {
	var n int64
	err := r.db.Table("org_memberships AS a").
		Joins("JOIN org_memberships AS t ON t.org_id = a.org_id").
		Where("a.user_id = ? AND a.role = ? AND t.user_id = ?", adminID, domain.OrgRoleAdmin, targetID).
		Count(&n).Error
	return n > 0, err
}
