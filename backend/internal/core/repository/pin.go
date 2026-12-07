package repository

import (
	"errors"
	"time"

	"github.com/google/uuid"
	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// PinRepository: lo fijado en cada espacio y lo que se trabaja ahora
// (ver domain/pin.go, command-and-control-670).
type PinRepository struct{ db *gorm.DB }

func NewPinRepository(db *gorm.DB) *PinRepository { return &PinRepository{db: db} }

// TargetInOrg: lo que se quiere fijar existe y es de esa organización. Una
// tarea, una lista o una meta, además, del mismo espacio: fijar en un espacio
// lo de otro dejaría el pin colgando donde nadie lo busca.
func (r *PinRepository) TargetInOrg(orgID, spaceID string, kind domain.PinKind, targetID string) bool {
	var n int64
	switch kind {
	case domain.PinDocPage:
		r.db.Table("doc_pages").Where("id = ? AND org_id = ? AND deleted_at IS NULL", targetID, orgID).Count(&n)
	case domain.PinTask:
		r.db.Table("items").Where("id = ? AND org_id = ? AND space_id = ? AND deleted_at IS NULL", targetID, orgID, spaceID).Count(&n)
	case domain.PinList:
		r.db.Table("task_lists").Where("id = ? AND space_id = ?", targetID, spaceID).Count(&n)
	case domain.PinGoal:
		r.db.Table("goals").Where("id = ? AND org_id = ? AND space_id = ?", targetID, orgID, spaceID).Count(&n)
	}
	return n > 0
}

// Pin: lo fija, o devuelve el que ya estaba. Idempotente: dos que fijan a la
// vez lo mismo dejan una fila.
func (r *PinRepository) Pin(orgID string, req domain.PinRequest, userID string) (*domain.Pin, error) {
	p := domain.Pin{BaseModel: domain.BaseModel{ID: uuid.NewString()}, OrgID: orgID, SpaceID: req.SpaceID,
		Kind: req.Kind, TargetID: req.TargetID, PinnedByID: userID}
	if err := r.db.Clauses(clause.OnConflict{DoNothing: true}).Create(&p).Error; err != nil {
		return nil, err
	}
	var out domain.Pin
	err := r.db.Where("space_id = ? AND kind = ? AND target_id = ?", req.SpaceID, req.Kind, req.TargetID).First(&out).Error
	return &out, err
}

func (r *PinRepository) Find(id string) (*domain.Pin, error) {
	var p domain.Pin
	if err := r.db.First(&p, "id = ?", id).Error; err != nil {
		if errors.Is(err, gorm.ErrRecordNotFound) {
			return nil, domain.ErrPinNotFound
		}
		return nil, err
	}
	return &p, nil
}

func (r *PinRepository) Unpin(id string) error {
	return r.db.Delete(&domain.Pin{}, "id = ?", id).Error
}

// PinnedPage: si esa página está fijada en algún espacio de la organización.
// Es lo que decide si guardarla avisa al panel.
func (r *PinRepository) PinnedPage(orgID, pageID string) bool {
	var n int64
	r.db.Model(&domain.Pin{}).Where("org_id = ? AND kind = ? AND target_id = ?", orgID, domain.PinDocPage, pageID).Count(&n)
	return n > 0
}

// List: lo fijado en los espacios de la organización, lo más nuevo primero,
// con lo que se pinta de cada cosa. Lo que ya no existe (una página en la
// papelera, una tarea borrada) no sale: el pin se queda por si vuelve.
func (r *PinRepository) List(orgID string) ([]domain.PinView, error) {
	var pins []struct {
		domain.Pin
		SpaceName string
		PinnedBy  string
	}
	if err := r.db.Raw(`SELECT p.*, COALESCE(s.name, '') AS space_name,
			COALESCE((SELECT `+nombreVisible+` FROM users u WHERE u.id = p.pinned_by_id), '') AS pinned_by
		FROM pins p LEFT JOIN task_spaces s ON s.id = p.space_id
		WHERE p.org_id = ? ORDER BY p.created_at DESC, p.id`, orgID).Scan(&pins).Error; err != nil {
		return nil, err
	}
	out := []domain.PinView{}
	for _, p := range pins {
		v := domain.PinView{ID: p.ID, SpaceID: p.SpaceID, SpaceName: p.SpaceName, Kind: p.Kind, TargetID: p.TargetID,
			PinnedBy: p.PinnedBy, PinnedAt: p.CreatedAt}
		var ok bool
		switch p.Kind {
		case domain.PinDocPage:
			ok = r.fillPage(&v, orgID)
		case domain.PinTask:
			ok = r.fillTask(&v, orgID)
		case domain.PinList:
			ok = r.fillGroup(&v, "SELECT name FROM task_lists WHERE id = ?", "list_id = ?")
		case domain.PinGoal:
			ok = r.fillGroup(&v, "SELECT title FROM goals WHERE id = ?", "goal_id = ?")
		}
		if ok {
			out = append(out, v)
		}
	}
	return out, nil
}

func (r *PinRepository) fillPage(v *domain.PinView, orgID string) bool {
	var row struct {
		Title     string
		Body      string
		UpdatedAt time.Time
		UpdatedBy string
		OwnerKind string
		OwnerID   string
	}
	r.db.Raw(`SELECT p.title, p.body, p.updated_at, d.owner_kind, d.owner_id,
			COALESCE((SELECT `+nombreVisible+` FROM users u WHERE u.id = p.updated_by), '') AS updated_by
		FROM doc_pages p JOIN docs d ON d.id = p.doc_id
		WHERE p.id = ? AND p.org_id = ? AND p.deleted_at IS NULL`, v.TargetID, orgID).Scan(&row)
	if row.OwnerID == "" {
		return false
	}
	v.Title, v.DocKind, v.DocOwner, v.UpdatedBy = row.Title, row.OwnerKind, row.OwnerID, row.UpdatedBy
	at := row.UpdatedAt
	v.UpdatedAt = &at
	v.Excerpt = domain.PinExcerpt(row.Body)
	return true
}

// taskRow: lo que se lee de una tarea para pintarla, con lo que hace falta
// para su referencia (el folio de un cliente o la clave del espacio).
type taskRow struct {
	ID          string
	Title       string
	Seq         int
	Status      string
	ProjectSlug string
	SpaceKey    string
	SpaceName   string
	Handoff     string
	HandoffAt   *time.Time
	HandoffBy   string
}

const taskRowSelect = `SELECT i.id, i.title, i.seq, i.status, i.handoff, i.handoff_at,
		COALESCE(rp.slug, '') AS project_slug, COALESCE(s.key, '') AS space_key, COALESCE(s.name, '') AS space_name,
		COALESCE((SELECT ` + nombreVisible + ` FROM users u WHERE u.id = i.handoff_by_id), '') AS handoff_by
	FROM items i
	LEFT JOIN task_spaces s ON s.id = i.space_id
	LEFT JOIN report_projects rp ON rp.id = NULLIF(i.project_id, '')`

func (t taskRow) ref() string {
	if t.ProjectSlug != "" {
		return domain.Folio(t.ProjectSlug, t.Seq)
	}
	return domain.SpaceTaskRef(t.SpaceKey, t.Seq)
}

func (r *PinRepository) fillTask(v *domain.PinView, orgID string) bool {
	var row taskRow
	r.db.Raw(taskRowSelect+` WHERE i.id = ? AND i.org_id = ? AND i.deleted_at IS NULL`, v.TargetID, orgID).Scan(&row)
	if row.ID == "" {
		return false
	}
	v.Title, v.Ref, v.Status = row.Title, row.ref(), row.Status
	v.Handoff, v.HandoffAt, v.HandoffBy = row.Handoff, row.HandoffAt, row.HandoffBy
	return true
}

// fillGroup: una lista o una meta, con sus tareas por estado y el handoff más
// nuevo de entre ellas.
func (r *PinRepository) fillGroup(v *domain.PinView, titleSQL, itemsWhere string) bool {
	var title []string
	r.db.Raw(titleSQL, v.TargetID).Scan(&title)
	if len(title) == 0 {
		return false
	}
	v.Title = title[0]
	var counts []struct {
		Status string
		N      int
	}
	r.db.Raw(`SELECT status, COUNT(*) AS n FROM items
		WHERE `+itemsWhere+` AND deleted_at IS NULL AND archived_at IS NULL AND parent_id IS NULL
		GROUP BY status`, v.TargetID).Scan(&counts)
	c := domain.PinCounts{}
	for _, row := range counts {
		switch domain.ReportStatus(row.Status) {
		case domain.ReportInProgress:
			c.InProgress += row.N
		case domain.ReportResolved, domain.ReportClosed:
			c.Done += row.N
		default:
			c.Open += row.N
		}
	}
	v.Counts = &c
	var last taskRow
	r.db.Raw(taskRowSelect+` WHERE i.`+itemsWhere+` AND i.deleted_at IS NULL AND i.handoff_at IS NOT NULL
		ORDER BY i.handoff_at DESC LIMIT 1`, v.TargetID).Scan(&last)
	if last.ID != "" {
		v.Handoff, v.HandoffAt, v.HandoffBy, v.HandoffTask = last.Handoff, last.HandoffAt, last.HandoffBy, last.ref()
	}
	return true
}

// WorkingNow: las tareas de la organización reclamadas por una sesión con el
// plazo vivo, la más reciente primero. Un reclamo sin sesión (una persona
// desde la app) no caduca y no dice que alguien esté trabajando ahora mismo.
func (r *PinRepository) WorkingNow(orgID string, now time.Time) ([]domain.WorkingNow, error) {
	var rows []struct {
		ID              string
		Title           string
		Seq             int
		ProjectSlug     string
		SpaceKey        string
		SpaceName       string
		Handoff         string
		HandoffAt       *time.Time
		UserName        string
		ClaimRole       *string
		ClaimSession    *string
		ClaimedAt       *time.Time
		ClaimLeaseUntil *time.Time
	}
	err := r.db.Raw(`SELECT i.id, i.title, i.seq, i.status, i.handoff, i.handoff_at,
			COALESCE(rp.slug, '') AS project_slug, COALESCE(s.key, '') AS space_key, COALESCE(s.name, '') AS space_name,
			COALESCE((SELECT `+nombreVisible+` FROM users u WHERE u.id = i.claim_user_id), '') AS user_name,
			i.claim_role, i.claim_session, i.claimed_at, i.claim_lease_until
		FROM items i
		LEFT JOIN task_spaces s ON s.id = i.space_id
		LEFT JOIN report_projects rp ON rp.id = NULLIF(i.project_id, '')
		WHERE i.org_id = ? AND i.deleted_at IS NULL AND i.status = 'in_progress'
			AND i.claim_session IS NOT NULL AND i.claim_lease_until >= ?
		ORDER BY i.claimed_at DESC, i.id`, orgID, now).Scan(&rows).Error
	if err != nil {
		return nil, err
	}
	out := make([]domain.WorkingNow, 0, len(rows))
	for _, row := range rows {
		ref := taskRow{ProjectSlug: row.ProjectSlug, SpaceKey: row.SpaceKey, Seq: row.Seq}.ref()
		w := domain.WorkingNow{TaskID: row.ID, Ref: ref, Title: row.Title, SpaceName: row.SpaceName,
			UserName: row.UserName, ClaimedAt: row.ClaimedAt, LeaseUntil: row.ClaimLeaseUntil,
			Handoff: row.Handoff, HandoffAt: row.HandoffAt}
		if row.ClaimRole != nil {
			w.Role = *row.ClaimRole
		}
		if row.ClaimSession != nil {
			w.Session = *row.ClaimSession
		}
		out = append(out, w)
	}
	return out, nil
}
