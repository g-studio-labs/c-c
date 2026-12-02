package repository

import (
	"errors"
	"fmt"
	"strings"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"gorm.io/gorm"
)

var ErrGoalNotFound = errors.New("goal not found")

// GoalRepository: las metas, su registro y claim-next (command-and-control-606).
type GoalRepository struct {
	db    *gorm.DB
	tasks *TaskRepository
	// piecesHook: sólo para pruebas (ver SetPiecesHook).
	piecesHook func() error
	// pickHook: sólo para pruebas (ver SetPickHook).
	pickHook func()
}

func NewGoalRepository(db *gorm.DB, tasks *TaskRepository) *GoalRepository {
	return &GoalRepository{db: db, tasks: tasks}
}

func (r *GoalRepository) DB() *gorm.DB { return r.db }

// CreateGoal: el número es el siguiente del espacio, con la fila del espacio
// bloqueada para que dos metas creadas a la vez no saquen el mismo.
func (r *GoalRepository) CreateGoal(g *domain.Goal) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		if err := tx.Exec(`SELECT id FROM task_spaces WHERE id = ? FOR UPDATE`, g.SpaceID).Error; err != nil {
			return err
		}
		var maxSeq int
		if err := tx.Raw(`SELECT COALESCE(MAX(seq), 0) FROM goals WHERE space_id = ?`, g.SpaceID).
			Scan(&maxSeq).Error; err != nil {
			return err
		}
		g.Seq = maxSeq + 1
		return tx.Create(g).Error
	})
}

func (r *GoalRepository) FindGoal(id string) (*domain.Goal, error) {
	var g domain.Goal
	err := r.db.Where("id = ?", id).First(&g).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, ErrGoalNotFound
	}
	return &g, err
}

// FindGoalByRef: `cac-g3`, entre las organizaciones de quien pregunta.
func (r *GoalRepository) FindGoalByRef(orgIDs []string, spaceKey string, seq int) (*domain.Goal, error) {
	var g domain.Goal
	err := r.db.Table("goals g").Select("g.*").
		Joins("JOIN task_spaces sp ON sp.id = g.space_id").
		Where("sp.key = ? AND g.seq = ? AND g.org_id IN ?", spaceKey, seq, orgIDs).
		Take(&g).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, ErrGoalNotFound
	}
	return &g, err
}

func (r *GoalRepository) ListGoals(spaceID string) ([]domain.Goal, error) {
	var out []domain.Goal
	err := r.db.Where("space_id = ?", spaceID).Order("seq DESC").Find(&out).Error
	return out, err
}

func (r *GoalRepository) UpdateGoal(id string, fields map[string]any) error {
	if len(fields) == 0 {
		return nil
	}
	return r.db.Model(&domain.Goal{}).Where("id = ?", id).Updates(fields).Error
}

// UpdateGoalLogged: los cambios de la meta y sus líneas del registro (las de
// autoridad), en una transacción: un cambio de techo, alcance, presupuesto o
// dueño no queda sin escribir.
func (r *GoalRepository) UpdateGoalLogged(id string, fields map[string]any, entries []*domain.GoalEntry) error {
	if len(fields) == 0 {
		return nil
	}
	return r.db.Transaction(func(tx *gorm.DB) error {
		if err := tx.Model(&domain.Goal{}).Where("id = ?", id).Updates(fields).Error; err != nil {
			return err
		}
		for _, e := range entries {
			if err := tx.Create(e).Error; err != nil {
				return err
			}
		}
		return nil
	})
}

// PieceRaise: una pieza que sube de autonomía al activar la meta.
type PieceRaise struct {
	ID    string
	Title string
	To    domain.TaskAutonomy
}

