package repository

import (
	"errors"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"gorm.io/gorm"
	"gorm.io/gorm/clause"
)

var (
	ErrOrgSkillNotFound  = errors.New("org-skill-not-found")
	ErrOrgSkillSlugTaken = errors.New("org-skill-slug-taken")
)

// OrgSkillRepository manages organization skills, immutable versions, and same-org decision resolution.
type OrgSkillRepository struct {
	db *gorm.DB
}

func NewOrgSkillRepository(db *gorm.DB) *OrgSkillRepository {
	return &OrgSkillRepository{db: db}
}

func (r *OrgSkillRepository) Create(skill *domain.OrgSkill, v1 *domain.OrgSkillVersion) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		var count int64
		if err := tx.Model(&domain.OrgSkill{}).
			Where("org_id = ? AND slug = ?", skill.OrgID, skill.Slug).
			Count(&count).Error; err != nil {
			return err
		}
		if count > 0 {
			return ErrOrgSkillSlugTaken
		}
		if skill.ID == "" {
			skill.ID = uuid.NewString()
		}
		if err := tx.Create(skill).Error; err != nil {
			if strings.Contains(err.Error(), "idx_org_skill_org_slug") || strings.Contains(strings.ToLower(err.Error()), "duplicate") {
				return ErrOrgSkillSlugTaken
			}
			return err
		}
		v1.SkillID = skill.ID
		v1.OrgID = skill.OrgID
		if v1.ID == "" {
			v1.ID = uuid.NewString()
		}
		return tx.Create(v1).Error
	})
}

func (r *OrgSkillRepository) FindBySlugOrID(orgID, slugOrID string) (*domain.OrgSkill, error) {
	var skill domain.OrgSkill
	err := r.db.Where("org_id = ? AND (id = ? OR slug = ?)", orgID, slugOrID, slugOrID).First(&skill).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, ErrOrgSkillNotFound
	}
	if err != nil {
		return nil, err
	}
	return &skill, nil
}

func (r *OrgSkillRepository) List(orgID, spaceID string, includeDisabled bool) ([]domain.OrgSkill, error) {
	q := r.db.Where("org_id = ?", orgID)
	if !includeDisabled {
		q = q.Where("enabled = ?", true)
	}
	if spaceID != "" {
		q = q.Where("space_id = '' OR space_id = ?", spaceID)
	}
	var rows []domain.OrgSkill
	if err := q.Order("slug ASC").Find(&rows).Error; err != nil {
		return nil, err
	}
	return rows, nil
}

func (r *OrgSkillRepository) Versions(skillID string) ([]domain.OrgSkillVersion, error) {
	var rows []domain.OrgSkillVersion
	if err := r.db.Where("skill_id = ?", skillID).Order("version DESC").Find(&rows).Error; err != nil {
		return nil, err
	}
	return rows, nil
}

func (r *OrgSkillRepository) Version(skillID string, version int) (*domain.OrgSkillVersion, error) {
	var v domain.OrgSkillVersion
	err := r.db.Where("skill_id = ? AND version = ?", skillID, version).First(&v).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, ErrOrgSkillNotFound
	}
	if err != nil {
		return nil, err
	}
	return &v, nil
}

func (r *OrgSkillRepository) LatestVersionsBySkillIDs(skillIDs []string) (map[string]domain.OrgSkillVersion, error) {
	out := make(map[string]domain.OrgSkillVersion)
	if len(skillIDs) == 0 {
		return out, nil
	}
	var rows []domain.OrgSkillVersion
	if err := r.db.Where("skill_id IN ?", skillIDs).Order("skill_id ASC, version DESC").Find(&rows).Error; err != nil {
		return nil, err
	}
	for _, row := range rows {
		if _, ok := out[row.SkillID]; !ok {
			out[row.SkillID] = row
		}
	}
	return out, nil
}

// Update persists skill changes and optionally appends an immutable version row inside one transaction.
func (r *OrgSkillRepository) Update(skill *domain.OrgSkill, nextVersion *domain.OrgSkillVersion) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		var locked domain.OrgSkill
		if err := tx.Clauses(clause.Locking{Strength: "UPDATE"}).
			Where("id = ? AND org_id = ?", skill.ID, skill.OrgID).
			First(&locked).Error; err != nil {
			if errors.Is(err, gorm.ErrRecordNotFound) {
				return ErrOrgSkillNotFound
			}
			return err
		}
		if nextVersion != nil {
			var maxVer int
			if err := tx.Model(&domain.OrgSkillVersion{}).
				Where("skill_id = ?", skill.ID).
				Select("COALESCE(MAX(version), 0)").
				Scan(&maxVer).Error; err != nil {
				return err
			}
			nextVer := maxVer + 1
			if nextVer <= locked.Version {
				nextVer = locked.Version + 1
			}
			skill.Version = nextVer
			nextVersion.Version = nextVer
			nextVersion.SkillID = skill.ID
			nextVersion.OrgID = skill.OrgID
			if nextVersion.ID == "" {
				nextVersion.ID = uuid.NewString()
			}
			if err := tx.Create(nextVersion).Error; err != nil {
				return err
			}
		}
		// Select all mutable columns on the struct so GORM applies jsonb serializers and saves zero values (enabled=false, space_id="").
		skill.UpdatedAt = time.Now().UTC()
		return tx.Model(&domain.OrgSkill{}).
			Where("id = ? AND org_id = ?", skill.ID, skill.OrgID).
			Select("space_id", "name", "description", "body", "decision_ids", "files", "enabled", "version", "rendered_sha256", "updated_by_id", "updated_at").
			Updates(skill).Error
	})
}

