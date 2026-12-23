package repository

import (
	"errors"
	"time"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// ErrPCNotFound: no existe o no es de quien pregunta; no se distingue.
var ErrPCNotFound = errors.New("pc-not-found")

// HashPCSecret: el acceso de la PC, la llave de una sesión y el código del QR
// se guardan como hash, cada uno con su prefijo para que no sirva de otro.
func HashPCSecret(kind, plain string) []byte { return desktopHash("linked-pc-"+kind+":", plain) }

type LinkedPCRepository struct{ db *gorm.DB }

func NewLinkedPCRepository(db *gorm.DB) *LinkedPCRepository { return &LinkedPCRepository{db: db} }

// Locked corre `fn` con la fila de la PC bloqueada: todo lo que reparte pasa
// por aquí, así que dos peticiones a la vez no dan un mensaje a dos sesiones.
func (r *LinkedPCRepository) Locked(pcID string, fn func(*LinkedPCRepository, *domain.LinkedPC) error) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		var pc domain.LinkedPC
		err := tx.Clauses(clause.Locking{Strength: "UPDATE"}).First(&pc, "id = ? AND revoked_at IS NULL", pcID).Error
		if errors.Is(err, gorm.ErrRecordNotFound) {
			return ErrPCNotFound
		}
		if err != nil {
			return err
		}
		return fn(&LinkedPCRepository{db: tx}, &pc)
	})
}

func (r *LinkedPCRepository) Save(row any) error   { return r.db.Save(row).Error }
func (r *LinkedPCRepository) Create(row any) error { return r.db.Create(row).Error }

func first[T any](q *gorm.DB) (*T, error) {
	var row T
	err := q.First(&row).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, ErrPCNotFound
	}
	if err != nil {
		return nil, err
	}
	return &row, nil
}

// Owned: la PC viva de esa persona.
func (r *LinkedPCRepository) Owned(pcID, userID string) (*domain.LinkedPC, error) {
	return first[domain.LinkedPC](r.db.Where("id = ? AND user_id = ? AND revoked_at IS NULL", pcID, userID))
}

// ByName: también la desconectada, para que volver a conectar siga su conversación.
func (r *LinkedPCRepository) ByName(userID, name string) (*domain.LinkedPC, error) {
	return first[domain.LinkedPC](r.db.Where("user_id = ? AND name = ?", userID, name).Order("created_at desc"))
}

func (r *LinkedPCRepository) ByToken(token string) (*domain.LinkedPC, error) {
	return first[domain.LinkedPC](r.db.Where("token_hash = ? AND revoked_at IS NULL", HashPCSecret("token", token)))
}

func (r *LinkedPCRepository) ListByUser(userID string) ([]domain.LinkedPC, error) {
	var out []domain.LinkedPC
	err := r.db.Where("user_id = ? AND revoked_at IS NULL", userID).Order("name").Find(&out).Error
	return out, err
}

func (r *LinkedPCRepository) Session(pcID, sessionID string) (*domain.PCSession, error) {
	return first[domain.PCSession](r.db.Where("pc_id = ? AND session_id = ?", pcID, sessionID))
}

func (r *LinkedPCRepository) LiveSessions(pcID string, since time.Time) ([]domain.PCSession, error) {
	var out []domain.PCSession
	err := r.db.Where("pc_id = ? AND last_seen_at > ?", pcID, since).Order("created_at, session_id").Find(&out).Error
	return out, err
}

func (r *LinkedPCRepository) TouchSession(pcID, sessionID string, now time.Time) error {
	return r.db.Model(&domain.PCSession{}).Where("pc_id = ? AND session_id = ?", pcID, sessionID).
		Update("last_seen_at", now).Error
}

// DropSessions borra una sesión, o todas si `sessionID` va vacío.
func (r *LinkedPCRepository) DropSessions(pcID, sessionID string) error {
	q := r.db.Where("pc_id = ?", pcID)
	if sessionID != "" {
		q = q.Where("session_id = ?", sessionID)
	}
	return q.Delete(&domain.PCSession{}).Error
}

// PruneSessions: las que llevan un día sin preguntar.
func (r *LinkedPCRepository) PruneSessions(now time.Time) error {
	return r.db.Where("last_seen_at < ?", now.Add(-24*time.Hour)).Delete(&domain.PCSession{}).Error
}

// Unanswered: lo que la persona escribió y sigue sin respuesta, en orden.
func (r *LinkedPCRepository) Unanswered(pcID string) ([]domain.PCMessage, error) {
	var out []domain.PCMessage
	err := r.db.Where("pc_id = ? AND from_pc = ? AND answered_at IS NULL", pcID, false).
		Order("created_at, id").Find(&out).Error
	return out, err
}

func (r *LinkedPCRepository) Message(pcID, id string) (*domain.PCMessage, error) {
	return first[domain.PCMessage](r.db.Where("pc_id = ? AND id = ?", pcID, id))
}