// SetGoalStatus: el cambio de estado sólo si sigue en el que se leyó, las
// piezas que suben al activar y las líneas del registro, en una transacción.
// Una pieza sólo sube si sigue manual, abierta, con lo pedido por encima de
// manual y con prueba de aceptación: si entre leer y escribir una persona la
// fijó en manual o alguien le vació la prueba, se queda como la dejó. `entries` se arma con las que
// subieron de verdad. Falso si otro cambió el estado antes.
func (r *GoalRepository) SetGoalStatus(id string, from, to domain.GoalStatus, fields map[string]any,
	raise []PieceRaise, entries func(raised []PieceRaise) []*domain.GoalEntry) (bool, error) {
	changed := false
	err := r.db.Transaction(func(tx *gorm.DB) error {
		if fields == nil {
			fields = map[string]any{}
		}
		fields["status"] = to
		res := tx.Model(&domain.Goal{}).Where("id = ? AND status = ?", id, from).Updates(fields)
		if res.Error != nil || res.RowsAffected == 0 {
			return res.Error
		}
		changed = true
		raised := []PieceRaise{}
		for _, p := range raise {
			up := tx.Exec(`UPDATE items SET autonomy = ?, updated_at = ? WHERE id = ? AND goal_id = ?
				AND autonomy = 'manual' AND autonomy_requested IS NOT NULL AND autonomy_requested <> 'manual'
				AND btrim(acceptance_test) <> '' AND status IN ('pending', 'in_progress') AND deleted_at IS NULL`,
				p.To, time.Now(), p.ID, id)
			if up.Error != nil {
				return up.Error
			}
			if up.RowsAffected > 0 {
				raised = append(raised, p)
			}
		}
		if entries == nil {
			return nil
		}
		for _, e := range entries(raised) {
			if err := tx.Create(e).Error; err != nil {
				return err
			}
		}
		return nil
	})
	return changed, err
}

// SetAcceptanceTest: la prueba de aceptación de una pieza y su línea
// `contract`, en una transacción. Con `onlyUnclaimed`, sólo si nadie la ha
// reclamado nunca, en el mismo UPDATE: un reclamo que entra entre leer y
// escribir gana. Falso si no se escribió.
func (r *GoalRepository) SetAcceptanceTest(itemID, test string, onlyUnclaimed bool, entry *domain.GoalEntry) (bool, error) {
	written := false
	err := r.db.Transaction(func(tx *gorm.DB) error {
		q := tx.Model(&domain.Item{}).Where("id = ?", itemID)
		if onlyUnclaimed {
			q = q.Where("last_claimed_at IS NULL")
			// Una pieza que subió entre leer y escribir no se queda sin prueba.
			if test == "" {
				q = q.Where("autonomy NOT IN ('approve', 'auto')")
			}
		}
		res := q.Updates(map[string]any{"acceptance_test": test, "updated_at": time.Now()})
		if res.Error != nil || res.RowsAffected == 0 {
			return res.Error
		}
		written = true
		return tx.Create(entry).Error
	})
	return written, err
}

// AddEntry: una línea más del registro. Un gasto declarado suma al de la meta
// en la misma transacción.
func (r *GoalRepository) AddEntry(e *domain.GoalEntry) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		if err := tx.Create(e).Error; err != nil {
			return err
		}
		if e.Kind == domain.GoalEntrySpend && e.USD != nil && *e.USD > 0 {
			return tx.Exec(`UPDATE goals SET spent_usd = spent_usd + ?, updated_at = ? WHERE id = ?`,
				*e.USD, time.Now(), e.GoalID).Error
		}
		return nil
	})
}

// NewPieceRow: una pieza por crear, con lo que espera: tareas que ya existen
// (`Blockers`) y otras piezas del mismo lote por su posición (`After`).
type NewPieceRow struct {
	Task     *domain.Task
	SpaceID  string
	Blockers []string
	After    []int
}

// CreatePieces: las piezas de un lote, sus bloqueos y la línea del registro,
// en una sola transacción. Si las piezas se guardaran antes que sus bloqueos,
// en medio una `B after A` estaría pendiente y sin esperar a nadie, y un
// claim-next de otra réplica se la daría a un segundo agente sobre las mismas
// rutas que A. Y un fallo a mitad no deja nada. `entry` se arma con las piezas
// ya numeradas.
func (r *GoalRepository) CreatePieces(rows []NewPieceRow, entry func([]*domain.Task) *domain.GoalEntry) error {
	err := r.db.Transaction(func(tx *gorm.DB) error {
		created := make([]*domain.Task, len(rows))
		for i, p := range rows {
			if err := createTaskIn(tx, p.Task, p.SpaceID); err != nil {
				return err
			}
			created[i] = p.Task
		}
		var blocks []domain.ItemBlock
		for i, p := range rows {
			for _, id := range p.Blockers {
				blocks = append(blocks, domain.ItemBlock{ItemID: created[i].ID, BlockedByID: id})
			}
			for _, a := range p.After {
				blocks = append(blocks, domain.ItemBlock{ItemID: created[i].ID, BlockedByID: created[a].ID})
			}
		}
		if len(blocks) > 0 {
			if err := tx.Create(&blocks).Error; err != nil {
				return err
			}
		}
		if e := entry(created); e != nil {
			if err := tx.Create(e).Error; err != nil {
				return err
			}
		}
		if r.piecesHook != nil {
			return r.piecesHook()
		}
		return nil
	})
	if err != nil {
		return err
	}
	for _, p := range rows {
		syncText(r.db, domain.EntityTask, p.Task.ID)
		syncTaskKeys(r.db, p.Task.ID)
	}
	return nil
}

