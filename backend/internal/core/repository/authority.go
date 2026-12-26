package repository

import (
	"errors"
	"strings"
	"time"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// El mapa de autoridad y el registro de acciones (command-and-control-605,
// ver domain/authority.go).

var (
	ErrAuthorityRuleNotFound = errors.New("authority-rule-not-found")
	// ErrAuthorityRuleReplaced: la regla que se quiere reemplazar ya la
	// reemplazó otra. Dos personas cambiando la misma a la vez: gana una.
	ErrAuthorityRuleReplaced = errors.New("authority-rule-replaced")
)

type AuthorityRepository struct{ db *gorm.DB }

func NewAuthorityRepository(db *gorm.DB) *AuthorityRepository { return &AuthorityRepository{db: db} }

// Authority: el mapa, desde el repositorio de pedidos, para no cambiar quién
// construye el servicio de pedidos.
func (r *RequestRepository) Authority() *AuthorityRepository { return NewAuthorityRepository(r.db) }

// EnsureAuthorityIndexes: la semilla no duplica (se salta lo que ya está) y
// una regla sólo la reemplaza una. GORM no sabe escribir un índice parcial.
func EnsureAuthorityIndexes(db *gorm.DB) error {
	if err := db.Exec(`CREATE UNIQUE INDEX IF NOT EXISTS idx_authority_rules_seed
		ON authority_rules (org_id, action, surface, seed_batch) WHERE seed_batch <> ''`).Error; err != nil {
		return err
	}
	return db.Exec(`CREATE UNIQUE INDEX IF NOT EXISTS idx_authority_rules_supersedes
		ON authority_rules (supersedes_id) WHERE supersedes_id <> ''`).Error
}

// PolicyMode: el modo de la organización. Vacío o desconocido vale off.
// RequiresAction: whether this organization refuses a request that does not
// declare its action (command-and-control-779). Off unless someone turns it on.
func (r *AuthorityRepository) RequiresAction(orgID string) bool {
	var on bool
	r.db.Table("organizations").Select("action_required").Where("id = ?", orgID).Scan(&on)
	return on
}

func (r *AuthorityRepository) PolicyMode(orgID string) string {
	var mode string
	r.db.Table("organizations").Select("action_policy_mode").Where("id = ?", orgID).Scan(&mode)
	if !domain.ValidPolicyMode(mode) {
		return domain.PolicyOff
	}
	return mode
}

// OrgsInMode: las organizaciones en un modo; el relevo sólo mira `enforce`.
func (r *AuthorityRepository) OrgsInMode(mode string) ([]string, error) {
	var ids []string
	err := r.db.Table("organizations").Where("action_policy_mode = ?", mode).Pluck("id", &ids).Error
	return ids, err
}

// Rules: todas las de la organización, también las reemplazadas.
func (r *AuthorityRepository) Rules(orgID string) ([]domain.AuthorityRule, error) {
	out := []domain.AuthorityRule{}
	err := r.db.Where("org_id = ?", orgID).Order("created_at ASC, id ASC").Find(&out).Error
	return out, err
}

func (r *AuthorityRepository) Rule(id string) (*domain.AuthorityRule, error) {
	var rule domain.AuthorityRule
	if err := r.db.Where("id = ?", id).First(&rule).Error; err != nil {
		if errors.Is(err, gorm.ErrRecordNotFound) {
			return nil, ErrAuthorityRuleNotFound
		}
		return nil, err
	}
	return &rule, nil
}

// CreateRule: una regla nueva. Si reemplaza a otra, el índice único de
// `supersedes_id` hace que sólo una gane.
func (r *AuthorityRepository) CreateRule(rule *domain.AuthorityRule) error {
	err := r.db.Create(rule).Error
	if err != nil && rule.SupersedesID != "" && strings.Contains(err.Error(), "idx_authority_rules_supersedes") {
		return ErrAuthorityRuleReplaced
	}
	return err
}

// Seed inserts missing seed rules for an organization without overwriting or
// duplicating existing (action, surface) rules, including custom user-edited ones.
func (r *AuthorityRepository) Seed(orgID string, seed domain.AuthoritySeed) (int64, error) {
	all := seed.SeedRules(orgID)
	if len(all) == 0 {
		return 0, nil
	}
	type actionSurface struct {
		Action  string
		Surface string
	}
	var existing []actionSurface
	if err := r.db.Model(&domain.AuthorityRule{}).
		Select("action, surface").
		Where("org_id = ?", orgID).
		Find(&existing).Error; err != nil {
		return 0, err
	}
	seen := make(map[string]bool, len(existing))
	for _, e := range existing {
		seen[strings.ToLower(strings.TrimSpace(e.Action))+"\x00"+strings.ToLower(strings.TrimSpace(e.Surface))] = true
	}
	rows := make([]domain.AuthorityRule, 0, len(all))
	for _, row := range all {
		key := strings.ToLower(strings.TrimSpace(row.Action)) + "\x00" + strings.ToLower(strings.TrimSpace(row.Surface))
		if seen[key] {
			continue
		}
		seen[key] = true
		rows = append(rows, row)
	}
	if len(rows) == 0 {
		return 0, nil
	}
	res := r.db.Clauses(clause.OnConflict{DoNothing: true}).Create(&rows)
	return res.RowsAffected, res.Error
}

// TaskAssignees: quién lleva la tarea, la principal primero. Sólo lee.
func (r *AuthorityRepository) TaskAssignees(taskID string) []string {
	var ids []string
	r.db.Table("item_assignees").Where("item_id = ?", taskID).
		Order(`"primary" DESC, user_id ASC`).Pluck("user_id", &ids)
	return ids
}

func (r *AuthorityRepository) IsMember(orgID, userID string) bool {
	var n int64
	r.db.Table("org_memberships").Where("org_id = ? AND user_id = ?", orgID, userID).Count(&n)
	return n > 0
}

// ─── El relevo ───────────────────────────────────────────────────────────────

// OpenOwnerQuestions: los pedidos abiertos de clase 3 de unas organizaciones.
func (r *AuthorityRepository) OpenOwnerQuestions(orgIDs []string) ([]domain.Request, error) {
	out := []domain.Request{}
	if len(orgIDs) == 0 {
		return out, nil
	}
	err := r.db.Where("org_id IN ? AND status = ? AND action_class = ?", orgIDs, domain.RequestOpen, int16(domain.ClassAskOwner)).
		Order("created_at ASC").Find(&out).Error
	return out, err
}

// ─── El registro de acciones ─────────────────────────────────────────────────

func (r *AuthorityRepository) CreateAction(a *domain.ActionRecord) error {
	return r.db.Create(a).Error
}

type ActionFilter struct {
	OrgIDs []string
	TaskID string
	Since  *time.Time
	Limit  int
}

func (r *AuthorityRepository) ListActions(f ActionFilter) ([]domain.ActionRecord, error) {
	out := []domain.ActionRecord{}
	if len(f.OrgIDs) == 0 {
		return out, nil
	}
	tx := r.db.Where("org_id IN ?", f.OrgIDs)
	if f.TaskID != "" {
		tx = tx.Where("task_id = ?", f.TaskID)
	}
	if f.Since != nil {
		tx = tx.Where("created_at >= ?", *f.Since)
	}
	limit := f.Limit
	if limit <= 0 || limit > 200 {
		limit = 200
	}
	err := tx.Order("created_at DESC, id DESC").Limit(limit).Find(&out).Error
	return out, err
}