// Messages: los últimos `limit`, del más viejo al más nuevo.
func (r *LinkedPCRepository) Messages(pcID string, limit int) ([]domain.PCMessage, error) {
	var out []domain.PCMessage
	err := r.db.Where("pc_id = ?", pcID).Order("created_at desc, id desc").Limit(limit).Find(&out).Error
	for i, j := 0, len(out)-1; i < j; i, j = i+1, j-1 {
		out[i], out[j] = out[j], out[i]
	}
	return out, err
}

func (r *LinkedPCRepository) Link(pcID, linkID string) (*domain.PCLink, error) {
	return first[domain.PCLink](r.db.Where("pc_id = ? AND id = ?", pcID, linkID))
}

// LinkLocked: decidir sobre un QR o quitar un teléfono, con su fila bloqueada
// para que no se cruce con el canje.
func (r *LinkedPCRepository) LinkLocked(pcID, linkID string, fn func(*LinkedPCRepository, *domain.PCLink) error) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		link, err := first[domain.PCLink](tx.Clauses(clause.Locking{Strength: "UPDATE"}).Where("pc_id = ? AND id = ?", pcID, linkID))
		if err != nil {
			return err
		}
		return fn(&LinkedPCRepository{db: tx}, link)
	})
}

// Disconnect corta una PC con todo lo que colgaba de ella.
func (r *LinkedPCRepository) Disconnect(pcID string, now time.Time) error {
	return r.db.Transaction(func(tx *gorm.DB) error { return disconnectPCs(tx, now, "id = ?", pcID) })
}

// disconnectPCs: el acceso de la máquina, sus sesiones, sus QR pendientes y los
// teléfonos que entraron con ellos. La fila de la PC primero, que es la que
// bloquea el reparto; luego las de los QR, esperando a un canje a medias para
// cerrar también la sesión que saque.
func disconnectPCs(tx *gorm.DB, now time.Time, where string, args ...any) error {
	var ids []string
	if err := tx.Model(&domain.LinkedPC{}).Where(where, args...).Pluck("id", &ids).Error; err != nil || len(ids) == 0 {
		return err
	}
	if err := tx.Model(&domain.LinkedPC{}).Where("id IN ? AND revoked_at IS NULL", ids).Update("revoked_at", now).Error; err != nil {
		return err
	}
	var links []domain.PCLink
	if err := tx.Clauses(clause.Locking{Strength: "UPDATE"}).Where("pc_id IN ? AND revoked_at IS NULL", ids).
		Order("id").Find(&links).Error; err != nil {
		return err
	}
	for _, l := range links {
		if err := (&LinkedPCRepository{db: tx}).RevokeFamily(l.RefreshID, now); err != nil {
			return err
		}
	}
	if err := tx.Model(&domain.PCLink{}).Where("pc_id IN ? AND revoked_at IS NULL", ids).Update("revoked_at", now).Error; err != nil {
		return err
	}
	return tx.Where("pc_id IN ?", ids).Delete(&domain.PCSession{}).Error
}

// LinkByCode bloquea la fila: reclamar y canjear son de un solo uso.
func (r *LinkedPCRepository) LinkByCode(code string, fn func(*LinkedPCRepository, *domain.PCLink, *domain.LinkedPC) error) error {
	return r.db.Transaction(func(tx *gorm.DB) error {
		var link domain.PCLink
		err := tx.Clauses(clause.Locking{Strength: "UPDATE"}).First(&link, "code_hash = ?", HashPCSecret("link", code)).Error
		if errors.Is(err, gorm.ErrRecordNotFound) {
			return ErrPCNotFound
		}
		if err != nil {
			return err
		}
		inner := &LinkedPCRepository{db: tx}
		pc, err := first[domain.LinkedPC](tx.Where("id = ? AND revoked_at IS NULL", link.PCID))
		if err != nil {
			return err
		}
		return fn(inner, &link, pc)
	})
}

// Phones: los teléfonos que entraron por un QR de esa PC y siguen dentro.
func (r *LinkedPCRepository) Phones(pcID string) ([]domain.PCLink, error) {
	var out []domain.PCLink
	err := r.db.Where("pc_id = ? AND exchanged_at IS NOT NULL AND revoked_at IS NULL", pcID).
		Order("exchanged_at").Find(&out).Error
	return out, err
}

// SaveFamily apunta el refresh de un teléfono en la misma transacción que
// quema su código.
func (r *LinkedPCRepository) SaveFamily(userID string, pair *domain.TokenPair) error {
	return saveRefreshIn(r.db, userID, "", pair)
}

// RevokeFamily cierra la sesión que salió de un QR. Por familia y no por el
// primer refresh: ése se barre al caducar.
func (r *LinkedPCRepository) RevokeFamily(familyID string, now time.Time) error {
	if familyID == "" {
		return nil
	}
	var s domain.RefreshSession
	if err := r.db.Where("family_id = ?", familyID).Limit(1).Find(&s).Error; err != nil || s.ID == "" {
		return err
	}
	return r.db.Transaction(func(tx *gorm.DB) error {
		return revokeFamilies(tx, s.UserID, []string{familyID}, now)
	})
}
