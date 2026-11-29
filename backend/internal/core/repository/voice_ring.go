package repository

import (
	"time"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

// RingRepository: los timbres abiertos (ver domain.OpenRing).
type RingRepository struct{ db *gorm.DB }

func NewRingRepository(db *gorm.DB) *RingRepository { return &RingRepository{db: db} }

// Ring apunta que caller llama a callee a esta sala. Volver a llamar renueva
// el plazo. De paso barre lo caducado de todas las salas: un timbre que nadie
// contestó ni colgó (se rindió solo, o la réplica murió a mitad) no tiene otro
// momento en que salir.
func (r *RingRepository) Ring(room, callee, caller string, now, until time.Time) error {
	if err := r.db.Where("expires_at <= ?", now).Delete(&domain.OpenRing{}).Error; err != nil {
		return err
	}
	return r.db.Clauses(clause.OnConflict{
		Columns:   []clause.Column{{Name: "room"}, {Name: "callee_id"}, {Name: "caller_id"}},
		DoUpdates: clause.AssignmentColumns([]string{"expires_at"}),
	}).Create(&domain.OpenRing{Room: room, CalleeID: callee, CallerID: caller, ExpiresAt: until}).Error
}

// HangUp cierra el timbre entre estas dos personas, en los dos sentidos:
// colgar y rechazar van por la misma ruta y no dicen quién de los dos llamaba.
func (r *RingRepository) HangUp(room, a, b string) error {
	return r.db.Where("room = ? AND ((callee_id = ? AND caller_id = ?) OR (callee_id = ? AND caller_id = ?))",
		room, a, b, b, a).Delete(&domain.OpenRing{}).Error
}

// Answered: callee entró a la sala. Cierra lo suyo ahí y devuelve quién la
// esperaba todavía (lo caducado no). Borrar y leer es una sola sentencia, así
// que dos réplicas que contesten a la vez no avisan dos veces.
func (r *RingRepository) Answered(room, callee string, now time.Time) ([]string, error) {
	var closed []domain.OpenRing
	if err := r.db.Clauses(clause.Returning{}).
		Where("room = ? AND callee_id = ?", room, callee).Delete(&closed).Error; err != nil {
		return nil, err
	}
	// De paso, lo caducado de la sala: un timbre que nadie contestó ni colgó.
	r.db.Where("room = ? AND expires_at <= ?", room, now).Delete(&domain.OpenRing{})
	var callers []string
	for _, ring := range closed {
		if now.Before(ring.ExpiresAt) {
			callers = append(callers, ring.CallerID)
		}
	}
	return callers, nil
}
