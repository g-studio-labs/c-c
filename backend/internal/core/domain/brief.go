package domain

import (
	"errors"
	"sort"
	"strings"
	"time"
)

// El brief de la mañana (command-and-control-601, fase 1).
//
// Lo arma el servidor, sin IA y siempre igual: con los mismos hechos sale el
// mismo brief. Ningún agente decide qué le enseña a una persona. Se guarda una
// fila por persona, día y tipo (`day_briefs`), y eso hace medible el criterio
// («tres días hábiles seguidos»): se cuenta con una lectura.
//
// Este fichero es puro: recibe los hechos ya leídos y la hora, y no sabe de la
// base. Quién puede ver qué se decide dos veces, al leer los hechos (sólo las
// organizaciones de la persona con el brief encendido) y al servirlo
// (BriefSections.VisibleTo, con las membresías de ese momento).

// Los tipos de fila de day_briefs. `close` es de la fase 4.
const (
	DayBriefKindBrief = "brief"
	DayBriefKindClose = "close"
)

// UserEventBriefReady: el evento del diario cuando un brief se arma. Lleva el
// id y las cuentas, nunca títulos: lo demás se lee con GET /me/brief.
const UserEventBriefReady = "brief:ready"

// Umbrales de la decisión 6f337f59. Se afinan con los tres primeros días.
const (
	// BriefStaleHandoffDays: un handoff está viejo con más de estos días
	// hábiles.
	BriefStaleHandoffDays = 2
	// BriefSectionCap: las líneas que enseña cada apartado. La cuenta dice
	// cuántas hay de verdad.
	BriefSectionCap = 7
	// BriefHour: la hora local desde la que se arma el brief del día.
	BriefHour = 8
	// BriefDefaultTimezone: la zona de quien no ha dicho la suya.
	BriefDefaultTimezone = "America/Mexico_City"
	// briefStoredCap: lo que se guarda de cada apartado. Más que el tope de
	// pantalla porque al leer se vuelve a filtrar por organización y la cuenta
	// tiene que seguir siendo verdad.
	briefStoredCap = 200
)

// DayBrief: una fila por persona, día y tipo. El índice único es lo que hace
// que dos réplicas armando a la vez dejen uno solo (`ON CONFLICT DO NOTHING`).
type DayBrief struct {
	ID     string `gorm:"type:varchar(36);primaryKey" json:"id"`
	UserID string `gorm:"type:varchar(36);not null;uniqueIndex:idx_day_briefs_key,priority:1" json:"-"`
	// Day: el día local de la persona, a medianoche UTC.
	Day  time.Time `gorm:"type:date;not null;uniqueIndex:idx_day_briefs_key,priority:2" json:"-"`
	Kind string    `gorm:"type:varchar(10);not null;uniqueIndex:idx_day_briefs_key,priority:3" json:"kind"`
	// Sections: BriefSections en JSON.
	Sections     []byte     `gorm:"type:jsonb;not null" json:"-"`
	BuiltAt      time.Time  `gorm:"not null" json:"builtAt"`
	SeenAt       *time.Time `json:"seenAt,omitempty"`
	ConfirmedAt  *time.Time `json:"confirmedAt,omitempty"`
	ConfirmedVia string     `gorm:"type:varchar(20)" json:"confirmedVia,omitempty"`
}

func (DayBrief) TableName() string { return "day_briefs" }

// BriefLine: una línea del brief, con lo que hace falta para abrirla. OrgID
// va en cada línea para poder volver a filtrar al leer.
type BriefLine struct {
	OrgID string `json:"orgId"`
	// TaskID y Ref: la tarea (la propia, la que detiene o la del hilo).
	TaskID string `json:"taskId,omitempty"`
	Ref    string `json:"ref,omitempty"`
	// Code y Class: un pedido. Class nil: el pedido es de antes de las clases.
	Code  string `json:"code,omitempty"`
	Class *int16 `json:"class,omitempty"`
	Title string `json:"title"`
	// Link: el pedido, el hilo de Basecamp, la PR o el run del CI.
	Link string `json:"link,omitempty"`
	// Who: de quién depende (lo que me detiene) o quién lo pidió.
	Who string `json:"who,omitempty"`
	// Since: desde cuándo (el handoff, lo que espera el hilo).
	Since *time.Time `json:"since,omitempty"`
	// Due: el día que vence (YYYY-MM-DD) y si ya pasó.
	Due     string `json:"due,omitempty"`
	Overdue bool   `json:"overdue,omitempty"`
}

