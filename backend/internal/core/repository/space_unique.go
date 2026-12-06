package repository

import "gorm.io/gorm"

// EnsureGeneralSpaceIndex: la sala general es una por organización, y lo
// garantiza la base.
//
// Dos admins pulsando «crear» a la vez son dos INSERT en vuelo: comprobar
// antes en Go no sirve de nada, porque entre la comprobación y la escritura
// cabe la otra. Con el índice, la segunda choca y el servicio relee la que
// ganó. Parcial en `kind = 'general'` para que los espacios normales no
// participen.
//
// Sin `deleted_at`: `task_spaces` no tiene esa columna (un espacio se borra de
// verdad, ver DeleteSpace). El predicado `deleted_at IS NULL` que tenía hacía
// fallar el CREATE en cada arranque —«column "deleted_at" does not exist»— y
// el índice no existió nunca (command-and-control-579).
//
// Si ya hay dos salas generales en una organización el índice no se puede
// crear y lo dice: quitar la sobrante es decisión de quien conozca los datos.
func EnsureGeneralSpaceIndex(db *gorm.DB) error {
	return db.Exec(`CREATE UNIQUE INDEX IF NOT EXISTS idx_space_general_per_org
		ON task_spaces (org_id) WHERE kind = 'general'`).Error
}
