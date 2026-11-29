package repository

import (
	"encoding/json"
	"errors"
	"time"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// Los hilos de Basecamp y lo que hace falta para el evento completo
// (command-and-control-558, D). Ver domain/basecamp_event.go.

// ApplyToThread pone al día el hilo con un evento y lo devuelve como quedó.
//
// La fila se bloquea mientras se decide: dos entregas casi juntas del mismo
// hilo (el cliente comenta y alguien del equipo contesta en el mismo segundo)
// no se pisan, y el orden lo pone la hora de Basecamp, no cuál llegó antes.
func (r *BasecampRepository) ApplyToThread(w domain.BasecampThreadWrite) (*domain.BasecampThread, error) {
	var out domain.BasecampThread
	err := r.db.Transaction(func(tx *gorm.DB) error {
		seed := &domain.BasecampThread{OrgID: w.OrgID, RecordingID: w.RecordingID, ProjectID: w.ProjectID}
		if err := tx.Clauses(clause.OnConflict{
			Columns:   []clause.Column{{Name: "org_id"}, {Name: "recording_id"}},
			DoNothing: true,
		}).Create(seed).Error; err != nil {
			return err
		}
		if err := tx.Clauses(clause.Locking{Strength: "UPDATE"}).
			First(&out, "org_id = ? AND recording_id = ?", w.OrgID, w.RecordingID).Error; err != nil {
			return err
		}
		out.Apply(w)
		out.UpdatedAt = time.Now().UTC()
		return tx.Save(&out).Error
	})
	if err != nil {
		return nil, err
	}
	return &out, nil
}

// Awaiting: los hilos por contestar de los proyectos enlazados de la org, del
// que más lleva esperando al que menos.
func (r *BasecampRepository) Awaiting(orgID string) ([]domain.BasecampAwaiting, error) {
	type row struct {
		domain.BasecampThread
		ProjectName string
		SpaceID     string
		ItemID      string
		ItemSeq     int
		ItemProject string
		SpaceKey    string
		ProjectSlug string
		// La persona de lo último de fuera, como está hoy.
		PersonClient  bool
		PersonCompany int64
	}
	var rows []row
	err := r.db.Raw(`SELECT t.*, p.name AS project_name, p.space_id AS space_id,
			COALESCE(i.id, '') AS item_id, COALESCE(i.seq, 0) AS item_seq,
			COALESCE(i.project_id, '') AS item_project, COALESCE(s.key, '') AS space_key,
			COALESCE(bp.client, false) AS person_client, COALESCE(bp.company_id, 0) AS person_company
		FROM basecamp_threads t
		JOIN basecamp_projects p ON p.org_id = t.org_id AND p.project_id = t.project_id
		LEFT JOIN basecamp_links l ON l.org_id = t.org_id AND l.recording_id = t.recording_id
		LEFT JOIN items i ON i.id = l.item_id AND i.deleted_at IS NULL
		LEFT JOIN task_spaces s ON s.id = i.space_id
		LEFT JOIN basecamp_people bp ON bp.org_id = t.org_id AND bp.person_id = t.last_external_person_id
			AND t.last_external_person_id <> 0
		WHERE t.org_id = ? AND t.awaiting_reply AND NOT t.closed
		ORDER BY t.awaiting_since ASC NULLS LAST, t.recording_id ASC`, orgID).Scan(&rows).Error
	if err != nil {
		return nil, err
	}
	teams, err := r.TeamCompanies(orgID)
	if err != nil {
		return nil, err
	}
	out := make([]domain.BasecampAwaiting, 0, len(rows))
	for _, x := range rows {
		last := x.LastExternalOut()
		last.External, last.Team = domain.BasecampPersonSide(last.Client || x.PersonClient, last.Matched, x.PersonCompany, teams)
		a := domain.BasecampAwaiting{ProjectID: x.ProjectID, ProjectName: x.ProjectName, SpaceID: x.SpaceID,
			RecordingID: x.RecordingID, Type: x.Type, Title: x.Title, AppURL: domain.SafeBasecampURL(x.AppURL),
			AwaitingSince: x.AwaitingSince, TaskID: x.ItemID,
			LastExternal: last, LastClient: x.LastClientOut()}
		if x.ItemID != "" {
			a.TaskRef = r.taskRef(x.ItemProject, x.SpaceKey, x.ItemSeq)
		}
		out = append(out, a)
	}
	return out, nil
}

// TeamCompanies: las empresas de Basecamp del equipo, las de la gente casada
// con un miembro de hoy que no es cliente (domain.BasecampPersonSide).
func (r *BasecampRepository) TeamCompanies(orgID string) (map[int64]bool, error) {
	var ids []int64
	err := r.db.Raw(`SELECT DISTINCT p.company_id FROM basecamp_people p
		JOIN org_memberships m ON m.org_id = p.org_id AND m.user_id = p.user_id
		WHERE p.org_id = ? AND p.company_id <> 0 AND NOT p.client`, orgID).Scan(&ids).Error
	out := make(map[int64]bool, len(ids))
	for _, id := range ids {
		out[id] = true
	}
	return out, err
}

// Threads: los hilos de la org que ya existen de entre esos recordings.
func (r *BasecampRepository) Threads(orgID string, recordingIDs []int64) (map[int64]domain.BasecampThread, error) {
	out := map[int64]domain.BasecampThread{}
	for start := 0; start < len(recordingIDs); start += 1000 {
		end := min(start+1000, len(recordingIDs))
		var rows []domain.BasecampThread
		if err := r.db.Where("org_id = ? AND recording_id IN ?", orgID, recordingIDs[start:end]).Find(&rows).Error; err != nil {
			return nil, err
		}
		for _, t := range rows {
			out[t.RecordingID] = t
		}
	}
	return out, nil
}

// CountAwaiting: cuántos hilos por contestar tiene la org (el estado).
func (r *BasecampRepository) CountAwaiting(orgID string) int64 {
	var n int64
	r.db.Raw(`SELECT COUNT(*) FROM basecamp_threads t
		JOIN basecamp_projects p ON p.org_id = t.org_id AND p.project_id = t.project_id
		WHERE t.org_id = ? AND t.awaiting_reply AND NOT t.closed`, orgID).Scan(&n)
	return n
}

// taskRef: la misma regla que TaskService.Detail (el folio de un cliente o la
// clave del espacio y el número).
func (r *BasecampRepository) taskRef(projectID, spaceKey string, seq int) string {
	if projectID != "" {
		var slug string
		r.db.Raw(`SELECT slug FROM report_projects WHERE id = ?`, projectID).Scan(&slug)
		if slug == "" {
			return ""
		}
		return domain.Folio(slug, seq)
	}
	return domain.SpaceTaskRef(spaceKey, seq)
}

// TaskRefOf: la referencia de una tarea, para el evento.
func (r *BasecampRepository) TaskRefOf(item *domain.Item) string {
	if item == nil {
		return ""
	}
	var key string
	if item.ProjectID == "" {
		r.db.Raw(`SELECT key FROM task_spaces WHERE id = ?`, item.SpaceID).Scan(&key)
	}
	return r.taskRef(item.ProjectID, key, item.Seq)
}

// MemberIDs: quién es hoy de la org, con cualquier rol. Es a quien le llega
// la actividad de Basecamp: un superadmin que no es miembro no está aquí.
func (r *BasecampRepository) MemberIDs(orgID string) ([]string, error) {
	var ids []string
	err := r.db.Raw(`SELECT user_id FROM org_memberships WHERE org_id = ? ORDER BY user_id`, orgID).Scan(&ids).Error
	return ids, err
}

// OpenRequestCodes: los pedidos abiertos de la tarea.
func (r *BasecampRepository) OpenRequestCodes(itemID string) []string {
	var codes []string
	r.db.Raw(`SELECT code FROM requests WHERE task_id = ? AND status = ? ORDER BY created_at`,
		itemID, domain.RequestOpen).Scan(&codes)
	if codes == nil {
		codes = []string{}
	}
	return codes
}

// ─── Las cargas (command-and-control-581) ────────────────────────────────────

// basecampBackfillStale: una carga «en marcha» de hace más que esto murió con
// su proceso (un despliegue a mitad), y no impide lanzar otra.
const basecampBackfillStale = time.Hour

// StartBackfill apunta una carga en marcha, si no hay otra viva en la org.
// La fila de la org se bloquea mientras se decide: dos réplicas no lanzan dos.
func (r *BasecampRepository) StartBackfill(run *domain.BasecampBackfillRun, now time.Time) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		var conn domain.BasecampConnection
		if err := tx.Clauses(clause.Locking{Strength: "UPDATE"}).First(&conn, "org_id = ?", run.OrgID).Error; err != nil {
			if errors.Is(err, gorm.ErrRecordNotFound) {
				return domain.ErrBasecampNotConnected
			}
			return err
		}
		var n int64
		if err := tx.Model(&domain.BasecampBackfillRun{}).
			Where("org_id = ? AND status = ? AND created_at > ?", run.OrgID, domain.BasecampBackfillRunning, now.Add(-basecampBackfillStale)).
			Count(&n).Error; err != nil {
			return err
		}
		if n > 0 {
			return domain.ErrBasecampBackfillRunning
		}
		run.Status = domain.BasecampBackfillRunning
		run.CreatedAt, run.UpdatedAt = now, now
		return tx.Create(run).Error
	})
}