// BriefSections: los apartados, en el orden en que se leen.
type BriefSections struct {
	// Due: mis tareas vencidas o que vencen hoy.
	Due []BriefLine `json:"due"`
	// StaleHandoff: mis tareas en curso con el handoff viejo.
	StaleHandoff []BriefLine `json:"staleHandoff"`
	// AwaitingMe: los pedidos que esperan mi sí.
	AwaitingMe []BriefLine `json:"awaitingMe"`
	// Blocked: lo que me detiene y de quién depende: las tareas que bloquean
	// las mías y mis pedidos abiertos a otros.
	Blocked []BriefLine `json:"blocked"`
	// BasecampMine: hilos que esperan, enlazados a una tarea mía.
	BasecampMine []BriefLine `json:"basecampMine"`
	// BasecampTeam: los demás hilos que esperan en mis organizaciones.
	BasecampTeam []BriefLine `json:"basecampTeam"`
	// CIRed: el último run de una rama de una tarea mía falló.
	CIRed []BriefLine `json:"ciRed"`
	// Reviews: las PR abiertas de piezas de meta donde soy el revisor.
	Reviews []BriefLine `json:"reviews"`
}

func (s *BriefSections) all() []*[]BriefLine {
	return []*[]BriefLine{&s.Due, &s.StaleHandoff, &s.AwaitingMe, &s.Blocked,
		&s.BasecampMine, &s.BasecampTeam, &s.CIRed, &s.Reviews}
}

// BriefCounts: cuántas líneas tiene cada apartado. Es lo que viaja en el
// evento y en /context: números, sin títulos.
type BriefCounts struct {
	Due          int `json:"due"`
	StaleHandoff int `json:"staleHandoff"`
	AwaitingMe   int `json:"awaitingMe"`
	Blocked      int `json:"blocked"`
	BasecampMine int `json:"basecampMine"`
	BasecampTeam int `json:"basecampTeam"`
	CIRed        int `json:"ciRed"`
	Reviews      int `json:"reviews"`
}

func (s BriefSections) Counts() BriefCounts {
	return BriefCounts{Due: len(s.Due), StaleHandoff: len(s.StaleHandoff), AwaitingMe: len(s.AwaitingMe),
		Blocked: len(s.Blocked), BasecampMine: len(s.BasecampMine), BasecampTeam: len(s.BasecampTeam),
		CIRed: len(s.CIRed), Reviews: len(s.Reviews)}
}

// Total: todas las líneas.
func (c BriefCounts) Total() int {
	return c.Due + c.StaleHandoff + c.AwaitingMe + c.Blocked + c.BasecampMine + c.BasecampTeam + c.CIRed + c.Reviews
}

// VisibleTo: el brief tal como lo puede leer hoy quien es miembro de `orgs`.
// Lo de una organización que dejó entre el armado y la lectura no sale.
func (s BriefSections) VisibleTo(orgs map[string]bool) BriefSections {
	out := s
	for _, sec := range out.all() {
		kept := make([]BriefLine, 0, len(*sec))
		for _, l := range *sec {
			if orgs[l.OrgID] {
				kept = append(kept, l)
			}
		}
		*sec = kept
	}
	return out
}

// Capped: cada apartado recortado a BriefSectionCap, para enseñar.
func (s BriefSections) Capped() BriefSections {
	out := s
	for _, sec := range out.all() {
		if len(*sec) > BriefSectionCap {
			*sec = (*sec)[:BriefSectionCap]
		}
	}
	return out
}

// ── Los hechos que recibe el armador ─────────────────────────────────────────

// BriefTask: una tarea abierta asignada a la persona.
type BriefTask struct {
	ID        string
	OrgID     string
	Ref       string
	Title     string
	Status    ReportStatus
	DueAt     *time.Time
	HandoffAt *time.Time
	UpdatedAt time.Time
	BlockedBy []BriefBlocker
}

// BriefBlocker: una tarea abierta que detiene a otra, y quién la lleva.
type BriefBlocker struct {
	TaskID string
	Ref    string
	Title  string
	Who    string
}

// BriefRequest: un pedido abierto, a la persona o suyo a otro.
type BriefRequest struct {
	Code    string
	OrgID   string
	Summary string
	TaskRef string
	Class   *int16
	// Who: quien lo pidió (a mí) o a quién se lo pedí (míos).
	Who       string
	CreatedAt time.Time
}

// BriefThread: un hilo de Basecamp que espera respuesta.
type BriefThread struct {
	OrgID   string
	Title   string
	URL     string
	TaskID  string
	TaskRef string
	// Mine: el hilo está enlazado a una tarea asignada a la persona.
	Mine  bool
	Since *time.Time
}