// SetPiecesHook: sólo para pruebas. Se llama dentro de CreatePieces con todo
// escrito y antes del commit, para mirar qué ve otra conexión en ese momento;
// si devuelve un error, el lote falla ahí, como fallaría a mitad.
func (r *GoalRepository) SetPiecesHook(hook func() error) { r.piecesHook = hook }

func (r *GoalRepository) Entries(goalID string, limit int) ([]domain.GoalEntry, error) {
	var out []domain.GoalEntry
	err := r.db.Where("goal_id = ?", goalID).Order("created_at DESC").Limit(limit).Find(&out).Error
	return out, err
}

// LastVerdicts: el último veredicto de cada pieza de la meta.
func (r *GoalRepository) LastVerdicts(goalID string) (map[string]domain.GoalEntry, error) {
	var rows []domain.GoalEntry
	err := r.db.Raw(`SELECT DISTINCT ON (item_id) * FROM goal_entries
		WHERE goal_id = ? AND kind = ? AND item_id IS NOT NULL
		ORDER BY item_id, created_at DESC`, goalID, domain.GoalEntryVerdict).Scan(&rows).Error
	out := map[string]domain.GoalEntry{}
	for _, e := range rows {
		out[*e.ItemID] = e
	}
	return out, err
}

// SpentByPiece: el gasto declarado de cada pieza de la meta.
func (r *GoalRepository) SpentByPiece(goalID string) (map[string]float64, error) {
	type row struct {
		ItemID string
		USD    float64
	}
	var rows []row
	err := r.db.Raw(`SELECT item_id, COALESCE(SUM(usd), 0) AS usd FROM goal_entries
		WHERE goal_id = ? AND kind = ? AND item_id IS NOT NULL GROUP BY item_id`,
		goalID, domain.GoalEntrySpend).Scan(&rows).Error
	out := map[string]float64{}
	for _, x := range rows {
		out[x.ItemID] = x.USD
	}
	return out, err
}

// Pieces: las piezas de una meta, por su rango.
func (r *GoalRepository) Pieces(goalID string) ([]domain.Item, error) {
	var out []domain.Item
	err := r.db.Where("goal_id = ?", goalID).Order("rank, created_at, id").Find(&out).Error
	return out, err
}

// OpenPieces: las piezas que no están ni hechas ni cerradas.
func (r *GoalRepository) OpenPieces(goalID string) ([]domain.Item, error) {
	var out []domain.Item
	err := r.db.Where("goal_id = ? AND status IN ?", goalID,
		[]domain.ReportStatus{domain.ReportPending, domain.ReportInProgress}).
		Order("rank, created_at, id").Find(&out).Error
	return out, err
}

// BlocksAmong: de cada una de esas tareas, de cuáles depende directamente.
func (r *GoalRepository) BlocksAmong(itemIDs []string) (map[string][]string, error) {
	out := map[string][]string{}
	if len(itemIDs) == 0 {
		return out, nil
	}
	var rows []domain.ItemBlock
	if err := r.db.Where("item_id IN ?", itemIDs).Find(&rows).Error; err != nil {
		return nil, err
	}
	for _, b := range rows {
		out[b.ItemID] = append(out[b.ItemID], b.BlockedByID)
	}
	return out, nil
}

