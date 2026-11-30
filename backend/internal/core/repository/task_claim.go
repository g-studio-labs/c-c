package repository

import (
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"gorm.io/gorm"
)

// ClaimAttempt: un reclamo, con lo que quien reclama leyó de la tarea.
type ClaimAttempt struct {
	TaskID  string
	UserID  string
	Session string // vacía: reclama la persona, sin plazo
	Role    string
	// From: el estado que leyó quien reclama. El UPDATE sólo toca la fila si
	// sigue en él, y es lo que hace que dos reclamos a la vez de una tarea
	// pendiente no ganen los dos: el segundo espera el candado de la fila y
	// Postgres vuelve a evaluar su WHERE sobre la fila ya en curso.
	From domain.ReportStatus
	// Rank: el sitio en la columna de en curso, si cambia de estado.
	Rank  string
	Now   time.Time
	Lease time.Duration
}

// claimableSQL: puede reclamarla quien pide, sólo con columnas de la fila (y los
// responsables que había antes de reclamar nadie, para las tareas viejas).
//
//  1. Un reclamo de sesión vivo es de esa sesión: otra sesión, aunque sea de la
//     misma persona, no pasa. La persona sin sesión (la app) sí, como antes.
//  2. Si no, la regla de siempre por personas: pasa quien ya la tiene, quien es
//     responsable, o cualquiera si nadie la tiene. Un reclamo de sesión vencido
//     no es de nadie.
//
// Lo que decide la carrera es `claim_user_id` en la propia fila: la subconsulta
// de responsables la lee con la foto de antes de esperar el candado y no vería
// al que acaba de ganar.
const claimableSQL = `(
	status <> 'in_progress'
	OR (
		NOT (claim_session IS NOT NULL AND claim_lease_until >= @now
			AND NOT (claim_user_id = @user AND (@session = '' OR claim_session = @session)))
		AND (
			(claim_session IS NOT NULL AND claim_lease_until < @now)
			OR claim_user_id = @user
			OR EXISTS (SELECT 1 FROM item_assignees a WHERE a.item_id = items.id AND a.user_id = @user)
			OR (claim_user_id IS NULL AND NOT EXISTS (SELECT 1 FROM item_assignees a WHERE a.item_id = items.id))
		)
	)
)`

// keepSQL: la persona sin sesión que pasa por encima de un reclamo vivo de una
// sesión suya no se lo quita: lo deja como estaba.
const keepSQL = `(@session = '' AND claim_session IS NOT NULL AND claim_lease_until >= @now)`

// sameHolderSQL: quien reclama ya era quien la tenía (para no reiniciar
// claimed_at al volver a reclamar lo suyo).
const sameHolderSQL = `(claim_user_id = @user AND claim_session IS NOT DISTINCT FROM NULLIF(@session, ''))`

// Claim: un solo UPDATE … WHERE … RETURNING que reclama y pasa a en curso, y en
// la misma transacción pone a quien reclama de responsable. Devuelve si ganó; si
// no, la fila ya no estaba en `From` o es de otro (lo distingue quien llama,
// releyendo).
func (r *TaskRepository) Claim(a ClaimAttempt) (bool, error) {
	won := false
	err := r.db.Transaction(func(tx *gorm.DB) error {
		var err error
		won, err = r.claimIn(tx, a)
		return err
	})
	return won && err == nil, err
}

// claimIn: el reclamo dentro de una transacción ajena, la de Claim o la de
// claim-next (GoalRepository.ClaimNext), que ya tiene la fila bloqueada.
func (r *TaskRepository) claimIn(tx *gorm.DB, a ClaimAttempt) (bool, error) {
	var lease *time.Time
	if a.Session != "" {
		l := a.Now.Add(a.Lease)
		lease = &l
	}
	args := map[string]any{
		"id": a.TaskID, "user": a.UserID, "session": a.Session, "role": a.Role,
		"from": string(a.From), "rank": a.Rank, "now": a.Now, "lease": lease,
	}
	var ids []string
	if err := tx.Raw(`UPDATE items SET
				status = 'in_progress',
				rank = COALESCE(CAST(NULLIF(@rank, '') AS numeric), rank),
				claim_user_id     = CASE WHEN `+keepSQL+` THEN claim_user_id     ELSE @user END,
				claim_session     = CASE WHEN `+keepSQL+` THEN claim_session     ELSE NULLIF(@session, '') END,
				claim_role        = CASE WHEN `+keepSQL+` THEN claim_role        ELSE NULLIF(@role, '') END,
				claim_lease_until = CASE WHEN `+keepSQL+` THEN claim_lease_until ELSE CAST(@lease AS timestamptz) END,
				claimed_at        = CASE WHEN `+keepSQL+` OR `+sameHolderSQL+` THEN COALESCE(claimed_at, @now) ELSE @now END,
				updated_at = @now
			WHERE id = @id AND deleted_at IS NULL AND status = @from AND `+claimableSQL+`
			RETURNING id`, args).Scan(&ids).Error; err != nil {
		return false, err
	}
	if len(ids) == 0 {
		return false, nil
	}
	// Quién la reclamó, aparte del reclamo vivo: éste se borra al salir de en
	// curso y el veredicto limpio se mide contra él después (fase 3).
	if err := tx.Exec(`UPDATE items SET last_claim_user_id = claim_user_id,
			last_claim_session = claim_session, last_claimed_at = claimed_at WHERE id = ?`, a.TaskID).Error; err != nil {
		return false, err
	}
	if r.claimHook != nil {
		r.claimHook(a.TaskID)
	}
	if err := addAssignee(tx, a.TaskID, a.UserID); err != nil {
		return false, err
	}
	return true, nil
}

