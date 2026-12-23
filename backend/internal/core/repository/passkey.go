package repository

import (
	"errors"
	"time"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

var (
	// ErrPasskeyNotFound: it does not exist or belongs to someone else.
	ErrPasskeyNotFound = errors.New("passkey-not-found")
	ErrPasskeyExists   = errors.New("passkey-exists")
	// ErrPasskeyCeremony: unknown, already answered, expired or of another kind.
	ErrPasskeyCeremony = errors.New("passkey-expired")
)

type PasskeyRepository struct{ db *gorm.DB }

func NewPasskeyRepository(db *gorm.DB) *PasskeyRepository { return &PasskeyRepository{db: db} }

func (r *PasskeyRepository) SaveCeremony(c *domain.PasskeyCeremony, now time.Time) error {
	if err := r.db.Where("expires_at < ?", now).Delete(&domain.PasskeyCeremony{}).Error; err != nil {
		return err
	}
	return r.db.Create(c).Error
}

// TakeCeremony deletes and returns a ceremony in one statement, so a challenge
// is answered once even by two requests at the same time.
func (r *PasskeyRepository) TakeCeremony(id, purpose string, now time.Time) (*domain.PasskeyCeremony, error) {
	var rows []domain.PasskeyCeremony
	err := r.db.Clauses(clause.Returning{}).Where("id = ? AND purpose = ?", id, purpose).Delete(&rows).Error
	if err != nil {
		return nil, err
	}
	if len(rows) != 1 || now.After(rows[0].ExpiresAt) {
		return nil, ErrPasskeyCeremony
	}
	return &rows[0], nil
}

func (r *PasskeyRepository) List(userID string) ([]domain.Passkey, error) {
	var out []domain.Passkey
	err := r.db.Where("user_id = ?", userID).Order("created_at, id").Find(&out).Error
	return out, err
}

func (r *PasskeyRepository) FindByCredential(credentialID []byte) (*domain.Passkey, error) {
	var row domain.Passkey
	err := r.db.Where("credential_id = ?", credentialID).Take(&row).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, ErrPasskeyNotFound
	}
	return &row, err
}

func (r *PasskeyRepository) Create(row *domain.Passkey) error {
	res := r.db.Clauses(clause.OnConflict{Columns: []clause.Column{{Name: "credential_id"}}, DoNothing: true}).Create(row)
	if res.Error == nil && res.RowsAffected == 0 {
		return ErrPasskeyExists
	}
	return res.Error
}

// Used writes back what a good sign-in changes.
func (r *PasskeyRepository) Used(id string, signCount int64, flags int16, now time.Time) error {
	return r.db.Model(&domain.Passkey{}).Where("id = ?", id).
		Updates(map[string]any{"sign_count": signCount, "flags": flags, "last_used_at": now}).Error
}

func (r *PasskeyRepository) Rename(userID, id, name string) error {
	return oneOwnPasskey(r.db.Model(&domain.Passkey{}).Where("id = ? AND user_id = ?", id, userID).Update("name", name))
}

func (r *PasskeyRepository) Delete(userID, id string) error {
	return oneOwnPasskey(r.db.Where("id = ? AND user_id = ?", id, userID).Delete(&domain.Passkey{}))
}

func oneOwnPasskey(res *gorm.DB) error {
	if res.Error == nil && res.RowsAffected == 0 {
		return ErrPasskeyNotFound
	}
	return res.Error
}

// DisplayName is what the authenticator shows next to the username.
func (r *PasskeyRepository) DisplayName(userID string) (string, error) {
	var name string
	err := r.db.Raw("SELECT "+nombreVisible+" FROM users WHERE id = ?", userID).Scan(&name).Error
	return name, err
}