// BriefRun: el último run de un workflow en una rama de una tarea mía.
type BriefRun struct {
	OrgID      string
	TaskID     string
	TaskRef    string
	Repo       string
	Branch     string
	Workflow   string
	URL        string
	Status     string
	Conclusion string
}

// BriefReview: una PR abierta de una pieza de meta donde la persona revisa.
type BriefReview struct {
	OrgID   string
	TaskID  string
	TaskRef string
	Title   string
	URL     string
}

// BriefInputs: todo lo que el armador sabe de una persona, ya leído con su
// visibilidad.
type BriefInputs struct {
	Tasks    []BriefTask
	Requests []BriefRequest
	Asked    []BriefRequest
	Threads  []BriefThread
	Runs     []BriefRun
	Reviews  []BriefReview
	// PolicyModes: el modo de autoridad de cada organización (off, shadow,
	// enforce). Sólo en `enforce` se filtran los pedidos por clase.
	PolicyModes map[string]string
}

// ── Las reglas ───────────────────────────────────────────────────────────────

// BriefLocation: la zona de una persona; la de por omisión si no dijo
// ninguna o la que dijo no existe.
func BriefLocation(tz string) *time.Location {
	if tz != "" {
		if loc, err := time.LoadLocation(tz); err == nil {
			return loc
		}
	}
	loc, err := time.LoadLocation(BriefDefaultTimezone)
	if err != nil {
		return time.UTC
	}
	return loc
}

// ErrTimezoneInvalid: la zona no es una zona IANA que exista.
var ErrTimezoneInvalid = errors.New("timezone-invalid")

// NormalizeTimezone: la zona que se guarda. Vacío la borra. «Local» no vale:
// es la zona del servidor, no la de nadie.
func NormalizeTimezone(tz string) (string, error) {
	tz = strings.TrimSpace(tz)
	if tz == "" {
		return "", nil
	}
	if tz == "Local" || len(tz) > 64 {
		return "", ErrTimezoneInvalid
	}
	if _, err := time.LoadLocation(tz); err != nil {
		return "", ErrTimezoneInvalid
	}
	return tz, nil
}

// IsBusinessDay: de lunes a viernes. Los festivos no cuentan todavía.
func IsBusinessDay(d time.Time) bool {
	wd := d.Weekday()
	return wd != time.Saturday && wd != time.Sunday
}

// DayOf: el día de calendario de `t` en `loc`, a medianoche UTC. Es la forma
// en que se guarda `day_briefs.day`.
func DayOf(t time.Time, loc *time.Location) time.Time {
	y, m, d := t.In(loc).Date()
	return time.Date(y, m, d, 0, 0, 0, 0, time.UTC)
}

// DayString: YYYY-MM-DD de un día guardado como medianoche UTC.
func DayString(day time.Time) string { return day.UTC().Format("2006-01-02") }

// BriefDue dice qué día le toca a una persona en `loc` a la hora `now`, y si
// ya le toca: día hábil y las BriefHour o más tarde en su zona.
func BriefDue(now time.Time, loc *time.Location) (time.Time, bool) {
	local := now.In(loc)
	day := DayOf(now, loc)
	return day, IsBusinessDay(day) && local.Hour() >= BriefHour
}

// DueDay: el día de un vencimiento. `dueAt` es una **fecha guardada como
// instante** (medianoche UTC del día que se eligió): su día es el día UTC,
// nunca el de la zona de nadie. Leído en la zona de quien mira, al oeste de
// Greenwich vence un día antes (la trampa del CLAUDE.md).
func DueDay(dueAt time.Time) time.Time {
	y, m, d := dueAt.UTC().Date()
	return time.Date(y, m, d, 0, 0, 0, 0, time.UTC)
}

// BusinessDaysBetween: los días hábiles de (from, to], los dos como días.
func BusinessDaysBetween(from, to time.Time) int {
	n := 0
	for d := from.AddDate(0, 0, 1); !d.After(to); d = d.AddDate(0, 0, 1) {
		if IsBusinessDay(d) {
			n++
		}
	}
	return n
}