// FinishBackfill apunta cómo acabó una carga.
func (r *BasecampRepository) FinishBackfill(id string, report *domain.BasecampBackfillReport, failure error, now time.Time) error {
	up := map[string]any{"status": domain.BasecampBackfillDone, "finished_at": now, "updated_at": now}
	if report != nil {
		raw, err := json.Marshal(report)
		if err != nil {
			return err
		}
		up["report"] = string(raw)
	}
	if failure != nil {
		up["status"], up["error"] = domain.BasecampBackfillFailed, failure.Error()
	}
	return r.db.Model(&domain.BasecampBackfillRun{}).Where("id = ?", id).Updates(up).Error
}

// BackfillRuns: las últimas cargas de la org, la más nueva primero.
func (r *BasecampRepository) BackfillRuns(orgID string, limit int) ([]domain.BasecampBackfillRun, error) {
	out := []domain.BasecampBackfillRun{}
	if err := r.db.Where("org_id = ?", orgID).Order("created_at DESC").Limit(limit).Find(&out).Error; err != nil {
		return nil, err
	}
	for i := range out {
		readReport(&out[i])
	}
	return out, nil
}

// BackfillRun: una carga de la org.
func (r *BasecampRepository) BackfillRun(orgID, id string) (*domain.BasecampBackfillRun, error) {
	var run domain.BasecampBackfillRun
	if err := r.db.First(&run, "org_id = ? AND id = ?", orgID, id).Error; err != nil {
		return nil, err
	}
	readReport(&run)
	return &run, nil
}

func readReport(run *domain.BasecampBackfillRun) {
	if run.ReportJSON == "" {
		return
	}
	var rep domain.BasecampBackfillReport
	if json.Unmarshal([]byte(run.ReportJSON), &rep) == nil {
		run.Report = &rep
	}
}
