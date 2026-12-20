package repository

import (
	"errors"
	"fmt"
	"sort"
	"time"

	"github.com/google/uuid"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"gorm.io/gorm"
	"gorm.io/gorm/clause"
)

// BriefRepository: los briefs de la mañana y los hechos con que se arman
// (command-and-control-601). Sólo lee de lo demás; escribe en `day_briefs` y
// en nada más.
type BriefRepository struct{ db *gorm.DB }

func NewBriefRepository(db *gorm.DB) *BriefRepository { return &BriefRepository{db: db} }

// BriefCandidate: alguien que es miembro de al menos una organización con el
// brief encendido, con su zona y esas organizaciones.
type BriefCandidate struct {
	UserID   string
	Timezone string
	OrgIDs   []string
}

// Candidates: quién recibe brief. Sólo las organizaciones encendidas: lo de
// una apagada no entra, aunque la persona sea de las dos.
func (r *BriefRepository) Candidates() ([]BriefCandidate, error) {
	type row struct{ UserID, Timezone, OrgID string }
	var rows []row
	err := r.db.Raw(`SELECT m.user_id, COALESCE(u.timezone, '') AS timezone, m.org_id
		FROM org_memberships m
		JOIN organizations o ON o.id = m.org_id
		JOIN users u ON u.id = m.user_id
		WHERE o.daily_brief
		ORDER BY m.user_id, m.org_id`).Scan(&rows).Error
	if err != nil {
		return nil, err
	}
	var out []BriefCandidate
	for _, x := range rows {
		if n := len(out); n > 0 && out[n-1].UserID == x.UserID {
			out[n-1].OrgIDs = append(out[n-1].OrgIDs, x.OrgID)
			continue
		}
		out = append(out, BriefCandidate{UserID: x.UserID, Timezone: x.Timezone, OrgIDs: []string{x.OrgID}})
	}
	return out, nil
}

// HasEvent: si el diario de la persona ya tiene un evento con esa clave.
func (r *BriefRepository) HasEvent(userID, key string) (bool, error) {
	var n int64
	err := r.db.Model(&domain.UserEvent{}).Where("user_id = ? AND key = ?", userID, key).Count(&n).Error
	return n > 0, err
}

// Insert guarda el brief si no había otro del mismo día y tipo. Devuelve si lo
// guardó: `false` es que otra réplica llegó antes, y quien pierde no publica.
func (r *BriefRepository) Insert(b *domain.DayBrief) (bool, error) {
	if b.ID == "" {
		b.ID = uuid.NewString()
	}
	res := r.db.Clauses(clause.OnConflict{
		Columns:   []clause.Column{{Name: "user_id"}, {Name: "day"}, {Name: "kind"}},
		DoNothing: true,
	}).Create(b)
	if res.Error != nil {
		return false, res.Error
	}
	return res.RowsAffected == 1, nil
}

// Find: el brief de una persona, día y tipo. Nil si no hay.
func (r *BriefRepository) Find(userID string, day time.Time, kind string) (*domain.DayBrief, error) {
	var b domain.DayBrief
	err := r.db.Where("user_id = ? AND day = ? AND kind = ?", userID, day, kind).First(&b).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	return &b, nil
}

// MarkSeen: la persona vio el brief. Sólo el suyo (la condición va en el
// UPDATE) y sólo la primera vez.
func (r *BriefRepository) MarkSeen(userID string, day time.Time, kind string, at time.Time) (bool, error) {
	res := r.db.Model(&domain.DayBrief{}).
		Where("user_id = ? AND day = ? AND kind = ? AND seen_at IS NULL", userID, day, kind).
		Update("seen_at", at)
	return res.RowsAffected == 1, res.Error
}