// Progress: piezas por estado de cada meta.
func (r *GoalRepository) Progress(goalIDs []string) (map[string]domain.GoalProgress, error) {
	out := map[string]domain.GoalProgress{}
	if len(goalIDs) == 0 {
		return out, nil
	}
	type row struct {
		GoalID string
		Status domain.ReportStatus
		N      int64
	}
	var rows []row
	if err := r.db.Raw(`SELECT goal_id, status, COUNT(*) AS n FROM items
		WHERE goal_id IN ? AND deleted_at IS NULL GROUP BY goal_id, status`, goalIDs).
		Scan(&rows).Error; err != nil {
		return nil, err
	}
	for _, x := range rows {
		p := out[x.GoalID]
		p.Total += x.N
		switch x.Status.Canonical() {
		case domain.ReportPending:
			p.Pending += x.N
		case domain.ReportInProgress:
			p.InProgress += x.N
		case domain.ReportResolved:
			p.Resolved += x.N
		case domain.ReportClosed:
			p.Closed += x.N
		}
		out[x.GoalID] = p
	}
	return out, nil
}

// ─── claim-next ───────────────────────────────────────────────────────────────

// ClaimScope: dónde se busca: una meta, o todas las activas de un espacio.
// Now: el reloj contra el que vence un reclamo; lo pone el servicio (su reloj
// inyectado), nunca el de Postgres.
type ClaimScope struct {
	GoalID  string
	SpaceID string
	Now     time.Time
}

func (s ClaimScope) args() map[string]any {
	return map[string]any{"goal": s.GoalID, "space": s.SpaceID, "now": s.Now}
}

func (s ClaimScope) where() string {
	if s.GoalID != "" {
		return "g.id = @goal"
	}
	return "g.space_id = @space"
}

// expiredClaimSQL: una pieza en curso cuya sesión dejó vencer el reclamo: el
// agente murió o se fue. Es lo mismo que el UPDATE de la fase 0 trata como
// libre (claimableSQL), con el mismo `<`: un plazo que vence justo ahora
// sigue vivo. Sin esto, la pieza se quedaba en curso para siempre y seguía
// pesando en el tope de su revisor (command-and-control-620). Un reclamo de
// persona, sin sesión, no tiene plazo y no vence.
const expiredClaimSQL = `(i.status = 'in_progress' AND i.claim_session IS NOT NULL AND i.claim_lease_until < @now)`

// availableSQL: la pieza no es de nadie: pendiente, o con el reclamo vencido.
const availableSQL = `(i.status = 'pending' OR ` + expiredClaimSQL + `)`

// freePieceSQL: una pieza viva, sin archivar, de nadie, para un agente y sin
// esperar a nada. `g` es su meta.
const freePieceSQL = `i.deleted_at IS NULL
		AND i.archived_at IS NULL
		AND ` + availableSQL + `
		AND i.autonomy IN ('auto', 'approve')
		AND NOT EXISTS (SELECT 1 FROM item_blocks b JOIN items x ON x.id = b.blocked_by_id
			WHERE b.item_id = i.id AND x.deleted_at IS NULL AND x.status IN ('pending', 'in_progress'))
		AND NOT EXISTS (SELECT 1 FROM requests q WHERE q.task_id = i.id AND q.status = 'open')`

// atCapacitySQL: el revisor de la pieza ya tiene el tope en vuelo de su meta
// (fase 3: PR abiertas más piezas en curso, ver inFlightSQL). Una pieza sin revisor no tiene tope: su cuenta sale cero,
// porque `= NULL` no casa con nada.
var atCapacitySQL = `(` + inFlight("i.reviewer_user_id") + ` >= g.wip_per_reviewer)`

// readyPieceSQL: la siguiente pieza que un agente puede tomar, cada condición
// por algo:
//
//   - de una meta activa (una en borrador o pausada no reparte);
//   - viva y no archivada;
//   - pendiente, o en curso con el reclamo de su sesión vencido (en curso
//     con un reclamo vivo, o de una persona, es de alguien; hecha o cerrada,
//     de nadie);
//   - para un agente (`auto` o `approve`; `manual` es de una persona);
//   - sin esperar a otra tarea abierta (`blockedBy`);
//   - sin un pedido abierto a una persona;
//   - de una meta que no gastó su presupuesto declarado (fase 3);
//   - cuyo revisor no tiene ya su tope en vuelo (fase 3).
//
// Una pieza pendiente no tiene reclamo: salir de en curso lo borra por las dos
// puertas (TestLeavingInProgressDropsTheClaimThroughBothDoors). Una vencida
// sí, y se lee aquí para dejar en el registro de quién era. El reclamo lo
// decide de todos modos el UPDATE de la fase 0, en la misma transacción.
//
// `FOR UPDATE OF i SKIP LOCKED`: dos agentes a la vez se llevan dos piezas
// distintas, sin esperarse; `OF i` bloquea sólo la pieza y no la meta, que si
// no dejaría a todos los demás sin ninguna de sus piezas.
var readyPieceSQL = `SELECT i.id, i.goal_id, i.status, i.claim_session, i.reviewer_user_id, g.wip_per_reviewer FROM items i
	JOIN goals g ON g.id = i.goal_id
	WHERE %SCOPE%
		AND g.status = 'active'
		AND i.id NOT IN @skip
		AND ` + freePieceSQL + `
		AND g.spent_usd < g.budget_usd
		AND NOT ` + atCapacitySQL + `
	ORDER BY i.rank, i.created_at, i.id
	LIMIT 1
	FOR UPDATE OF i SKIP LOCKED`

