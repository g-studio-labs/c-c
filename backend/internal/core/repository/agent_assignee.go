package repository

import (
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"gorm.io/gorm"
)

// TokensByID: the tokens among `ids`, named or not.
func (r *TaskRepository) TokensByID(ids []string) ([]domain.PersonalAccessToken, error) {
	out := []domain.PersonalAccessToken{}
	if len(ids) == 0 {
		return out, nil
	}
	err := r.db.Where("id IN ?", ids).Find(&out).Error
	return out, err
}

// AgentAssigneeIDs: the token ids a task is assigned to.
func (r *TaskRepository) AgentAssigneeIDs(itemID string) ([]string, error) {
	out := []string{}
	err := r.db.Model(&domain.ItemAgentAssignee{}).Where("item_id = ?", itemID).
		Order("created_at").Pluck("token_id", &out).Error
	return out, err
}

// SetAgentAssignees replaces the identities on a task, keeping the rows that
// stay so their assignment time does not move.
func (r *TaskRepository) SetAgentAssignees(itemID string, tokenIDs []string) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		q := tx.Where("item_id = ?", itemID)
		if len(tokenIDs) > 0 {
			q = q.Where("token_id NOT IN ?", tokenIDs)
		}
		if err := q.Delete(&domain.ItemAgentAssignee{}).Error; err != nil {
			return err
		}
		now := time.Now()
		for _, id := range tokenIDs {
			if err := tx.Exec(`INSERT INTO item_agent_assignees (item_id, token_id, created_at)
				VALUES (?, ?, ?) ON CONFLICT DO NOTHING`, itemID, id, now).Error; err != nil {
				return err
			}
		}
		return nil
	})
}

// AgentsOf: the identities a task is assigned to, with their owner's name.
func (r *TaskRepository) AgentsOf(itemID string) ([]domain.TaskAgent, error) {
	out := []domain.TaskAgent{}
	err := r.db.Table("item_agent_assignees a").
		Select(`t.id, t.agent_name AS name, t.user_id AS owner_id,
			COALESCE((SELECT `+nombreVisible+` FROM users WHERE id = t.user_id), '') AS owner_name`).
		Joins("JOIN personal_access_tokens t ON t.id = a.token_id").
		Where("a.item_id = ? AND t.agent_name <> ''", itemID).
		Order("a.created_at, t.agent_name").
		Scan(&out).Error
	return out, err
}

// OrgAgents: the identities that can take a task of this organization — a
// live token with an agent name whose owner belongs to it. No secret, preview
// or scope travels here.
func (r *TaskRepository) OrgAgents(orgID string) ([]domain.TaskAgent, error) {
	out := []domain.TaskAgent{}
	err := r.db.Table("personal_access_tokens t").
		Select(`t.id, t.agent_name AS name, t.user_id AS owner_id,
			COALESCE((SELECT `+nombreVisible+` FROM users WHERE id = t.user_id), '') AS owner_name`).
		Joins("JOIN org_memberships m ON m.user_id = t.user_id AND m.org_id = ?", orgID).
		Where("t.agent_name <> '' AND (t.expires_at IS NULL OR t.expires_at > ?)", time.Now()).
		Order("t.agent_name").
		Scan(&out).Error
	return out, err
}