// briefTaskRef: cómo se nombra una tarea en SQL, la misma regla que
// TaskService.Detail: el folio del cliente si tiene canal, si no la clave del
// espacio y el número.
const briefTaskRef = `CASE WHEN %[1]s.project_id <> '' THEN COALESCE((SELECT rp.slug FROM report_projects rp WHERE rp.id = %[1]s.project_id) || '-' || %[1]s.seq, '')
	ELSE COALESCE(NULLIF((SELECT s.key FROM task_spaces s WHERE s.id = %[1]s.space_id), '') || '-' || %[1]s.seq, '') END`

func taskRefSQL(alias string) string { return fmt.Sprintf(briefTaskRef, alias) }

// assignedTo: la condición «asignada a esta persona», por la columna o por la
// tabla (las dos formas de asignar).
const assignedTo = `(%[1]s.assignee_user_id = @user OR EXISTS (
	SELECT 1 FROM item_assignees a WHERE a.item_id = %[1]s.id AND a.user_id = @user))`

// Inputs lee los hechos del brief de una persona en esas organizaciones.
func (r *BriefRepository) Inputs(userID string, orgIDs []string) (domain.BriefInputs, error) {
	return r.InputsForDay(userID, orgIDs, time.Time{})
}

// InputsForDay loads a person's brief inputs for a calendar day, filtering and
// ordering Basecamp threads by that day's classified catch-up when available.
func (r *BriefRepository) InputsForDay(userID string, orgIDs []string, day time.Time) (domain.BriefInputs, error) {
	in := domain.BriefInputs{PolicyModes: map[string]string{}}
	if len(orgIDs) == 0 {
		return in, nil
	}
	args := map[string]any{"user": userID, "orgs": orgIDs}

	// Mis tareas abiertas, también las de un cliente y las subtareas: todo lo
	// que lleva mi nombre es mío.
	type taskRow struct {
		ID, OrgID, Ref, Title string
		Status                domain.ReportStatus
		DueAt, HandoffAt      *time.Time
		UpdatedAt             time.Time
	}
	var tasks []taskRow
	if err := r.db.Raw(`SELECT t.id, t.org_id, `+taskRefSQL("t")+` AS ref, t.title, t.status, t.due_at,
			t.handoff_at, t.updated_at
		FROM items t
		WHERE t.org_id IN @orgs AND t.archived_at IS NULL AND t.deleted_at IS NULL
			AND t.status IN ('pending', 'in_progress') AND `+fmt.Sprintf(assignedTo, "t")+`
		ORDER BY t.due_at ASC NULLS LAST, t.updated_at ASC
		LIMIT 500`, args).Scan(&tasks).Error; err != nil {
		return in, err
	}
	ids := make([]string, 0, len(tasks))
	for _, t := range tasks {
		ids = append(ids, t.ID)
	}

	blockers := map[string][]domain.BriefBlocker{}
	if len(ids) > 0 {
		type blockRow struct{ ItemID, ID, Ref, Title, Who string }
		var rows []blockRow
		if err := r.db.Raw(`SELECT b.item_id, x.id, `+taskRefSQL("x")+` AS ref, x.title,
				COALESCE((SELECT `+nombreVisible+` FROM users u WHERE u.id = COALESCE(x.assignee_user_id,
					(SELECT a.user_id FROM item_assignees a WHERE a.item_id = x.id ORDER BY a.primary DESC, a.user_id LIMIT 1))), '') AS who
			FROM item_blocks b
			JOIN items x ON x.id = b.blocked_by_id AND x.deleted_at IS NULL
			WHERE b.item_id IN @ids AND x.status IN ('pending', 'in_progress')
			ORDER BY b.item_id, x.seq`, map[string]any{"ids": ids}).Scan(&rows).Error; err != nil {
			return in, err
		}
		for _, x := range rows {
			blockers[x.ItemID] = append(blockers[x.ItemID], domain.BriefBlocker{TaskID: x.ID, Ref: x.Ref, Title: x.Title, Who: x.Who})
		}
	}
	for _, t := range tasks {
		in.Tasks = append(in.Tasks, domain.BriefTask{ID: t.ID, OrgID: t.OrgID, Ref: t.Ref, Title: t.Title,
			Status: t.Status, DueAt: t.DueAt, HandoffAt: t.HandoffAt, UpdatedAt: t.UpdatedAt, BlockedBy: blockers[t.ID]})
	}

	// Los pedidos abiertos: a mí (lo que espera mi sí) y míos a otros (de
	// quién dependo).
	type reqRow struct {
		Code, OrgID, Summary, TaskRef, Who string
		ActionClass                        *int16
		CreatedAt                          time.Time
	}
	reqs := func(mine bool) ([]domain.BriefRequest, error) {
		col, other := "q.requested_of_id", "q.requested_by_id"
		if !mine {
			col, other = "q.requested_by_id", "q.requested_of_id"
		}
		var rows []reqRow
		err := r.db.Raw(`SELECT q.code, q.org_id, q.summary, q.action_class, q.created_at,
				COALESCE((SELECT `+taskRefSQL("i")+` FROM items i WHERE i.id = q.task_id), '') AS task_ref,
				COALESCE((SELECT `+nombreVisible+` FROM users u WHERE u.id = `+other+`), '') AS who
			FROM requests q
			WHERE `+col+` = @user AND q.org_id IN @orgs AND q.status = 'open'
			ORDER BY q.created_at ASC
			LIMIT 500`, args).Scan(&rows).Error
		out := make([]domain.BriefRequest, 0, len(rows))
		for _, x := range rows {
			out = append(out, domain.BriefRequest{Code: x.Code, OrgID: x.OrgID, Summary: x.Summary, TaskRef: x.TaskRef,
				Class: x.ActionClass, Who: x.Who, CreatedAt: x.CreatedAt})
		}
		return out, err
	}
	var err error
	if in.Requests, err = reqs(true); err != nil {
		return in, err
	}
	if in.Asked, err = reqs(false); err != nil {
		return in, err
	}

	// Los hilos de Basecamp que esperan en mis organizaciones; «míos» si están
	// enlazados a una tarea asignada a mí.
	type threadRow struct {
		RecordingID                           int64
		OrgID, Title, AppURL, ItemID, TaskRef string
		Mine                                  bool
		AwaitingSince                         *time.Time
	}
	var threads []threadRow
	if err := r.db.Raw(`SELECT t.recording_id, t.org_id, t.title, t.app_url, t.awaiting_since,
			COALESCE(i.id, '') AS item_id,
			CASE WHEN i.id IS NULL THEN '' ELSE `+taskRefSQL("i")+` END AS task_ref,
			(i.id IS NOT NULL AND `+fmt.Sprintf(assignedTo, "i")+`) AS mine
		FROM basecamp_threads t
		JOIN basecamp_projects p ON p.org_id = t.org_id AND p.project_id = t.project_id
		LEFT JOIN basecamp_links l ON l.org_id = t.org_id AND l.recording_id = t.recording_id
		LEFT JOIN items i ON i.id = l.item_id AND i.deleted_at IS NULL
		WHERE t.org_id IN @orgs AND t.awaiting_reply AND NOT t.closed
		ORDER BY t.awaiting_since ASC NULLS LAST, t.recording_id ASC
		LIMIT 500`, args).Scan(&threads).Error; err != nil {
		return in, err
	}
	var classified map[int64]domain.BasecampCatchupItem
	if !day.IsZero() && r.db.Migrator().HasTable(&domain.BasecampCatchup{}) {
		if m, err := (&BasecampCatchupRepository{db: r.db}).CatchupItemsForOrgDay(orgIDs, day); err == nil {
			classified = m
		}
	}
	type rankedThread struct {
		thread domain.BriefThread
		score  int
	}
	var ranked []rankedThread
	for _, x := range threads {
		score := 0
		if c, ok := classified[x.RecordingID]; ok {
			if c.Status != domain.CatchupStatusPending {
				continue
			}
			score = c.UrgencyScore
		}
		ranked = append(ranked, rankedThread{
			thread: domain.BriefThread{OrgID: x.OrgID, Title: x.Title, URL: domain.SafeBasecampURL(x.AppURL),
				TaskID: x.ItemID, TaskRef: x.TaskRef, Mine: x.Mine, Since: x.AwaitingSince},
			score: score,
		})
	}
	if len(classified) > 0 {
		sort.SliceStable(ranked, func(i, j int) bool {
			return ranked[i].score > ranked[j].score
		})
	}
	for _, r := range ranked {
		in.Threads = append(in.Threads, r.thread)
	}

	// El último run de cada workflow en cada rama de una tarea mía.
	if len(ids) > 0 {
		type runRow struct {
			OrgID, ItemID, TaskRef, RepoFullName, HeadBranch, WorkflowName, HTMLURL, Status, Conclusion string
		}
		var runs []runRow
		if err := r.db.Raw(`SELECT * FROM (
				SELECT DISTINCT ON (w.repo_id, w.head_branch, w.path)
					w.org_id, g.item_id, w.repo_full_name, w.head_branch, w.workflow_name, w.html_url,
					w.status, w.conclusion,
					(SELECT `+taskRefSQL("i")+` FROM items i WHERE i.id = g.item_id) AS task_ref
				FROM workflow_runs w
				JOIN task_git_links g ON g.repo_id = w.repo_id AND g.kind = 'branch' AND g.key = w.head_branch
				WHERE g.item_id IN @ids AND w.org_id IN @orgs
				ORDER BY w.repo_id, w.head_branch, w.path, w.occurred_at DESC, w.run_id DESC, w.run_attempt DESC
			) last ORDER BY repo_full_name, head_branch, workflow_name`,
			map[string]any{"ids": ids, "orgs": orgIDs}).Scan(&runs).Error; err != nil {
			return in, err
		}
		for _, x := range runs {
			in.Runs = append(in.Runs, domain.BriefRun{OrgID: x.OrgID, TaskID: x.ItemID, TaskRef: x.TaskRef, Repo: x.RepoFullName,
				Branch: x.HeadBranch, Workflow: x.WorkflowName, URL: x.HTMLURL, Status: x.Status, Conclusion: x.Conclusion})
		}
	}

	// Las PR abiertas de las piezas de meta que reviso.
	type reviewRow struct{ OrgID, ItemID, TaskRef, Title, HTMLURL string }
	var reviews []reviewRow
	if err := r.db.Raw(`SELECT i.org_id, i.id AS item_id, `+taskRefSQL("i")+` AS task_ref, g.title, g.html_url
		FROM items i
		JOIN task_git_links g ON g.item_id = i.id AND g.kind = 'pr' AND g.state = 'open'
		WHERE i.reviewer_user_id = @user AND i.org_id IN @orgs AND i.deleted_at IS NULL
			AND i.status IN ('pending', 'in_progress')
		ORDER BY g.created_at ASC
		LIMIT 200`, args).Scan(&reviews).Error; err != nil {
		return in, err
	}
	for _, x := range reviews {
		in.Reviews = append(in.Reviews, domain.BriefReview{OrgID: x.OrgID, TaskID: x.ItemID, TaskRef: x.TaskRef, Title: x.Title, URL: x.HTMLURL})
	}

	type modeRow struct{ ID, ActionPolicyMode string }
	var modes []modeRow
	if err := r.db.Raw(`SELECT id, action_policy_mode FROM organizations WHERE id IN @orgs`, args).Scan(&modes).Error; err != nil {
		return in, err
	}
	for _, m := range modes {
		in.PolicyModes[m.ID] = m.ActionPolicyMode
	}
	return in, nil
}

// Timezone: la zona que dijo la persona ("" si ninguna).
func (r *BriefRepository) Timezone(userID string) (string, error) {
	var tz string
	err := r.db.Raw(`SELECT COALESCE(timezone, '') FROM users WHERE id = ?`, userID).Scan(&tz).Error
	return tz, err
}
