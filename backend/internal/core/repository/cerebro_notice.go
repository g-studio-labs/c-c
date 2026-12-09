package repository

import (
	"errors"
	"time"

	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// CerebroRepository: the sealed secrets of knowledge-base sources and who
// follows the space a source belongs to (see domain/cerebro_notice.go).
type CerebroRepository struct{ db *gorm.DB }

func NewCerebroRepository(db *gorm.DB) *CerebroRepository { return &CerebroRepository{db: db} }

// Source returns the space source, or ErrCerebroNoSource when it does not
// exist or is not a knowledge-base source.
func (r *CerebroRepository) Source(id string) (*domain.SpaceSource, error) {
	var s domain.SpaceSource
	err := r.db.Where("id = ? AND role = ? AND system = ?", id, domain.SourceKnowledge, domain.SystemCerebro).First(&s).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, domain.ErrCerebroNoSource
	}
	return &s, err
}

// Hook returns the secrets of a source, or ErrCerebroNoSource without one.
func (r *CerebroRepository) Hook(sourceID string) (*domain.CerebroHook, error) {
	var h domain.CerebroHook
	err := r.db.Where("source_id = ?", sourceID).First(&h).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, domain.ErrCerebroNoSource
	}
	return &h, err
}

// SaveSecret stores the sealed secret; the one it replaces stays as the
// previous one until `prevUntil`.
func (r *CerebroRepository) SaveSecret(sourceID string, sealed []byte, now time.Time, prevGrace time.Duration) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		var old domain.CerebroHook
		err := tx.Where("source_id = ?", sourceID).First(&old).Error
		if errors.Is(err, gorm.ErrRecordNotFound) {
			return tx.Create(&domain.CerebroHook{SourceID: sourceID, Secret: sealed, UpdatedAt: now}).Error
		}
		if err != nil {
			return err
		}
		until := now.Add(prevGrace)
		return tx.Model(&domain.CerebroHook{}).Where("source_id = ?", sourceID).Updates(map[string]any{
			"secret": sealed, "prev_secret": old.Secret, "prev_until": until, "updated_at": now}).Error
	})
}

// ClearPrevious drops the secret before the last rotation.
func (r *CerebroRepository) ClearPrevious(sourceID string) error {
	return r.db.Model(&domain.CerebroHook{}).Where("source_id = ?", sourceID).
		Updates(map[string]any{"prev_secret": nil, "prev_until": nil}).Error
}

// Followers: members of the organization who did not mute the space. Muting is
// the exception list, as for channels (see domain.SpaceMute).
func (r *CerebroRepository) Followers(orgID, spaceID string) ([]string, error) {
	var ids []string
	err := r.db.Raw(`SELECT m.user_id FROM org_memberships m
		WHERE m.org_id = ? AND NOT EXISTS (SELECT 1 FROM space_mutes x WHERE x.space_id = ? AND x.user_id = m.user_id)
		ORDER BY m.user_id`, orgID, spaceID).Scan(&ids).Error
	return ids, err
}
