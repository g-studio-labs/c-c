package repository

import (
	"errors"
	"strings"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"gorm.io/gorm"
)

var ErrUsernameTaken = errors.New("username already in use")

type AuthRepository struct {
	db *gorm.DB
}

func NewAuthRepository(db *gorm.DB) *AuthRepository {
	return &AuthRepository{db: db}
}

// CreateUser inserts a new user, rejecting a duplicate username.
func (r *AuthRepository) CreateUser(u *domain.User) error {
	var count int64
	if err := r.db.Model(&domain.User{}).Where("lower(username) = lower(?)", u.Username).Count(&count).Error; err != nil {
		return err
	}
	if count > 0 {
		return ErrUsernameTaken
	}
	return r.db.Create(u).Error
}

// ListUsers returns all users ordered by username (superadmin console).
func (r *AuthRepository) ListUsers() ([]domain.User, error) {
	var users []domain.User
	err := r.db.Order("username ASC").Find(&users).Error
	return users, err
}

// UpdateUser applies a set of column updates to a user by id.
func (r *AuthRepository) UpdateUser(id string, fields map[string]any) error {
	if len(fields) == 0 {
		return nil
	}
	res := r.db.Model(&domain.User{}).Where("id = ?", id).Updates(fields)
	if res.Error != nil {
		return res.Error
	}
	if res.RowsAffected == 0 {
		return errors.New("user not found")
	}
	return nil
}

// CountSuperadmins returns how many platform superadmins exist (used to block
// removing the last one).
func (r *AuthRepository) CountSuperadmins() (int64, error) {
	var n int64
	err := r.db.Model(&domain.User{}).Where("is_superadmin = ?", true).Count(&n).Error
	return n, err
}

// SoleAdminOrgCount returns how many organizations the user is the ONLY admin
// of — deleting them would leave those orgs adminless.
func (r *AuthRepository) SoleAdminOrgCount(userID string) (int64, error) {
	var n int64
	err := r.db.Raw(`
		SELECT COUNT(*) FROM (
			SELECT m.org_id
			FROM org_memberships m
			WHERE m.role = 'admin'
			GROUP BY m.org_id
			HAVING COUNT(*) = 1 AND MAX(m.user_id) = ?
		) sole
	`, userID).Scan(&n).Error
	return n, err
}

// DMs: the conversations, over the same connection.
func (r *AuthRepository) DMs() *DMRepository { return NewDMRepository(r.db) }

// DeleteUser removes a user and all of their org memberships in one tx. It
// answers the line each private group they were in keeps.
func (r *AuthRepository) DeleteUser(id string) ([]*domain.DMMessage, error) {
	var left []*domain.DMMessage
	err := r.db.Transaction(func(tx *gorm.DB) error {
		var err error
		if left, err = leaveGroupsOf(tx, id, ""); err != nil {
			return err
		}
		if err := tx.Where("user_id = ?", id).Delete(&domain.OrgMembership{}).Error; err != nil {
			return err
		}
		if err := tx.Where("user_id = ?", id).Delete(&domain.Passkey{}).Error; err != nil {
			return err
		}
		return tx.Delete(&domain.User{}, "id = ?", id).Error
	})
	return left, err
}

func (r *AuthRepository) FindByUsername(username string) (*domain.User, error) {
	user, err := findByUsernameFold(r.db, username)
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, errors.New("user not found")
	}
	return user, err
}

// findByUsernameFold busca el usuario sin distinguir mayúsculas: quien se
// registró como «Itzramn» escribe «itzramn» al entrar o al pedir otra
// contraseña, y no encontrarla la dejaba fuera sin decir por qué (25-nov). La
// forma exacta gana; si no, sólo vale una coincidencia única, para no entrar
// en la cuenta de otro si alguna vez hubo dos que sólo cambian en mayúsculas.
func findByUsernameFold(db *gorm.DB, username string) (*domain.User, error) {
	var user domain.User
	err := db.Where("username = ?", username).First(&user).Error
	if !errors.Is(err, gorm.ErrRecordNotFound) {
		if err != nil {
			return nil, err
		}
		return &user, nil
	}
	var found []domain.User
	if err := db.Where("lower(username) = lower(?)", username).Limit(2).Find(&found).Error; err != nil {
		return nil, err
	}
	if len(found) != 1 {
		return nil, gorm.ErrRecordNotFound
	}
	return &found[0], nil
}

