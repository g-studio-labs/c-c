package repository

import (
	"encoding/json"
	"errors"
	"time"

	"github.com/google/uuid"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"gorm.io/gorm"
	"gorm.io/gorm/clause"
)

// BasecampCatchupRepository manages persisted daily Basecamp catch-up snapshots
// and the read-only queries used to assemble them.
type BasecampCatchupRepository struct{ db *gorm.DB }

func NewBasecampCatchupRepository(db *gorm.DB) *BasecampCatchupRepository {
	return &BasecampCatchupRepository{db: db}
}

// CatchupSpace identifies a space configured with Basecamp projects or sources.
type CatchupSpace struct {
	OrgID     string
	SpaceID   string
	SpaceName string
	Timezone  string
}

// SpacesWithBasecamp returns every space that has linked Basecamp projects or a
// `basecamp` entry in `space_sources`.
func (r *BasecampCatchupRepository) SpacesWithBasecamp() ([]CatchupSpace, error) {
	var rows []CatchupSpace
	err := r.db.Raw(`SELECT DISTINCT s.org_id, s.id AS space_id, s.name AS space_name,
			COALESCE((SELECT u.timezone FROM org_memberships m
				JOIN users u ON u.id = m.user_id
				WHERE m.org_id = s.org_id AND COALESCE(u.timezone, '') <> ''
				ORDER BY (m.role = 'admin') DESC, m.user_id ASC LIMIT 1), '') AS timezone
		FROM task_spaces s
		WHERE EXISTS (SELECT 1 FROM basecamp_projects p WHERE p.space_id = s.id)
			OR EXISTS (SELECT 1 FROM space_sources ss WHERE ss.space_id = s.id AND ss.system = ?)
		ORDER BY s.org_id, s.id`, domain.SystemBasecamp).Scan(&rows).Error
	return rows, err
}

// SpaceInfo loads one space's metadata and representative organization timezone.
func (r *BasecampCatchupRepository) SpaceInfo(spaceID string) (*CatchupSpace, error) {
	var row CatchupSpace
	err := r.db.Raw(`SELECT s.org_id, s.id AS space_id, s.name AS space_name,
			COALESCE((SELECT u.timezone FROM org_memberships m
				JOIN users u ON u.id = m.user_id
				WHERE m.org_id = s.org_id AND COALESCE(u.timezone, '') <> ''
				ORDER BY (m.role = 'admin') DESC, m.user_id ASC LIMIT 1), '') AS timezone
		FROM task_spaces s
		WHERE s.id = ?`, spaceID).Take(&row).Error
	if err != nil {
		return nil, err
	}
	return &row, nil
}

func (r *BasecampCatchupRepository) SpaceProjects(spaceID string) ([]domain.BasecampProject, error) {
	var out []domain.BasecampProject
	err := r.db.Where("space_id = ?", spaceID).Order("project_id ASC").Find(&out).Error
	return out, err
}

func (r *BasecampCatchupRepository) OrgProjects(orgID string) ([]domain.BasecampProject, error) {
	var out []domain.BasecampProject
	err := r.db.Where("org_id = ?", orgID).Order("project_id ASC").Find(&out).Error
	return out, err
}

func (r *BasecampCatchupRepository) SpaceBasecampSources(spaceID string) ([]domain.SpaceSource, error) {
	var out []domain.SpaceSource
	err := r.db.Where("space_id = ? AND system = ?", spaceID, domain.SystemBasecamp).
		Order("created_at ASC, id ASC").Find(&out).Error
	return out, err
}

func (r *BasecampCatchupRepository) SpaceThreads(orgID string, projectIDs []int64) ([]domain.BasecampThread, error) {
	if len(projectIDs) == 0 {
		return nil, nil
	}
	var out []domain.BasecampThread
	err := r.db.Where("org_id = ? AND project_id IN ?", orgID, projectIDs).
		Order("awaiting_since ASC NULLS LAST, recording_id ASC").Find(&out).Error
	return out, err
}

func (r *BasecampCatchupRepository) OrgThreads(orgID string) ([]domain.BasecampThread, error) {
	var out []domain.BasecampThread
	err := r.db.Where("org_id = ?", orgID).Order("last_event_at DESC NULLS LAST, recording_id ASC").Find(&out).Error
	return out, err
}

func (r *BasecampCatchupRepository) PeopleMap(orgID string) (map[int64]domain.BasecampPerson, map[int64]bool, error) {
	var list []domain.BasecampPerson
	if err := r.db.Where("org_id = ?", orgID).Find(&list).Error; err != nil {
		return nil, nil, err
	}
	people := make(map[int64]domain.BasecampPerson, len(list))
	for _, p := range list {
		people[p.PersonID] = p
	}
	teams, err := (&BasecampRepository{db: r.db}).TeamCompanies(orgID)
	if err != nil {
		return nil, nil, err
	}
	return people, teams, nil
}