func (r *OrgSkillRepository) Delete(orgID, slugOrID string) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		var skill domain.OrgSkill
		err := tx.Where("org_id = ? AND (id = ? OR slug = ?)", orgID, slugOrID, slugOrID).First(&skill).Error
		if errors.Is(err, gorm.ErrRecordNotFound) {
			return ErrOrgSkillNotFound
		}
		if err != nil {
			return err
		}
		if err := tx.Where("skill_id = ? AND org_id = ?", skill.ID, orgID).Delete(&domain.OrgSkillVersion{}).Error; err != nil {
			return err
		}
		return tx.Where("id = ? AND org_id = ?", skill.ID, orgID).Delete(&domain.OrgSkill{}).Error
	})
}

func (r *OrgSkillRepository) ValidateSpaceInOrg(orgID, spaceID string) (bool, error) {
	if spaceID == "" {
		return true, nil
	}
	var count int64
	err := r.db.Table("task_spaces").Where("id = ? AND org_id = ?", spaceID, orgID).Count(&count).Error
	return count > 0, err
}

type decisionLookupRow struct {
	ID        string
	Title     string
	Body      string
	DecidedAt time.Time
}

// ResolveOrgDecisions resolves referenced decision IDs strictly within orgID and follows superseding heads.
func (r *OrgSkillRepository) ResolveOrgDecisions(orgID string, decisionIDs []string) ([]domain.ResolvedOrgSkillDecision, []string, error) {
	if len(decisionIDs) == 0 {
		return []domain.ResolvedOrgSkillDecision{}, nil, nil
	}
	resolved := make([]domain.ResolvedOrgSkillDecision, 0, len(decisionIDs))
	seenHead := make(map[string]bool, len(decisionIDs))
	var missing []string

	for _, id := range decisionIDs {
		var cur decisionLookupRow
		err := r.db.Table("decisions dec").
			Select("dec.id, dec.title, dec.body, dec.decided_at").
			Joins("JOIN docs d ON d.id = dec.doc_id").
			Where("d.org_id = ? AND dec.id = ?", orgID, id).
			Take(&cur).Error
		if errors.Is(err, gorm.ErrRecordNotFound) {
			missing = append(missing, id)
			continue
		}
		if err != nil {
			return nil, nil, err
		}

		// Follow superseding head within the same org, guarding against cycles.
		visited := map[string]bool{cur.ID: true}
		superseded := false
		for step := 0; step < 50; step++ {
			var next decisionLookupRow
			err := r.db.Table("decisions dec").
				Select("dec.id, dec.title, dec.body, dec.decided_at").
				Joins("JOIN docs d ON d.id = dec.doc_id").
				Where("d.org_id = ? AND dec.supersedes_id = ?", orgID, cur.ID).
				Order("dec.decided_at DESC, dec.id DESC").
				Take(&next).Error
			if errors.Is(err, gorm.ErrRecordNotFound) {
				break
			}
			if err != nil {
				return nil, nil, err
			}
			if visited[next.ID] {
				break
			}
			visited[next.ID] = true
			cur = next
			superseded = true
		}

		if seenHead[cur.ID] {
			continue
		}
		seenHead[cur.ID] = true
		entry := domain.ResolvedOrgSkillDecision{
			ID:        cur.ID,
			Title:     cur.Title,
			Body:      cur.Body,
			DecidedAt: cur.DecidedAt,
		}
		if superseded {
			entry.ResolvedFromID = id
			entry.Superseded = true
		}
		resolved = append(resolved, entry)
	}
	return resolved, missing, nil
}

func (r *OrgSkillRepository) UserNames(ids []string) (map[string]string, error) {
	out := make(map[string]string)
	if len(ids) == 0 {
		return out, nil
	}
	var rows []struct {
		ID   string
		Name string
	}
	if err := r.db.Table("users").
		Select("id, "+nombreVisible+" AS name").
		Where("id IN ?", ids).
		Scan(&rows).Error; err != nil {
		return nil, err
	}
	for _, row := range rows {
		out[row.ID] = row.Name
	}
	return out, nil
}