// BuildBrief arma los apartados de `day` (el día local de la persona, como
// DayOf) con la zona `loc`. Puro: los mismos hechos dan el mismo brief.
func BuildBrief(in BriefInputs, day time.Time, loc *time.Location) BriefSections {
	s := BriefSections{}
	for _, t := range in.Tasks {
		if t.DueAt != nil {
			due := DueDay(*t.DueAt)
			if !due.After(day) {
				s.Due = append(s.Due, BriefLine{OrgID: t.OrgID, TaskID: t.ID, Ref: t.Ref, Title: t.Title,
					Due: DayString(due), Overdue: due.Before(day)})
			}
		}
		if t.Status == ReportInProgress {
			last := t.UpdatedAt
			if t.HandoffAt != nil {
				last = *t.HandoffAt
			}
			if BusinessDaysBetween(DayOf(last, loc), day) > BriefStaleHandoffDays {
				since := last
				s.StaleHandoff = append(s.StaleHandoff, BriefLine{OrgID: t.OrgID, TaskID: t.ID, Ref: t.Ref,
					Title: t.Title, Since: &since})
			}
		}
		for _, b := range t.BlockedBy {
			s.Blocked = append(s.Blocked, BriefLine{OrgID: t.OrgID, TaskID: t.ID, Ref: t.Ref, Title: t.Title,
				Who: blockerWho(b)})
		}
	}
	for _, q := range in.Requests {
		if !requestInBrief(q, in.PolicyModes[q.OrgID]) {
			continue
		}
		s.AwaitingMe = append(s.AwaitingMe, requestLine(q))
	}
	for _, q := range in.Asked {
		s.Blocked = append(s.Blocked, requestLine(q))
	}
	for _, th := range in.Threads {
		l := BriefLine{OrgID: th.OrgID, TaskID: th.TaskID, Ref: th.TaskRef, Title: th.Title, Link: th.URL, Since: th.Since}
		if th.Mine {
			s.BasecampMine = append(s.BasecampMine, l)
		} else {
			s.BasecampTeam = append(s.BasecampTeam, l)
		}
	}
	for _, r := range in.Runs {
		if r.Status == "completed" && r.Conclusion == "failure" {
			s.CIRed = append(s.CIRed, BriefLine{OrgID: r.OrgID, TaskID: r.TaskID, Ref: r.TaskRef,
				Title: r.Repo + " · " + r.Branch + " · " + r.Workflow, Link: r.URL})
		}
	}
	for _, r := range in.Reviews {
		s.Reviews = append(s.Reviews, BriefLine{OrgID: r.OrgID, TaskID: r.TaskID, Ref: r.TaskRef, Title: r.Title, Link: r.URL})
	}

	// Lo vencido primero, de lo más viejo a lo de hoy; el resto en el orden en
	// que llegó (lo que más lleva esperando, primero).
	sort.SliceStable(s.Due, func(i, j int) bool { return s.Due[i].Due < s.Due[j].Due })
	sort.SliceStable(s.StaleHandoff, func(i, j int) bool { return s.StaleHandoff[i].Since.Before(*s.StaleHandoff[j].Since) })
	for _, sec := range s.all() {
		if *sec == nil {
			*sec = []BriefLine{}
		}
		if len(*sec) > briefStoredCap {
			*sec = (*sec)[:briefStoredCap]
		}
	}
	return s
}

// requestInBrief: en sombra (y apagado) salen todos los pedidos abiertos; en
// `enforce`, sólo los de clase 3 y 4, que son los que de verdad esperan a una
// persona (decisión 6df729de). Uno sin clase es de antes del mapa y espera a
// alguien: sale.
func requestInBrief(q BriefRequest, mode string) bool {
	if mode != PolicyEnforce || q.Class == nil {
		return true
	}
	return ActionClass(*q.Class) >= ClassAskOwner
}

func requestLine(q BriefRequest) BriefLine {
	return BriefLine{OrgID: q.OrgID, Code: q.Code, Class: q.Class, Ref: q.TaskRef, Title: q.Summary,
		Link: RequestLink(q.Code), Who: q.Who}
}

func blockerWho(b BriefBlocker) string {
	label := b.Ref
	if label == "" {
		label = b.Title
	}
	if b.Who == "" {
		return label
	}
	return label + " · " + b.Who
}

// BriefView: lo que contesta GET /me/brief.
type BriefView struct {
	ID       string        `json:"id"`
	Day      string        `json:"day"`
	BuiltAt  time.Time     `json:"builtAt"`
	SeenAt   *time.Time    `json:"seenAt,omitempty"`
	Counts   BriefCounts   `json:"counts"`
	Sections BriefSections `json:"sections"`
}

// BriefSummary: lo que lleva /context?only=inProgress cuando hay brief de hoy
// sin ver. Sólo cuentas.
type BriefSummary struct {
	ID     string      `json:"id"`
	Day    string      `json:"day"`
	Counts BriefCounts `json:"counts"`
}