func (r *BasecampCatchupRepository) MemberNames(orgID string) (map[string]string, error) {
	type row struct{ UserID, Name string }
	var rows []row
	err := r.db.Raw(`SELECT m.user_id, `+nombreVisible+` AS name
		FROM org_memberships m
		JOIN users u ON u.id = m.user_id
		WHERE m.org_id = ?`, orgID).Scan(&rows).Error
	if err != nil {
		return nil, err
	}
	out := make(map[string]string, len(rows))
	for _, x := range rows {
		out[x.UserID] = x.Name
	}
	return out, nil
}

// CatchupTaskLink summarizes the cac task linked to a Basecamp recording.
type CatchupTaskLink struct {
	RecordingID  int64
	TaskID       string
	TaskRef      string
	AssigneeID   string
	AssigneeName string
}

func (r *BasecampCatchupRepository) LinksForRecordings(orgID string, recIDs []int64) (map[int64]CatchupTaskLink, error) {
	out := map[int64]CatchupTaskLink{}
	if len(recIDs) == 0 {
		return out, nil
	}
	type row struct {
		RecordingID  int64
		TaskID       string
		TaskRef      string
		AssigneeID   string
		AssigneeName string
	}
	var rows []row
	err := r.db.Raw(`SELECT l.recording_id, i.id AS task_id, `+taskRefSQL("i")+` AS task_ref,
			COALESCE(i.assignee_user_id, (SELECT a.user_id FROM item_assignees a WHERE a.item_id = i.id ORDER BY a.primary DESC, a.user_id LIMIT 1), '') AS assignee_id,
			COALESCE((SELECT `+nombreVisible+` FROM users u WHERE u.id = COALESCE(i.assignee_user_id,
				(SELECT a.user_id FROM item_assignees a WHERE a.item_id = i.id ORDER BY a.primary DESC, a.user_id LIMIT 1))), '') AS assignee_name
		FROM basecamp_links l
		JOIN items i ON i.id = l.item_id AND i.deleted_at IS NULL
		WHERE l.org_id = ? AND l.recording_id IN ?`, orgID, recIDs).Scan(&rows).Error
	if err != nil {
		return nil, err
	}
	for _, x := range rows {
		out[x.RecordingID] = CatchupTaskLink(x)
	}
	return out, nil
}

// InsertCatchupIfMissing stores the morning snapshot once per (space_id, day).
func (r *BasecampCatchupRepository) InsertCatchupIfMissing(row *domain.BasecampCatchup) (bool, error) {
	if row.ID == "" {
		row.ID = uuid.NewString()
	}
	res := r.db.Clauses(clause.OnConflict{
		Columns:   []clause.Column{{Name: "space_id"}, {Name: "day"}},
		DoNothing: true,
	}).Create(row)
	if res.Error != nil {
		return false, res.Error
	}
	return res.RowsAffected == 1, nil
}

// UpsertCatchup creates or replaces the catch-up snapshot for (space_id, day).
func (r *BasecampCatchupRepository) UpsertCatchup(row *domain.BasecampCatchup) error {
	if row.ID == "" {
		row.ID = uuid.NewString()
	}
	return r.db.Clauses(clause.OnConflict{
		Columns:   []clause.Column{{Name: "space_id"}, {Name: "day"}},
		DoUpdates: clause.AssignmentColumns([]string{"org_id", "built_at", "sync_since", "summary", "items", "updated_at"}),
	}).Create(row).Error
}

func (r *BasecampCatchupRepository) FindCatchup(spaceID string, day time.Time) (*domain.BasecampCatchup, error) {
	var row domain.BasecampCatchup
	err := r.db.Where("space_id = ? AND day = ?", spaceID, day).First(&row).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	return &row, nil
}

// CatchupItemsForOrgDay returns persisted catch-up items for an organization on a given day,
// keyed by recording ID, so personal morning briefs reflect catch-up classifications.
func (r *BasecampCatchupRepository) CatchupItemsForOrgDay(orgIDs []string, day time.Time) (map[int64]domain.BasecampCatchupItem, error) {
	out := map[int64]domain.BasecampCatchupItem{}
	if len(orgIDs) == 0 || day.IsZero() {
		return out, nil
	}
	var rows []domain.BasecampCatchup
	if err := r.db.Where("org_id IN ? AND day = ?", orgIDs, day).Find(&rows).Error; err != nil {
		return nil, err
	}
	for _, row := range rows {
		var items []domain.BasecampCatchupItem
		if err := json.Unmarshal(row.ItemsJSON, &items); err != nil {
			continue
		}
		for _, it := range items {
			if it.RecordingID == 0 {
				continue
			}
			prev, exists := out[it.RecordingID]
			if !exists || (it.Status == domain.CatchupStatusPending && (prev.Status != domain.CatchupStatusPending || it.UrgencyScore > prev.UrgencyScore)) {
				out[it.RecordingID] = it
			}
		}
	}
	return out, nil
}