func scoped(sql string, s ClaimScope) string {
	return strings.ReplaceAll(sql, "%SCOPE%", s.where())
}

// ClaimedPiece: la pieza que se llevó claim-next. From: el estado en que
// estaba (en curso si su reclamo había vencido: no cambia de estado).
type ClaimedPiece struct {
	TaskID string
	GoalID string
	From   domain.ReportStatus
}

// ClaimNext: elige y reclama la siguiente pieza en una sola transacción: el
// SELECT la bloquea y el UPDATE de Claim (fase 0) la pasa a en curso con quien
// pide de responsable. Nil sin error: no había ninguna lista (o la que había la
// estaba tomando otro, o su revisor llegó al tope mientras tanto).
//
// El tope en vuelo se vuelve a contar con la pieza ya elegida y el revisor
// tomado: `FOR UPDATE … SKIP LOCKED` bloquea la pieza, no al revisor, y en
// READ COMMITTED el reclamo de otra réplica que aún no hizo commit no se ve
// en el `NOT atCapacitySQL` de la consulta. Sin esto, N reclamos a la vez del
// mismo revisor llegaban a tope + N − 1 (segunda revisión de la fase 3). El
// candado es de Postgres (`pg_try_advisory_xact_lock`, se suelta al terminar
// la transacción) para que valga entre réplicas, y no se espera: si otro
// reclamo tiene al revisor, esa pieza se salta como si estuviera llena.
// Esperarlo con la pieza bloqueada (`FOR UPDATE`) cruzaba dos reclamos en un
// interbloqueo (tercera revisión). Con el candado tomado, se cuenta con un
// statement nuevo. Una pieza sin revisor no tiene tope ni candado.
//
// Una pieza con el reclamo vencido se reclama desde en curso, y deja en el
// registro de la meta, en la misma transacción, de qué sesión era.
func (r *GoalRepository) ClaimNext(scope ClaimScope, a ClaimAttempt) (*ClaimedPiece, error) {
	var out *ClaimedPiece
	scope.Now = a.Now
	err := r.db.Transaction(func(tx *gorm.DB) error {
		skip := []string{""}
		for {
			var rows []struct {
				ID             string
				GoalID         string
				Status         domain.ReportStatus
				ClaimSession   *string
				ReviewerUserID *string
				WipPerReviewer int64
			}
			args := scope.args()
			args["skip"] = skip
			if err := tx.Raw(scoped(readyPieceSQL, scope), args).Scan(&rows).Error; err != nil {
				return err
			}
			if len(rows) == 0 {
				return nil
			}
			piece := rows[0]
			if r.pickHook != nil {
				r.pickHook()
			}
			if reviewer := piece.ReviewerUserID; reviewer != nil && *reviewer != "" {
				skipIt, err := r.reviewerBusyOrFull(tx, *reviewer, piece.WipPerReviewer, a.Now)
				if err != nil {
					return err
				}
				if skipIt {
					skip = append(skip, piece.ID)
					continue
				}
			}
			a.TaskID, a.From = piece.ID, piece.Status
			won, err := r.tasks.claimIn(tx, a)
			if err != nil || !won {
				return err
			}
			if piece.Status == domain.ReportInProgress {
				if err := reclaimEntry(tx, piece.GoalID, piece.ID, piece.ClaimSession, a); err != nil {
					return err
				}
			}
			out = &ClaimedPiece{TaskID: piece.ID, GoalID: piece.GoalID, From: piece.Status}
			return nil
		}
	})
	return out, err
}

