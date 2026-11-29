package domain

import (
	"errors"
	"time"
)

// La carga de hilos de Basecamp desde una fecha y el barrido de Docs & Files
// (command-and-control-581).
//
// «Por contestar» sólo conocía lo que llegó por webhook desde que se enlazó
// cada proyecto, y los documentos subidos no llegan nunca por webhook. La
// carga lee de la API los mensajes, comentarios, documentos y ficheros desde
// una fecha y se los aplica a sus hilos como si hubieran llegado por webhook;
// el barrido hace lo mismo, cada poco, con los documentos y ficheros nuevos.
//
// Volver a correrla no duplica: un hilo es uno por organización y recording
// (la clave de BasecampThread), y aplicarle algo que ya tiene, o algo más
// viejo que lo último, no lo cambia (BasecampThread.Apply).

// BasecampBackfillTypes: lo que lee la carga. Un comentario habla de su hilo
// (el to-do, el mensaje, el documento); lo demás es el hilo.
var BasecampBackfillTypes = []string{"Message", "Comment", "Document", "Upload"}

// BasecampSweepTypes: lo que lee el barrido, lo que no llega por webhook.
var BasecampSweepTypes = []string{"Document", "Upload"}

// BasecampBackfillMaxAge: lo más atrás que se puede pedir. Cada día son más
// páginas que leer a cuatro por segundo.
const BasecampBackfillMaxAge = 120 * 24 * time.Hour

var (
	ErrBasecampBackfillSince   = errors.New("basecamp-backfill-bad-since")
	ErrBasecampBackfillRunning = errors.New("basecamp-backfill-running")
)

// Los estados de una carga.
const (
	BasecampBackfillRunning = "running"
	BasecampBackfillDone    = "done"
	BasecampBackfillFailed  = "failed"
)

// BasecampBackfillRequest: `POST …/basecamp/backfill`. Sin `apply` es un
// ensayo: lee lo mismo y cuenta lo que cambiaría, sin escribir nada.
type BasecampBackfillRequest struct {
	Since string `json:"since" validate:"required,max=40"`
	Apply bool   `json:"apply"`
}

// BasecampBackfillRun: una carga, la que está en marcha o cómo acabó. La
// lectura de Basecamp tarda más de lo que espera una petición, así que se
// lanza y se pregunta.
type BasecampBackfillRun struct {
	BaseModel
	OrgID       string     `gorm:"type:varchar(36);not null;index" json:"orgId"`
	StartedByID string     `gorm:"type:varchar(36)" json:"startedById"`
	Since       time.Time  `gorm:"not null" json:"since"`
	Apply       bool       `gorm:"not null;default:false" json:"apply"`
	Status      string     `gorm:"type:varchar(20);not null" json:"status"`
	Error       string     `gorm:"type:text" json:"error,omitempty"`
	FinishedAt  *time.Time `json:"finishedAt,omitempty"`
	ReportJSON  string     `gorm:"column:report;type:text" json:"-"`
	// Report: ReportJSON leído, para la respuesta.
	Report *BasecampBackfillReport `gorm:"-" json:"report,omitempty"`
}

func (BasecampBackfillRun) TableName() string { return "basecamp_backfill_runs" }

// BasecampBackfillReport: lo que leyó una carga y lo que cambió (o, en
// ensayo, lo que cambiaría).
type BasecampBackfillReport struct {
	Since time.Time `json:"since"`
	Apply bool      `json:"apply"`
	// Projects: los proyectos enlazados que se leyeron.
	Projects int `json:"projects"`
	// Read: lo leído de cada tipo, desde Since.
	Read map[string]int `json:"read"`
	// Threads: los hilos distintos que tocó; NewThreads, los que cac aún no
	// tenía.
	Threads    int `json:"threads"`
	NewThreads int `json:"newThreads"`
	// AwaitingBefore y AwaitingAfter: los hilos por contestar de la org antes
	// y después; NowAwaiting, los que pasan a estarlo.
	AwaitingBefore int `json:"awaitingBefore"`
	AwaitingAfter  int `json:"awaitingAfter"`
	NowAwaiting    int `json:"nowAwaiting"`
	// Closed: los hilos que esperarían, pero cuyo to-do está completado,
	// archivado o en la papelera, y por eso no cuentan.
	Closed int `json:"closed"`
	// Awaiting: los hilos que tocó y quedan (o quedarían) esperando, del que
	// más lleva al que menos: para comparar la carga con otro recuento.
	Awaiting []BasecampBackfillThread `json:"awaiting"`
	// Requests: las llamadas a Basecamp.
	Requests int                     `json:"requests"`
	Errors   []BasecampBackfillError `json:"errors"`
}

// BasecampBackfillThread: un hilo de BasecampBackfillReport.Awaiting, con
// quién habló último y de qué lado está (BasecampPersonSide; `team` sin
// `matched` es alguien del equipo sin casar).
type BasecampBackfillThread struct {
	ProjectID     int64      `json:"projectId"`
	ProjectName   string     `json:"projectName"`
	RecordingID   int64      `json:"recordingId"`
	Type          string     `json:"type"`
	Title         string     `json:"title"`
	AppURL        string     `json:"appUrl"`
	AwaitingSince *time.Time `json:"awaitingSince"`
	LastName      string     `json:"lastName"`
	LastAt        *time.Time `json:"lastAt"`
	External      bool       `json:"external"`
	Team          bool       `json:"team"`
	Matched       bool       `json:"matched"`
}

// BasecampBackfillError: un proyecto o un tipo que Basecamp no dejó leer. Lo
// demás se carga igual.
type BasecampBackfillError struct {
	ProjectID int64  `json:"projectId"`
	Type      string `json:"type"`
	Error     string `json:"error"`
}

// BasecampRecordingItem: un recording de la lista de la API
// (`/projects/recordings.json`).
type BasecampRecordingItem struct {
	ID          int64               `json:"id"`
	Type        string              `json:"type"`
	CreatedAt   time.Time           `json:"created_at"`
	Title       string              `json:"title"`
	AppURL      string              `json:"app_url"`
	Content     string              `json:"content"`
	Description string              `json:"description"`
	Parent      *BasecampRecordRef  `json:"parent"`
	Bucket      BasecampBucket      `json:"bucket"`
	Creator     *BasecampPersonWire `json:"creator"`
}

// Thread: el hilo del que habla, y si es uno. Un comentario sin padre no
// habla de nada que se pueda contestar.
func (r BasecampRecordingItem) Thread() (id int64, title, appURL, typ string, ok bool) {
	if r.Type == "Comment" {
		if r.Parent == nil || r.Parent.ID == 0 {
			return 0, "", "", "", false
		}
		return r.Parent.ID, r.Parent.Title, r.Parent.AppURL, r.Parent.Type, true
	}
	return r.ID, r.Title, r.AppURL, r.Type, r.ID != 0
}

// Text: lo que dice. Un fichero subido lo dice en su descripción.
func (r BasecampRecordingItem) Text() string {
	if r.Content != "" {
		return r.Content
	}
	return r.Description
}