// OrgClaimsForUser returns the compact org memberships embedded in the access
// token so scoping middleware can decide access without a DB round-trip.
func (r *AuthRepository) OrgClaimsForUser(userID string) ([]domain.OrgMembershipClaim, error) {
	var claims []domain.OrgMembershipClaim
	err := r.db.
		Model(&domain.OrgMembership{}).
		Select("org_id", "role").
		Where("user_id = ?", userID).
		Scan(&claims).Error
	if err != nil {
		return nil, err
	}
	return claims, nil
}

func (r *AuthRepository) FindByID(id string) (*domain.User, error) {
	var user domain.User
	if err := r.db.First(&user, "id = ?", id).Error; err != nil {
		if errors.Is(err, gorm.ErrRecordNotFound) {
			return nil, errors.New("user not found")
		}
		return nil, err
	}
	return &user, nil
}

// SearchByUsername returns up to `limit` users whose username matches the query
// (case-insensitive prefix). The caller (`excludeID`) is filtered out so users
// don't see themselves in share autocomplete.
// SearchUsersInOrg finds colleagues: people who share an organization with the
// caller.
//
// Separate from SearchByUsername rather than a filter bolted onto it, because
// the two answer different questions and both are needed. That one searches the
// whole platform, which is right for a superadmin adding somebody to an org —
// they have to be findable before they belong anywhere. This one is for
// mentioning and messaging, where offering a name from another client's
// organization is offering to do something nobody here may do.
func (r *AuthRepository) SearchUsersInOrg(query, orgID, excludeID string, limit int) ([]domain.User, error) {
	if limit <= 0 {
		limit = 10
	}
	if orgID == "" {
		// No organization, no colleagues. Falling back to the platform-wide
		// search here would turn a missing parameter into a leak.
		return []domain.User{}, nil
	}
	var users []domain.User
	q := r.db.
		Joins("JOIN org_memberships m ON m.user_id = users.id AND m.org_id = ?", orgID).
		Where("LOWER(users.username) LIKE ?", "%"+strings.ToLower(query)+"%").
		Order("users.username ASC").
		Limit(limit)
	if excludeID != "" {
		q = q.Where("users.id <> ?", excludeID)
	}
	if err := q.Find(&users).Error; err != nil {
		return nil, err
	}
	return users, nil
}

// FindExactUsername: la cuenta con ese usuario exacto (sin distinguir
// mayúsculas), o ninguna. Es lo que puede buscar quien no es superadmin fuera
// de sus organizaciones: a quien ya conoce, no un directorio.
func (r *AuthRepository) FindExactUsername(username, excludeID string) ([]domain.User, error) {
	var users []domain.User
	q := r.db.Where("LOWER(username) = ?", strings.ToLower(username)).Limit(1)
	if excludeID != "" {
		q = q.Where("id <> ?", excludeID)
	}
	err := q.Find(&users).Error
	return users, err
}

func (r *AuthRepository) SearchByUsername(query, excludeID string, limit int) ([]domain.User, error) {
	if limit <= 0 {
		limit = 10
	}
	var users []domain.User
	q := r.db.
		Where("LOWER(username) LIKE ?", "%"+strings.ToLower(query)+"%").
		Order("username ASC").
		Limit(limit)
	if excludeID != "" {
		q = q.Where("id <> ?", excludeID)
	}
	if err := q.Find(&users).Error; err != nil {
		return nil, err
	}
	return users, nil
}

// TouchLastSeen records that an account did something, at most once every
// `MinTouchInterval`.
//
// The condition is in the WHERE and not in Go on purpose: two requests arriving
// together would both read a stale timestamp and both decide to write, and the
// point of this is that it is cheap. Written by the database or not at all.
func (r *AuthRepository) TouchLastSeen(userID string) {
	r.TouchLastSeenWrote(userID)
}

// TouchLastSeenWrote is TouchLastSeen that also says whether the mark moved,
// so callers can announce a person showing up without a second query.
func (r *AuthRepository) TouchLastSeenWrote(userID string) bool {
	if userID == "" {
		return false
	}
	res := r.db.Exec(`
		UPDATE users SET last_seen_at = NOW()
		WHERE id = ? AND (last_seen_at IS NULL OR last_seen_at < NOW() - INTERVAL '5 minutes')
	`, userID)
	return res.Error == nil && res.RowsAffected > 0
}