// SetPickHook: sólo para pruebas. Se llama en ClaimNext con la pieza ya
// elegida y antes del candado del revisor: es donde otro reclamo puede hacer
// commit sin que la consulta que eligió lo haya visto.
func (r *GoalRepository) SetPickHook(hook func()) { r.pickHook = hook }

// reviewerBusyOrFull: intenta el candado del revisor (hasta el final de la
// transacción) sin esperar. Ocupado: otro reclamo lo está usando, y esta pieza
// se salta. Tomado: cuenta lo que tiene en vuelo, ya con lo que hayan dejado
// los reclamos anteriores.
func (r *GoalRepository) reviewerBusyOrFull(tx *gorm.DB, reviewer string, wip int64, now time.Time) (bool, error) {
	var locked bool
	if err := tx.Raw(`SELECT pg_try_advisory_xact_lock(hashtext(?))`, "goal-reviewer:"+reviewer).Scan(&locked).Error; err != nil {
		return false, err
	}
	if !locked {
		return true, nil
	}
	var n int64
	if err := tx.Raw(`SELECT `+inFlight("@reviewer"), map[string]any{"reviewer": reviewer, "now": now}).Scan(&n).Error; err != nil {
		return false, err
	}
	return n >= wip, nil
}

// PieceCounts: cómo están las piezas abiertas de las metas activas del
// alcance, para decir por qué no había ninguna.
func (r *GoalRepository) PieceCounts(scope ClaimScope) (domain.PieceCounts, error) {
	var c domain.PieceCounts
	args := scope.args()
	if err := r.db.Raw(scoped(`SELECT COUNT(*) FROM goals g WHERE %SCOPE% AND g.status = 'active'`, scope), args).
		Scan(&c.ActiveGoals).Error; err != nil {
		return c, err
	}
	const waiting = `(EXISTS (SELECT 1 FROM item_blocks b JOIN items x ON x.id = b.blocked_by_id
			WHERE b.item_id = i.id AND x.deleted_at IS NULL AND x.status IN ('pending', 'in_progress'))
		OR EXISTS (SELECT 1 FROM requests q WHERE q.task_id = i.id AND q.status = 'open'))`
	var n domain.PieceCounts
	err := r.db.Raw(scoped(`SELECT
			COUNT(*) FILTER (WHERE `+availableSQL+`) AS pending,
			COUNT(*) FILTER (WHERE i.status = 'in_progress' AND NOT `+expiredClaimSQL+`) AS in_progress,
			COUNT(*) FILTER (WHERE `+availableSQL+` AND `+waiting+`) AS waiting,
			COUNT(*) FILTER (WHERE `+availableSQL+` AND NOT `+waiting+`
				AND i.autonomy NOT IN ('auto', 'approve')) AS manual,
			COUNT(*) FILTER (WHERE `+freePieceSQL+` AND g.spent_usd >= g.budget_usd) AS budget_spent,
			COUNT(*) FILTER (WHERE `+freePieceSQL+` AND g.spent_usd < g.budget_usd AND `+atCapacitySQL+`) AS at_capacity
		FROM items i JOIN goals g ON g.id = i.goal_id
		WHERE %SCOPE% AND g.status = 'active' AND i.deleted_at IS NULL AND i.archived_at IS NULL`, scope), args).
		Scan(&n).Error
	n.ActiveGoals = c.ActiveGoals
	return n, err
}

// reclaimEntry: «reclamo vencido, la toma otra sesión», con la sesión que la
// tenía, a la hora del reloj de quien reclama. El cuerpo es un dato (la sesión
// de antes → la de ahora), como el de un cambio de estado: lo que significa lo
// dice el tipo, y quien pinta lo pone en el idioma de quien lee.
func reclaimEntry(tx *gorm.DB, goalID, itemID string, previous *string, a ClaimAttempt) error {
	prev := ""
	if previous != nil {
		prev = *previous
	}
	via := domain.ViaApp
	if a.Session != "" {
		via = domain.ViaMCP
	}
	e := &domain.GoalEntry{GoalID: goalID, Kind: domain.GoalEntryReclaim, ItemID: &itemID,
		Body:     fmt.Sprintf("%s → %s", prev, a.Session),
		AuthorID: a.UserID, Via: via, Agent: domain.AgentStamp{Role: a.Role, Session: a.Session}}
	e.CreatedAt, e.UpdatedAt = a.Now, a.Now
	return tx.Create(e).Error
}
