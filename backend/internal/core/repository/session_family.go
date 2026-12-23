package repository

import (
	"errors"
	"sort"
	"time"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// ErrSessionNotFound: it does not exist or belongs to someone else; the answer
// does not tell which.
var ErrSessionNotFound = errors.New("session-not-found")

// signedInAt is when the oldest refresh token still kept of a family was
// issued, for families older than the session_families table.
func signedInAt(tx *gorm.DB, familyID string, fallback time.Time) (time.Time, error) {
	var first domain.RefreshSession
	err := tx.Where("family_id = ?", familyID).Order("created_at").Limit(1).Find(&first).Error
	if err != nil || first.ID == "" {
		return fallback, err
	}
	return first.CreatedAt, nil
}

// touchFamily records that a family got a new refresh token: creates its row or
// renews its last use and whatever the client says about itself. It leaves the
// row locked until the transaction ends, so a close waits for this rotation and
// then closes its token too; on a closed family it fails.
func touchFamily(tx *gorm.DB, userID, familyID string, device domain.DeviceInfo, now time.Time) error {
	since, err := signedInAt(tx, familyID, now)
	if err != nil {
		return err
	}
	updates := map[string]any{"last_used_at": now}
	for column, value := range map[string]string{
		"kind": device.Kind, "device_name": device.Name, "device_os": device.OS, "app_version": device.Version,
	} {
		if value != "" {
			updates[column] = value
		}
	}
	row := domain.SessionFamily{
		FamilyID: familyID, UserID: userID, Kind: device.Kind, DeviceName: device.Name,
		DeviceOS: device.OS, AppVersion: device.Version, SignedInAt: since, LastUsedAt: now,
	}
	err = tx.Clauses(clause.OnConflict{
		Columns: []clause.Column{{Name: "family_id"}}, DoUpdates: clause.Assignments(updates),
	}).Create(&row).Error
	if err != nil {
		return err
	}
	var stored domain.SessionFamily
	if err := tx.Take(&stored, "family_id = ?", familyID).Error; err != nil {
		return err
	}
	if stored.RevokedAt != nil || stored.UserID != userID {
		return ErrRefreshRevoked
	}
	return nil
}

// revokeFamilies closes these families of one person: the family row, which
// kills their access tokens, and every refresh token they have.
func revokeFamilies(tx *gorm.DB, userID string, ids []string, now time.Time) error {
	for _, id := range ids {
		since, err := signedInAt(tx, id, now)
		if err != nil {
			return err
		}
		row := domain.SessionFamily{FamilyID: id, UserID: userID, SignedInAt: since, LastUsedAt: now, RevokedAt: &now}
		if err := tx.Clauses(clause.OnConflict{
			Columns:   []clause.Column{{Name: "family_id"}},
			DoUpdates: clause.Assignments(map[string]any{"revoked_at": gorm.Expr("COALESCE(session_families.revoked_at, ?)", now)}),
		}).Create(&row).Error; err != nil {
			return err
		}
	}
	return tx.Model(&domain.RefreshSession{}).Where("family_id IN ? AND revoked_at IS NULL", ids).
		Update("revoked_at", now).Error
}

// liveFamilies: the families of a person that still have a refresh token that
// works.
func liveFamilies(tx *gorm.DB, userID string, now time.Time) ([]string, error) {
	var ids []string
	err := tx.Model(&domain.RefreshSession{}).
		Where("user_id = ? AND revoked_at IS NULL AND expires_at > ?", userID, now).
		Where("NOT EXISTS (SELECT 1 FROM session_families f WHERE f.family_id = refresh_sessions.family_id AND f.revoked_at IS NOT NULL)").
		Distinct().Pluck("family_id", &ids).Error
	return ids, err
}

// SessionClosed: whether an access token of this family must stop working.
func (r *AuthRepository) SessionClosed(familyID string) (bool, error) {
	var n int64
	err := r.db.Model(&domain.SessionFamily{}).Where("family_id = ? AND revoked_at IS NOT NULL", familyID).Count(&n).Error
	return n > 0, err
}

// ListSessions: the signed-in devices of a person, most recently used first.
func (r *AuthRepository) ListSessions(userID string, now time.Time) ([]domain.DeviceSession, error) {
	ids, err := liveFamilies(r.db, userID, now)
	if err != nil || len(ids) == 0 {
		return []domain.DeviceSession{}, err
	}
	var tokens []domain.RefreshSession
	if err := r.db.Where("family_id IN ?", ids).Find(&tokens).Error; err != nil {
		return nil, err
	}
	byID := map[string]*domain.DeviceSession{}
	// A family without its own row yet: the dates come from its tokens.
	for _, t := range tokens {
		s := byID[t.FamilyID]
		if s == nil {
			s = &domain.DeviceSession{ID: t.FamilyID, SignedInAt: t.CreatedAt, LastUsedAt: t.CreatedAt}
			byID[t.FamilyID] = s
		}
		if t.CreatedAt.Before(s.SignedInAt) {
			s.SignedInAt = t.CreatedAt
		}
		if t.CreatedAt.After(s.LastUsedAt) {
			s.LastUsedAt = t.CreatedAt
		}
	}
	var families []domain.SessionFamily
	if err := r.db.Where("family_id IN ?", ids).Find(&families).Error; err != nil {
		return nil, err
	}
	for _, f := range families {
		if s := byID[f.FamilyID]; s != nil {
			s.Kind, s.DeviceName, s.DeviceOS, s.Version = f.Kind, f.DeviceName, f.DeviceOS, f.AppVersion
			s.SignedInAt, s.LastUsedAt = f.SignedInAt, f.LastUsedAt
		}
	}
	out := make([]domain.DeviceSession, 0, len(byID))
	for _, s := range byID {
		out = append(out, *s)
	}
	sort.Slice(out, func(i, j int) bool {
		if !out[i].LastUsedAt.Equal(out[j].LastUsedAt) {
			return out[i].LastUsedAt.After(out[j].LastUsedAt)
		}
		return out[i].ID < out[j].ID
	})
	return out, nil
}

// CloseSession closes one device of a person, and CloseOtherSessions every one
// but `keep`. With each goes what hangs from it: the computer it connected to
// «Mi PC», and the QR it signed in with.
func (r *AuthRepository) CloseSession(userID, familyID string, now time.Time) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		ids, err := liveFamilies(tx, userID, now)
		if err != nil {
			return err
		}
		for _, id := range ids {
			if id == familyID {
				if err := closeFamilies(tx, userID, []string{id}, now); err != nil {
					return err
				}
				// A push subscription without a session, or of one already
				// closed, may belong to the device being closed.
				return tx.Where(`user_id = ? AND (session_id = '' OR session_id IN
					(SELECT family_id FROM session_families WHERE revoked_at IS NOT NULL))`, userID).
					Delete(&domain.PushSubscription{}).Error
			}
		}
		return ErrSessionNotFound
	})
}

func (r *AuthRepository) CloseOtherSessions(userID, keep string, now time.Time) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		ids, err := liveFamilies(tx, userID, now)
		if err != nil {
			return err
		}
		others := ids[:0]
		for _, id := range ids {
			if id != keep {
				others = append(others, id)
			}
		}
		if len(others) > 0 {
			if err := closeFamilies(tx, userID, others, now); err != nil {
				return err
			}
		}
		return tx.Where("user_id = ? AND session_id <> ?", userID, keep).Delete(&domain.PushSubscription{}).Error
	})
}

// closeFamilies takes its locks in the same order as the rest: computer, QR,
// family, tokens.
func closeFamilies(tx *gorm.DB, userID string, ids []string, now time.Time) error {
	if err := disconnectPCs(tx, now, "user_id = ? AND connected_by IN ?", userID, ids); err != nil {
		return err
	}
	if err := tx.Model(&domain.PCLink{}).Where("user_id = ? AND refresh_id IN ? AND revoked_at IS NULL", userID, ids).
		Update("revoked_at", now).Error; err != nil {
		return err
	}
	return revokeFamilies(tx, userID, ids, now)
}