// ReleaseClaim: soltar la tarea quien la tiene. Quita el reclamo y a quien
// suelta de responsable, en una transacción; el cambio de estado lo hace el
// servicio. Devuelve si la soltó: no suelta un reclamo vivo quien no lo tiene
// (otra persona u otra sesión).
func (r *TaskRepository) ReleaseClaim(taskID, userID, session string, now time.Time) (bool, error) {
	released := false
	err := r.db.Transaction(func(tx *gorm.DB) error {
		args := map[string]any{"id": taskID, "user": userID, "session": session, "now": now}
		var ids []string
		if err := tx.Raw(`UPDATE items SET
				claim_user_id = NULL, claim_session = NULL, claim_role = NULL,
				claimed_at = NULL, claim_lease_until = NULL
			WHERE id = @id AND deleted_at IS NULL
				AND NOT (status = 'in_progress' AND claim_user_id IS NOT NULL
					AND (claim_session IS NULL OR claim_lease_until >= @now)
					AND NOT (claim_user_id = @user AND (@session = '' OR claim_session IS NULL OR claim_session = @session)))
			RETURNING id`, args).Scan(&ids).Error; err != nil {
			return err
		}
		if len(ids) == 0 {
			return nil
		}
		released = true
		return tx.Where("item_id = ? AND user_id = ?", taskID, userID).Delete(&domain.ItemAssignee{}).Error
	})
	return released && err == nil, err
}

// RenewClaim: la sesión que escribe en la tarea que tiene alarga su plazo. La
// sesión es declarada, así que también tiene que ser la misma persona: otra que
// diga el mismo id no alarga un reclamo ajeno.
func (r *TaskRepository) RenewClaim(taskID, userID, session string, until time.Time) error {
	return r.db.Exec(`UPDATE items SET claim_lease_until = ?
		WHERE id = ? AND status = 'in_progress' AND claim_session = ? AND claim_user_id = ?`,
		until, taskID, session, userID).Error
}

// SetClaimHook: sólo para pruebas. El gancho se llama dentro de Claim, después
// del UPDATE que ganó y antes del commit: con la fila bloqueada, que es donde
// una prueba retiene al primero mientras el segundo espera su candado.
func (r *TaskRepository) SetClaimHook(hook func(taskID string)) { r.claimHook = hook }

// addAssignee: responsable sin duplicar. Un INSERT condicional en vez de contar
// y luego insertar, que es la carrera que dejaba dos filas iguales; el índice
// único (EnsureAssigneeUniqueIndex) es lo que la cierra del todo.
func addAssignee(db *gorm.DB, taskID, userID string) error {
	return db.Exec(`INSERT INTO item_assignees (item_id, user_id, "primary")
		SELECT ?, ?, NOT EXISTS (SELECT 1 FROM item_assignees WHERE item_id = ?)
		WHERE NOT EXISTS (SELECT 1 FROM item_assignees WHERE item_id = ? AND user_id = ?)
		ON CONFLICT DO NOTHING`, taskID, userID, taskID, taskID, userID).Error
}

// EnsureAssigneeUniqueIndex: una persona es responsable de una tarea una vez.
//
// SQL a mano y no una etiqueta de GORM a propósito: AutoMigrate revienta si no
// puede crear un índice, y sobre una base con filas repetidas eso es un
// arranque en bucle. Aquí falla, quien llama lo dice en el log y el servicio
// sigue; el siguiente arranque lo crea cuando se hayan quitado los repetidos
// (el script está en command-and-control-606).
func EnsureAssigneeUniqueIndex(db *gorm.DB) error {
	return db.Exec(`CREATE UNIQUE INDEX IF NOT EXISTS idx_item_assignees_item_user
		ON item_assignees (item_id, user_id)`).Error
}
