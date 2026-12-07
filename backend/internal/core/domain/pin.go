package domain

import (
	"errors"
	"strings"
	"time"
)

// Lo fijado en un espacio y lo que se está trabajando ahora
// (command-and-control-670).
//
// El panel «En vivo» del resumen enseña, sin abrir cada tarea, cómo va el
// trabajo: las páginas de avance de cada frente, las listas y metas que se
// siguen, y quién tiene reclamada qué tarea en este momento. Un pin es sólo
// el puntero: lo que se pinta (título, última edición, tareas por estado) se
// lee al pedir la lista, así que nunca se queda viejo.

// PinKind: qué se fija.
type PinKind string

const (
	PinDocPage PinKind = "doc_page"
	PinTask    PinKind = "task"
	PinList    PinKind = "list"
	PinGoal    PinKind = "goal"
)

var PinKinds = []PinKind{PinDocPage, PinTask, PinList, PinGoal}

func (k PinKind) IsValid() bool {
	for _, known := range PinKinds {
		if k == known {
			return true
		}
	}
	return false
}

var (
	ErrPinKind     = errors.New("pin-kind")
	ErrPinTarget   = errors.New("pin-target-not-found")
	ErrPinNotFound = errors.New("pin-not-found")
)

// Pin: algo fijado en un espacio. Lo mismo dos veces en el mismo espacio es
// un solo pin (índice único), y volver a fijarlo no cambia quién lo fijó.
type Pin struct {
	BaseModel
	OrgID      string  `gorm:"type:varchar(36);index;not null" json:"orgId"`
	SpaceID    string  `gorm:"type:varchar(36);not null;uniqueIndex:idx_pins_space_target,priority:1" json:"spaceId"`
	Kind       PinKind `gorm:"type:varchar(12);not null;uniqueIndex:idx_pins_space_target,priority:2" json:"kind"`
	TargetID   string  `gorm:"type:varchar(36);not null;uniqueIndex:idx_pins_space_target,priority:3" json:"targetId"`
	PinnedByID string  `gorm:"type:varchar(36)" json:"pinnedById"`
}

func (Pin) TableName() string { return "pins" }

// PinRequest: POST /api/v1/pins.
type PinRequest struct {
	SpaceID  string  `json:"spaceId" validate:"required"`
	Kind     PinKind `json:"kind" validate:"required"`
	TargetID string  `json:"targetId" validate:"required"`
}

// PinCounts: las tareas de una lista o meta por estado. Sólo las de arriba:
// una subtarea es una línea de checklist, no trabajo que seguir.
type PinCounts struct {
	Open       int `json:"open"`
	InProgress int `json:"inProgress"`
	Done       int `json:"done"`
}

// PinView: un pin con lo que se pinta de él.
type PinView struct {
	ID        string    `json:"id"`
	SpaceID   string    `json:"spaceId"`
	SpaceName string    `json:"spaceName"`
	Kind      PinKind   `json:"kind"`
	TargetID  string    `json:"targetId"`
	PinnedBy  string    `json:"pinnedBy"`
	PinnedAt  time.Time `json:"pinnedAt"`
	Title     string    `json:"title"`
	// Página: dónde vive (para abrirla), su última edición y su primera sección.
	DocKind   string     `json:"docKind,omitempty"`
	DocOwner  string     `json:"docOwner,omitempty"`
	UpdatedAt *time.Time `json:"updatedAt,omitempty"`
	UpdatedBy string     `json:"updatedBy,omitempty"`
	Excerpt   string     `json:"excerpt,omitempty"`
	// Tarea: su referencia y estado. Lista y meta: sus tareas por estado.
	Ref    string     `json:"ref,omitempty"`
	Status string     `json:"status,omitempty"`
	Counts *PinCounts `json:"counts,omitempty"`
	// El último «dónde quedó»: el de la tarea, o el más nuevo de las tareas
	// de la lista o la meta (y de cuál es).
	Handoff     string     `json:"handoff,omitempty"`
	HandoffAt   *time.Time `json:"handoffAt,omitempty"`
	HandoffBy   string     `json:"handoffBy,omitempty"`
	HandoffTask string     `json:"handoffTask,omitempty"`
}

// WorkingNow: una tarea reclamada por una sesión con el plazo vivo.
type WorkingNow struct {
	TaskID     string     `json:"taskId"`
	Ref        string     `json:"ref"`
	Title      string     `json:"title"`
	SpaceName  string     `json:"spaceName"`
	UserName   string     `json:"userName"`
	Role       string     `json:"role,omitempty"`
	Session    string     `json:"session,omitempty"`
	ClaimedAt  *time.Time `json:"claimedAt,omitempty"`
	LeaseUntil *time.Time `json:"leaseUntil,omitempty"`
	Handoff    string     `json:"handoff,omitempty"`
	HandoffAt  *time.Time `json:"handoffAt,omitempty"`
}

// PinExcerptMax: cuánto se enseña de la primera sección de una página.
const PinExcerptMax = 280

// PinExcerpt: la primera sección de una página en una línea —su título y lo
// que tiene debajo—, o, sin títulos, el principio del texto.
func PinExcerpt(body string) string {
	var out string
	if sections := SplitSections(body); len(sections) > 0 {
		first := sections[0]
		out = strings.TrimSpace(first.Heading + " · " + first.OwnText)
		out = strings.TrimSuffix(out, " ·")
	} else {
		out = strings.Join(strings.Fields(body), " ")
	}
	if runes := []rune(out); len(runes) > PinExcerptMax {
		out = strings.TrimSpace(string(runes[:PinExcerptMax-1])) + "…"
	}
	return out
}
