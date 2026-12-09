package repository

import (
	"errors"
	"fmt"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"gorm.io/gorm"
)

var ErrTokenNotFound = errors.New("token not found")

type TokenRepository struct {
	db *gorm.DB
}

func NewTokenRepository(db *gorm.DB) *TokenRepository {
	return &TokenRepository{db: db}
}

func (r *TokenRepository) Create(t *domain.PersonalAccessToken) error {
	return r.db.Create(t).Error
}

func (r *TokenRepository) ListByUser(userID string) ([]domain.PersonalAccessToken, error) {
	var out []domain.PersonalAccessToken
	err := r.db.Where("user_id = ?", userID).Order("created_at DESC").Find(&out).Error
	return out, err
}

// FindActiveByHash resolves a presented token. Expired tokens don't match.
func (r *TokenRepository) FindActiveByHash(hash []byte) (*domain.PersonalAccessToken, error) {
	var t domain.PersonalAccessToken
	err := r.db.
		Where("token_hash = ?", hash).
		Where("expires_at IS NULL OR expires_at > ?", time.Now()).
		First(&t).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, ErrTokenNotFound
	}
	if err != nil {
		return nil, err
	}
	return &t, nil
}

// Delete revokes a token, scoped to its owner so one user can't revoke another's.
// The tasks assigned to its agent identity lose it in the same transaction:
// an assignment to a token nobody can use any more is work nobody will do.
func (r *TokenRepository) Delete(id, userID string) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		res := tx.Where("id = ? AND user_id = ?", id, userID).Delete(&domain.PersonalAccessToken{})
		if res.Error != nil {
			return res.Error
		}
		if res.RowsAffected == 0 {
			return ErrTokenNotFound
		}
		if err := tx.Where("token_id = ?", id).Delete(&domain.SpaceAgent{}).Error; err != nil {
			return err
		}
		return tx.Where("token_id = ?", id).Delete(&domain.ItemAgentAssignee{}).Error
	})
}

// AgentNameTaken: whether a person's username or another token's agent
// identity already answers to this name, case ignored.
func (r *TokenRepository) AgentNameTaken(name, exceptTokenID string) (bool, error) {
	var n int64
	err := r.db.Raw(`SELECT
		(SELECT COUNT(*) FROM users WHERE lower(username) = lower(?)) +
		(SELECT COUNT(*) FROM personal_access_tokens WHERE lower(agent_name) = lower(?) AND id <> ?)`,
		name, name, exceptTokenID).Scan(&n).Error
	return n > 0, err
}

// AgentNameConflict is one agent name that would break the unique index or
// pass for a person: shared by several tokens, or equal to a username.
type AgentNameConflict struct {
	Name     string
	Tokens   int64
	Username bool
}

// AgentNameConflictsSQL is read-only, and is what to run against production
// before deploying the unique index.
const AgentNameConflictsSQL = `SELECT n.name, n.tokens,
	EXISTS (SELECT 1 FROM users u WHERE lower(u.username) = n.name) AS username
	FROM (SELECT lower(agent_name) AS name, COUNT(*) AS tokens
		FROM personal_access_tokens WHERE agent_name <> '' GROUP BY lower(agent_name)) n
	WHERE n.tokens > 1 OR EXISTS (SELECT 1 FROM users u WHERE lower(u.username) = n.name)
	ORDER BY n.name`

func AgentNameConflicts(db *gorm.DB) ([]AgentNameConflict, error) {
	out := []AgentNameConflict{}
	err := db.Raw(AgentNameConflictsSQL).Scan(&out).Error
	return out, err
}

// EnsureTokenAgentIndex makes an agent name unique among live tokens, case
// ignored. Refused while duplicates exist, so they are reported first instead
// of failing inside CREATE INDEX.
func EnsureTokenAgentIndex(db *gorm.DB) error {
	conflicts, err := AgentNameConflicts(db)
	if err != nil {
		return err
	}
	for _, c := range conflicts {
		if c.Tokens > 1 {
			return fmt.Errorf("agent name %q is on %d tokens; rename all but one before the unique index can exist", c.Name, c.Tokens)
		}
	}
	return db.Exec(`CREATE UNIQUE INDEX IF NOT EXISTS idx_pat_agent_name_lower
		ON personal_access_tokens (lower(agent_name)) WHERE agent_name <> ''`).Error
}

// Update changes a token's name and scopes, scoped to its owner for the same
// reason Delete is: one user must not be able to re-permission another's token.
//
// Takes a map rather than a struct so an empty scope string — "make this
// read-only" — actually gets written. GORM's struct updates skip zero values,
// which would silently turn the most security-relevant edit into a no-op.
func (r *TokenRepository) Update(id, userID string, fields map[string]any) error {
	if len(fields) == 0 {
		return nil
	}
	res := r.db.Model(&domain.PersonalAccessToken{}).
		Where("id = ? AND user_id = ?", id, userID).
		Updates(fields)
	if res.Error != nil {
		return res.Error
	}
	if res.RowsAffected == 0 {
		return ErrTokenNotFound
	}
	return nil
}

// FindByIDForUser reads one of the caller's own tokens.
func (r *TokenRepository) FindByIDForUser(id, userID string) (*domain.PersonalAccessToken, error) {
	var t domain.PersonalAccessToken
	if err := r.db.Where("id = ? AND user_id = ?", id, userID).First(&t).Error; err != nil {
		return nil, ErrTokenNotFound
	}
	return &t, nil
}

// TouchLastUsed records usage, throttled to at most one write per minute so a
// busy client doesn't add a DB write to every request.
func (r *TokenRepository) TouchLastUsed(id string, now time.Time) {
	r.db.Model(&domain.PersonalAccessToken{}).
		Where("id = ? AND (last_used_at IS NULL OR last_used_at < ?)", id, now.Add(-time.Minute)).
		Update("last_used_at", now)
}
