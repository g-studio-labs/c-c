package repository

import (
	"strings"
	"time"

	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// Las lecturas de las puertas de una meta (command-and-control-606, fase 3).

func (r *TaskRepository) PieceVerdict(id string) (domain.PieceVerdict, error) {
	return pieceVerdict(r.db, id)
}

func (r *ReportRepository) PieceVerdict(id string) (domain.PieceVerdict, error) {
	return pieceVerdict(r.db, id)
}

// DiscardEntry: la línea del registro de la meta cuando una persona, en
// persona, cierra una pieza sin veredicto limpio, con su motivo. Se escribe
// dentro de la transacción del cambio de estado (MoveTaskWith, SaveWith): si
// no se puede apuntar, la pieza no queda cerrada sin registro.
func DiscardEntry(goalID, itemID, authorID, reason string) func(*gorm.DB) error {
	return func(tx *gorm.DB) error {
		return tx.Create(&domain.GoalEntry{GoalID: goalID, Kind: domain.GoalEntryDiscard,
			Body: strings.TrimSpace(reason), ItemID: &itemID, AuthorID: authorID, Via: domain.ViaApp}).Error
	}
}

// pieceVerdict: si la tarea es pieza de una meta, quién la reclamó la última
// vez y su último veredicto. Una sola función para las dos puertas.
func pieceVerdict(db *gorm.DB, id string) (domain.PieceVerdict, error) {
	var row struct {
		GoalID           *string
		LastClaimUserID  *string
		LastClaimSession *string
		LastClaimedAt    *time.Time
	}
	if err := db.Raw(`SELECT goal_id, last_claim_user_id, last_claim_session, last_claimed_at
		FROM items WHERE id = ?`, id).Scan(&row).Error; err != nil {
		return domain.PieceVerdict{}, err
	}
	out := domain.PieceVerdict{IsPiece: row.GoalID != nil && *row.GoalID != "", ClaimedAt: row.LastClaimedAt}
	if !out.IsPiece {
		return out, nil
	}
	out.GoalID = *row.GoalID
	if row.LastClaimUserID != nil {
		out.ClaimUserID = *row.LastClaimUserID
	}
	if row.LastClaimSession != nil {
		out.ClaimSession = *row.LastClaimSession
	}
	var v []struct {
		Verdict      string
		AuthorID     string
		AgentSession string
		CreatedAt    time.Time
	}
	if err := db.Raw(`SELECT verdict, author_id, agent_session, created_at FROM goal_entries
		WHERE item_id = ? AND goal_id = ? AND kind = ?
		ORDER BY created_at DESC, id DESC LIMIT 1`, id, *row.GoalID, domain.GoalEntryVerdict).
		Scan(&v).Error; err != nil {
		return out, err
	}
	if len(v) == 1 {
		out.Verdict = &domain.VerdictFacts{Value: v[0].Verdict, AuthorID: v[0].AuthorID,
			Session: v[0].AgentSession, At: v[0].CreatedAt}
	}
	return out, nil
}

// inFlightSQL: lo que un revisor tiene en vuelo en piezas de metas activas:
// sus PR abiertas (o en borrador: también están en vuelo) más sus piezas en
// curso que todavía no tienen una. Una pieza con su PR cuenta una vez, por la
// PR; una PR que nombra dos piezas, también una (decisión del orquestador en
// la 606: sin las piezas en curso, un agente que aún no abrió su PR no pesa).
// Una pieza cuyo reclamo de sesión venció no cuenta: su agente ya no está, y
// claim-next se la ofrece a otro (command-and-control-620). Su PR, si la abrió,
// sí: sigue abierta para el revisor.
const inFlightSQL = `((SELECT COUNT(DISTINCT (l.repo_id, l.key)) FROM task_git_links l
		JOIN items rp ON rp.id = l.item_id AND rp.deleted_at IS NULL
		JOIN goals rg ON rg.id = rp.goal_id AND rg.status = 'active'
		WHERE l.kind = 'pr' AND l.state IN ('open', 'draft')
			AND rp.reviewer_user_id = %REVIEWER%)
	+ (SELECT COUNT(*) FROM items rp
		JOIN goals rg ON rg.id = rp.goal_id AND rg.status = 'active'
		WHERE rp.deleted_at IS NULL AND rp.status = 'in_progress'
			AND rp.reviewer_user_id = %REVIEWER%
			AND (rp.claim_session IS NULL OR rp.claim_lease_until >= @now)
			AND NOT EXISTS (SELECT 1 FROM task_git_links l WHERE l.item_id = rp.id
				AND l.kind = 'pr' AND l.state IN ('open', 'draft'))))`

func inFlight(reviewer string) string {
	return strings.ReplaceAll(inFlightSQL, "%REVIEWER%", reviewer)
}

// ReviewerLoads: lo que tiene en vuelo cada revisor que tiene alguna pieza libre para un
// agente detenida por el tope, en el alcance.
func (r *GoalRepository) ReviewerLoads(scope ClaimScope) ([]domain.ReviewerLoad, error) {
	var rows []domain.ReviewerLoad
	err := r.db.Raw(scoped(`SELECT i.reviewer_user_id AS user_id, `+inFlight("i.reviewer_user_id")+` AS open,
			MIN(g.wip_per_reviewer) AS cap
		FROM items i JOIN goals g ON g.id = i.goal_id
		WHERE %SCOPE% AND g.status = 'active' AND `+freePieceSQL+` AND g.spent_usd < g.budget_usd AND `+atCapacitySQL+`
		GROUP BY i.reviewer_user_id ORDER BY i.reviewer_user_id`, scope),
		scope.args()).Scan(&rows).Error
	return rows, err
}

// SpentGoals: las metas del alcance que gastaron su presupuesto y tienen
// alguna pieza libre para un agente.
func (r *GoalRepository) SpentGoals(scope ClaimScope) ([]domain.GoalSpend, error) {
	var rows []domain.GoalSpend
	err := r.db.Raw(scoped(`SELECT g.id AS goal_id, g.budget_usd, g.spent_usd FROM goals g
		WHERE %SCOPE% AND g.status = 'active' AND g.spent_usd >= g.budget_usd
			AND EXISTS (SELECT 1 FROM items i WHERE i.goal_id = g.id AND `+freePieceSQL+`)
		ORDER BY g.id`, scope),
		scope.args()).Scan(&rows).Error
	return rows, err
}

// MarkBudgetNotified: la primera vez que claim-next encuentra la meta sin
// presupuesto. Devuelve si fue ésta: así el dueño recibe un aviso y no uno por
// cada agente que pregunta.
func (r *GoalRepository) MarkBudgetNotified(goalID string, now time.Time) (bool, error) {
	res := r.db.Exec(`UPDATE goals SET budget_notified_at = ?
		WHERE id = ? AND budget_notified_at IS NULL AND spent_usd >= budget_usd`, now, goalID)
	return res.RowsAffected == 1, res.Error
}

// MemberByGitHubLogin: el miembro de la organización con ese login de GitHub.
// Falso si no es de nadie o lo dicen dos: un login ambiguo no acusa a nadie.
func (r *GitHubRepository) MemberByGitHubLogin(orgID, login string) (string, bool, error) {
	var ids []string
	err := r.db.Raw(`SELECT u.id FROM users u JOIN org_memberships m ON m.user_id = u.id
		WHERE m.org_id = ? AND u.github_login = ? ORDER BY u.id LIMIT 2`,
		orgID, strings.ToLower(strings.TrimSpace(login))).Scan(&ids).Error
	if err != nil || len(ids) != 1 {
		return "", false, err
	}
	return ids[0], true, nil
}

// MarkMergedByLauncher marca las piezas de una vez y devuelve las que marcó
// esta llamada, que son las que entran en el pedido: con dos entregas a la
// vez, cada fila la gana una sola. Un UPDATE por pieza, con el pedido tras
// cada uno, dejaba uno por pieza y repetido con dos réplicas.
func (r *GitHubRepository) MarkMergedByLauncher(itemIDs []string) ([]string, error) {
	if len(itemIDs) == 0 {
		return nil, nil
	}
	if r.markHook != nil {
		r.markHook()
	}
	var marked []string
	err := r.db.Raw(`UPDATE items SET merged_by_launcher = true
		WHERE id IN ? AND goal_id IS NOT NULL AND NOT merged_by_launcher RETURNING id`, itemIDs).Scan(&marked).Error
	return marked, err
}

// SetMarkHook: sólo para pruebas; se llama justo antes de marcar.
func (r *GitHubRepository) SetMarkHook(hook func()) { r.markHook = hook }

// GoalOwner: la persona dueña de la meta.
func (r *TaskRepository) GoalOwner(goalID string) (string, error) {
	var owner string
	err := r.db.Raw(`SELECT owner_user_id FROM goals WHERE id = ?`, goalID).Scan(&owner).Error
	return owner, err
}

// UserLocale: en qué idioma lee cac esa persona; vacío si no lo eligió.
func (r *TaskRepository) UserLocale(userID string) string {
	var locale string
	r.db.Raw(`SELECT locale FROM users WHERE id = ?`, userID).Scan(&locale)
	return locale
}
