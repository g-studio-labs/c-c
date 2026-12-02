package domain

import (
	"errors"
	"fmt"
	"sort"
	"strings"
	"time"
	"unicode"
)

// ─── Autonomía de una tarea (command-and-control-501) ─────────────────────────

// TaskAutonomy: cuánto puede hacer un agente solo con una tarea. Por omisión
// `manual`, para que nada se haga solo sin que alguien lo marque: sólo `auto` y
// `approve` las ofrece claim-next.
type TaskAutonomy string

const (
	AutonomyManual  TaskAutonomy = "manual"
	AutonomyApprove TaskAutonomy = "approve"
	AutonomyAuto    TaskAutonomy = "auto"
)

func (a TaskAutonomy) IsValid() bool {
	return a == AutonomyManual || a == AutonomyApprove || a == AutonomyAuto
}

// Unattended: la puede tomar un agente sin que se la repartan.
func (a TaskAutonomy) Unattended() bool { return a == AutonomyAuto || a == AutonomyApprove }

// AutonomyGoal sólo vive en `items.autonomy_requested`: la pieza no pidió
// nada y toma lo que diga la meta (command-and-control-621).
const AutonomyGoal TaskAutonomy = "goal"

func (a TaskAutonomy) level() int {
	switch a {
	case AutonomyAuto:
		return 2
	case AutonomyApprove:
		return 1
	}
	return 0
}

// MinAutonomy: la menor de las dos; lo desconocido cuenta como `manual`.
func MinAutonomy(a, b TaskAutonomy) TaskAutonomy {
	if a.level() <= b.level() {
		if a.level() == 0 {
			return AutonomyManual
		}
		return a
	}
	return MinAutonomy(b, a)
}

var ErrAutonomyInPerson = errors.New("only a person, in person and not through a token, can raise a goal piece above manual")

// PieceAutonomyAllowed: si quien llama puede dejar una pieza de meta en `to`.
// Bajar a `manual` siempre; subir, sólo una persona en persona. Lo que decide
// que un agente trabaje sin preguntar no lo decide otro agente con su token
// (decisión «La autonomía de una pieza de meta sólo la sube una persona en
// persona»). Mira `ViaToken`, no `Superadmin`, por lo mismo que
// GoalOwnerInPerson. Sin claims no hay persona: nil no sube nada.
func PieceAutonomyAllowed(c *ClaimsJWT, to TaskAutonomy) bool {
	return to == "" || to == AutonomyManual || (c != nil && !c.ViaToken)
}

// ─── La meta (command-and-control-606, fase 1) ────────────────────────────────
//
// Una meta agrupa tareas normales (sus «piezas», con `items.goal_id`), y no es
// una tarea padre: una subtarea siempre es interna y es una línea de checklist,
// no trabajo con rama y PR; y una meta reparte piezas entre listas (decisión
// 84ba1cb1). Lo que el coordinador decide vive en `goal_entries`, que sólo
// agrega: una corrección es una entrada nueva.

type GoalStatus string

const (
	GoalDraft     GoalStatus = "draft"
	GoalSpecified GoalStatus = "specified"
	GoalActive    GoalStatus = "active"
	GoalDone      GoalStatus = "done"
	GoalAbandoned GoalStatus = "abandoned"
)

// goalTransitions: hecha y abandonada son finales; una meta activa puede
// volver a especificada (replanear sin piezas nuevas en vuelo) y volver a
// activarse, otra vez sólo por su dueño en persona.
var goalTransitions = map[GoalStatus][]GoalStatus{
	GoalDraft:     {GoalSpecified, GoalAbandoned},
	GoalSpecified: {GoalDraft, GoalActive, GoalAbandoned},
	GoalActive:    {GoalSpecified, GoalDone, GoalAbandoned},
}

func (s GoalStatus) IsValid() bool {
	switch s {
	case GoalDraft, GoalSpecified, GoalActive, GoalDone, GoalAbandoned:
		return true
	}
	return false
}

func GoalCanTransition(from, to GoalStatus) bool {
	for _, t := range goalTransitions[from] {
		if t == to {
			return true
		}
	}
	return false
}

type GoalSourceKind string

const (
	GoalSourceTodo    GoalSourceKind = "todo"
	GoalSourceComment GoalSourceKind = "comment"
	GoalSourceDoc     GoalSourceKind = "doc"
	GoalSourceTask    GoalSourceKind = "task"
	GoalSourceManual  GoalSourceKind = "manual"
)

type Goal struct {
	BaseModel
	OrgID   string `gorm:"type:varchar(36);index;not null" json:"orgId"`
	SpaceID string `gorm:"type:varchar(36);index;not null;uniqueIndex:idx_goals_space_seq,priority:1" json:"spaceId"`
	// Seq numera por espacio, aparte de las tareas: la ref es `<espacio>-g<N>`,
	// que ningún extractor de refs de tarea confunde con `<espacio>-<N>`.
	Seq           int            `gorm:"not null;uniqueIndex:idx_goals_space_seq,priority:2" json:"seq"`
	Title         string         `gorm:"type:varchar(300);not null" json:"title"`
	Objective     string         `gorm:"type:text" json:"objective"`
	SourceKind    GoalSourceKind `gorm:"type:varchar(10);not null;default:'manual'" json:"sourceKind"`
	SourceURL     string         `gorm:"type:text" json:"sourceUrl,omitempty"`
	DoneCriterion string         `gorm:"type:text" json:"doneCriterion"`
	// OwnerUserID: la persona dueña. Sólo ella, en persona, la activa y le fija
	// el presupuesto (ver GoalOwnerInPerson).
	OwnerUserID string     `gorm:"type:varchar(36);index;not null" json:"ownerUserId"`
	SpecPageID  string     `gorm:"type:varchar(36)" json:"specPageId,omitempty"`
	Status      GoalStatus `gorm:"type:varchar(12);not null;default:'draft';index" json:"status"`
	// Declarados, como `Via`: frenan y cuentan, no son seguridad.
	BudgetUSD      float64 `gorm:"type:numeric(12,2);not null;default:0" json:"budgetUsd"`
	SpentUSD       float64 `gorm:"type:numeric(12,2);not null;default:0" json:"spentUsd"`
	WipPerReviewer int     `gorm:"not null;default:5" json:"wipPerReviewer"`
	// PieceAutonomy: el techo de las piezas que se parten con un token, y
	// TouchScope: las rutas dentro de las que tiene que caer una pieza para
	// heredarlo. Los sube sólo el dueño en persona (decisión 519bee45, ver
	// GoalCeilingAllowed y GoalScopeAllowed). Vacío no hereda nadie.
	PieceAutonomy TaskAutonomy `gorm:"type:varchar(10);not null;default:'manual'" json:"pieceAutonomy"`
	TouchScope    StringList   `gorm:"type:text" json:"touchScope"`
	ActivatedAt   *time.Time   `json:"activatedAt,omitempty"`
	ClosedAt      *time.Time   `json:"closedAt,omitempty"`
	// BudgetNotifiedAt: cuándo se avisó al dueño de que se gastó el
	// presupuesto. Uno por vez: se vuelve a avisar sólo si él lo cambia.
	BudgetNotifiedAt *time.Time `json:"-"`
	CreatedByID      string     `gorm:"type:varchar(36)" json:"createdById"`
	CreatedVia       string     `gorm:"type:varchar(20)" json:"-"`
	Agent            AgentStamp `gorm:"embedded;embeddedPrefix:agent_" json:"-"`
}

func (Goal) TableName() string { return "goals" }

func GoalRef(spaceKey string, seq int) string {
	if spaceKey == "" || seq <= 0 {
		return ""
	}
	return fmt.Sprintf("%s-g%d", spaceKey, seq)
}

// ParseGoalRef: `cac-g3` → ("cac", 3). Falso si no es una ref de meta.
func ParseGoalRef(ref string) (string, int, bool) {
	ref = strings.ToLower(strings.TrimSpace(ref))
	i := strings.LastIndex(ref, "-g")
	if i <= 0 {
		return "", 0, false
	}
	n := 0
	digits := ref[i+2:]
	if digits == "" {
		return "", 0, false
	}
	for _, c := range digits {
		if c < '0' || c > '9' {
			return "", 0, false
		}
		n = n*10 + int(c-'0')
	}
	return ref[:i], n, n > 0
}

type GoalEntryKind string

const (
	GoalEntrySpec      GoalEntryKind = "spec"
	GoalEntryContract  GoalEntryKind = "contract"
	GoalEntrySplit     GoalEntryKind = "split"
	GoalEntryReplan    GoalEntryKind = "replan"
	GoalEntryPieceDone GoalEntryKind = "piece_done"
	GoalEntryVerdict   GoalEntryKind = "verdict"
	GoalEntrySpend     GoalEntryKind = "spend"
	GoalEntryNote      GoalEntryKind = "note"
	// GoalEntryStatus lo escribe el servidor al cambiar el estado de la meta.
	GoalEntryStatus GoalEntryKind = "status"
	// GoalEntryDiscard lo escribe el servidor cuando una persona, en persona,
	// cierra una pieza sin veredicto limpio: con su motivo (fase 3).
	GoalEntryDiscard GoalEntryKind = "discard"
	// GoalEntryReclaim lo escribe el servidor cuando claim-next le da a otra
	// sesión una pieza cuyo reclamo venció: con la sesión que la tenía
	// (command-and-control-620).
	GoalEntryReclaim GoalEntryKind = "reclaim"
	// GoalEntryAuthority lo escribe el servidor cuando cambia lo que decide
	// cuánto puede hacer un agente solo: techo, alcance, presupuesto o dueño,
	// con el antes y el después (command-and-control-621).
	GoalEntryAuthority GoalEntryKind = "authority"
)

func (k GoalEntryKind) Writable() bool {
	switch k {
	case GoalEntrySpec, GoalEntryContract, GoalEntrySplit, GoalEntryReplan,
		GoalEntryPieceDone, GoalEntryVerdict, GoalEntrySpend, GoalEntryNote:
		return true
	}
	return false
}

// GoalEntry: una línea del registro de la meta. Sólo se agrega: no hay ruta
// que la edite ni la borre.
type GoalEntry struct {
	BaseModel
	GoalID     string        `gorm:"type:varchar(36);index;not null" json:"goalId"`
	Kind       GoalEntryKind `gorm:"type:varchar(12);not null" json:"kind"`
	Body       string        `gorm:"type:text" json:"body"`
	ItemID     *string       `gorm:"type:varchar(36);index" json:"itemId,omitempty"`
	DecisionID *string       `gorm:"type:varchar(36)" json:"decisionId,omitempty"`
	USD        *float64      `gorm:"column:usd;type:numeric(12,2)" json:"usd,omitempty"`
	// Verdict: PASA o FALLA, sólo en una entrada `verdict` (ver VerdictOf).
	Verdict  string     `gorm:"type:varchar(8)" json:"verdict,omitempty"`
	AuthorID string     `gorm:"type:varchar(36)" json:"authorId"`
	Via      string     `gorm:"type:varchar(20)" json:"-"`
	Agent    AgentStamp `gorm:"embedded;embeddedPrefix:agent_" json:"-"`
}

func (GoalEntry) TableName() string { return "goal_entries" }

// ─── Quién puede activar ──────────────────────────────────────────────────────

var (
	// ErrGoalOwnerInPerson: activar una meta, fijarle el presupuesto o cambiarle
	// el dueño es de su dueño, en persona. Un token personal es la persona para
	// los scopes, pero no para esto: un agente no se autoriza a gastar.
	ErrGoalOwnerInPerson = errors.New("only the goal's owner, in person and not through a token, can activate it, set its budget or hand it over")
	ErrGoalBadTransition = errors.New("that goal state change is not allowed")
)

// GoalOwnerInPerson: quien llama es el dueño y no entra con un token. Mira
// `ViaToken` y no `Superadmin`: los claims de un token copian `Superadmin`, y
// así es como un superadmin con token firmaba revisiones (#84). Un superadmin
// en persona que no es el dueño tampoco: la meta es de una persona.
func GoalOwnerInPerson(c *ClaimsJWT, g *Goal) error {
	if c == nil || c.ViaToken || g == nil || c.UserID != g.OwnerUserID {
		return ErrGoalOwnerInPerson
	}
	return nil
}

// GoalNotReadyError: lo que le falta a una meta para activarse, dicho entero.
type GoalNotReadyError struct{ Missing []string }

func (e *GoalNotReadyError) Error() string {
	return "the goal cannot be activated yet; it is missing: " + strings.Join(e.Missing, ", ")
}

// GoalActivationMissing: lo que pide `active`: criterio de terminado, página
// de especificación, presupuesto mayor que 0 y al menos una pieza abierta.
func GoalActivationMissing(g *Goal, openPieces int64) []string {
	var out []string
	if strings.TrimSpace(g.DoneCriterion) == "" {
		out = append(out, "done criterion")
	}
	if strings.TrimSpace(g.SpecPageID) == "" {
		out = append(out, "spec page")
	}
	if g.BudgetUSD <= 0 {
		out = append(out, "budget above 0")
	}
	if openPieces <= 0 {
		out = append(out, "at least one open piece")
	}
	return out
}

// GoalPiecesOpenError: una meta no se termina con piezas abiertas, como un
// padre con subtareas; nunca en silencio.
type GoalPiecesOpenError struct{ Open int64 }

func (e *GoalPiecesOpenError) Error() string {
	if e.Open == 1 {
		return "cannot mark this goal done: 1 piece is still open — finish or close it first"
	}
	return fmt.Sprintf("cannot mark this goal done: %d pieces are still open — finish or close them first", e.Open)
}

// GoalTransitionCheck: la tabla entera de un cambio de estado de la meta, en
// el orden en que se contesta. `openPieces` son las que no están ni hechas ni
// cerradas.
func GoalTransitionCheck(c *ClaimsJWT, g *Goal, to GoalStatus, openPieces int64) error {
	if !GoalCanTransition(g.Status, to) {
		return ErrGoalBadTransition
	}
	switch to {
	case GoalActive:
		if err := GoalOwnerInPerson(c, g); err != nil {
			return err
		}
		if missing := GoalActivationMissing(g, openPieces); len(missing) > 0 {
			return &GoalNotReadyError{Missing: missing}
		}
	case GoalDone:
		if openPieces > 0 {
			return &GoalPiecesOpenError{Open: openPieces}
		}
	}
	return nil
}

// ─── La autonomía por meta (command-and-control-621, decisión 519bee45) ───────

var (
	ErrAcceptanceTestFrozen = errors.New("the piece was already claimed: only a person in person, not through a token, can change its acceptance test")
	ErrPieceAutonomyNotHere = errors.New("pieceAutonomy only goes with status active: it is set when the owner activates the goal")
	// ErrPieceAutonomyInvalid: el techo es manual, approve o auto; uno vacío
	// no es «sin cambio» ni «manual», se rechaza.
	ErrPieceAutonomyInvalid = errors.New("pieceAutonomy is manual, approve or auto; leave it out to keep the goal's")
	// ErrAcceptanceTestRequired: con un token no se deja sin prueba una pieza
	// que trabaja sola; sería desatendida y sin nada que la juzgue (519bee45).
	ErrAcceptanceTestRequired = errors.New("a piece above manual keeps an acceptance test: only a person in person, not through a token, can leave it empty")
	ErrTouchInvalid           = errors.New("a touch or scope path is relative to the repository: no absolute paths and no '.' or '..' segments")
)

// GoalCeilingAllowed: bajar el techo se puede siempre; subirlo, sólo el dueño
// en persona. Mira `ViaToken` por GoalOwnerInPerson, nunca `Superadmin` (#84).
func GoalCeilingAllowed(c *ClaimsJWT, g *Goal, to TaskAutonomy) error {
	if to.level() <= g.PieceAutonomy.level() {
		return nil
	}
	return GoalOwnerInPerson(c, g)
}

// TouchWithin: la ruta cae dentro de la del alcance, por tramos enteros como
// TouchesOverlap: `backend/internal/core` cae en `backend/internal`, y en
// `backend/int` no. Un alcance vacío (o `.`) es todo el repositorio; una ruta
// vacía sólo cae en él.
func TouchWithin(touch, scope string) bool {
	touch, scope = NormalizeTouch(touch), NormalizeTouch(scope)
	if scope == "" || touch == scope {
		return true
	}
	return touch != "" && strings.HasPrefix(touch, scope+"/")
}

// TouchesWithinScope: todas las rutas caen en alguna del alcance. Sin rutas o
// sin alcance, no.
func TouchesWithinScope(touches, scope []string) bool {
	if len(touches) == 0 || len(scope) == 0 {
		return false
	}
	for _, t := range touches {
		inside := false
		for _, s := range scope {
			if TouchWithin(t, s) {
				inside = true
				break
			}
		}
		if !inside {
			return false
		}
	}
	return true
}

// GoalScopeAllowed: el alcance lo escribe cualquiera con la meta en borrador o
// especificada; activa, sólo el dueño en persona, salvo para estrecharlo. Si
// no, un agente lo ensancha y después crea piezas dentro.
func GoalScopeAllowed(c *ClaimsJWT, g *Goal, scope []string) error {
	if g.Status == GoalDraft || g.Status == GoalSpecified {
		return nil
	}
	if GoalOwnerInPerson(c, g) == nil {
		return nil
	}
	for _, s := range scope {
		if !TouchesWithinScope([]string{s}, g.TouchScope) {
			return ErrGoalOwnerInPerson
		}
	}
	return nil
}

// NormalizeScope: las rutas del alcance como se comparan, sin repetidas.
func NormalizeScope(scope []string) StringList {
	out := StringList{}
	seen := map[string]bool{}
	for _, s := range scope {
		s = NormalizeTouch(s)
		if !seen[s] {
			seen[s] = true
			out = append(out, s)
		}
	}
	return out
}

// AutonomyLoweredReason: por qué una pieza quedó por debajo de lo que pidió.
type AutonomyLoweredReason string

const (
	LoweredGoalCeiling      AutonomyLoweredReason = "goal-ceiling"
	LoweredGoalNotActive    AutonomyLoweredReason = "goal-not-active"
	LoweredOutsideScope     AutonomyLoweredReason = "outside-scope"
	LoweredNoAcceptanceTest AutonomyLoweredReason = "no-acceptance-test"
)

// LoweredPiece: una pieza del lote que quedó por debajo de lo pedido.
type LoweredPiece struct {
	Position int                   `json:"position"`
	Asked    TaskAutonomy          `json:"asked"`
	Given    TaskAutonomy          `json:"given"`
	Reason   AutonomyLoweredReason `json:"reason"`
}

// inherited: lo que hereda de la meta una pieza que pide `wanted` sin una
// persona delante. Sube sólo con la meta activa, con todas sus rutas dentro
// del alcance y con prueba de aceptación, y nunca por encima del techo.
func inherited(g *Goal, wanted TaskAutonomy, touches []string, acceptanceTest string) (TaskAutonomy, AutonomyLoweredReason) {
	if wanted == "" || wanted == AutonomyGoal {
		wanted = g.PieceAutonomy
	}
	if wanted.level() == 0 {
		return AutonomyManual, ""
	}
	switch {
	case g.Status != GoalActive:
		return AutonomyManual, LoweredGoalNotActive
	case g.PieceAutonomy.level() == 0:
		return AutonomyManual, LoweredGoalCeiling
	case !TouchesWithinScope(touches, g.TouchScope):
		return AutonomyManual, LoweredOutsideScope
	case strings.TrimSpace(acceptanceTest) == "":
		return AutonomyManual, LoweredNoAcceptanceTest
	}
	given := MinAutonomy(wanted, g.PieceAutonomy)
	if given.level() < wanted.level() {
		return given, LoweredGoalCeiling
	}
	return given, ""
}

// PieceAutonomyFor: con qué autonomía nace una pieza al partir, qué se guarda
// como pedido y, si quedó por debajo, por qué. Una persona en persona da lo
// que pide (sin decir nada, `manual`), y eso es lo pedido: activar no lo
// toca. Un token hereda (inherited) y se guarda lo que pidió, `goal` si nada,
// para que la activación sepa cuáles bajó el servidor.
func PieceAutonomyFor(c *ClaimsJWT, g *Goal, asked TaskAutonomy, touches []string, acceptanceTest string) (given, requested TaskAutonomy, reason AutonomyLoweredReason) {
	if c != nil && !c.ViaToken {
		if !asked.IsValid() {
			asked = AutonomyManual
		}
		return asked, asked, ""
	}
	requested = asked
	if !requested.IsValid() {
		requested = AutonomyGoal
	}
	given, reason = inherited(g, requested, touches, acceptanceTest)
	return given, requested, reason
}

// RaisedAtActivation: a qué sube al activar una pieza abierta. Sólo las que el
// servidor bajó: `manual` con lo pedido por encima (o `goal`). Lo pedido nulo
// (filas viejas) o `manual` (B1/B2, o una persona que la bajó) no sube nunca.
func RaisedAtActivation(g *Goal, autonomy TaskAutonomy, requested *TaskAutonomy, touches []string, acceptanceTest string) (TaskAutonomy, bool) {
	if autonomy != AutonomyManual || requested == nil {
		return "", false
	}
	given, _ := inherited(g, *requested, touches, acceptanceTest)
	return given, given.level() > 0
}

// AcceptanceTestEditable: antes del primer reclamo la cambia quien parte,
// también con un token; después, sólo una persona en persona. Si no, un
// trabajador debilita la prueba que lo va a juzgar.
// Una prueba vacía en una pieza por encima de `manual`, sólo en persona.
func AcceptanceTestEditable(c *ClaimsJWT, piece *Item, test string) error {
	if c != nil && !c.ViaToken {
		return nil
	}
	if piece.LastClaimedAt != nil {
		return ErrAcceptanceTestFrozen
	}
	if strings.TrimSpace(test) == "" && piece.Autonomy.Unattended() {
		return ErrAcceptanceTestRequired
	}
	return nil
}

// ─── Piezas independientes: `touches` ─────────────────────────────────────────

// NormalizeTouch: una ruta o módulo como se compara: sin `./` delante ni `/`
// detrás. Vacío, o `.`, es «todo el repositorio».
func NormalizeTouch(p string) string {
	p = strings.TrimSpace(strings.ReplaceAll(p, "\\", "/"))
	for strings.HasPrefix(p, "./") {
		p = p[2:]
	}
	p = strings.Trim(p, "/")
	if p == "." {
		return ""
	}
	return p
}

// ValidTouches: las rutas son relativas al repositorio y no salen de donde
// dicen. Sin esto `backend/internal/../../infra` cae dentro del alcance
// `backend/internal` por tramos. `.` entero (o `./` delante) sigue siendo
// «todo el repositorio».
func ValidTouches(paths []string) error {
	for _, raw := range paths {
		// Un carácter de control (NUL incluido) no es un nombre de ruta y
		// Postgres rechaza el NUL con un 500.
		if strings.IndexFunc(raw, unicode.IsControl) >= 0 {
			return ErrTouchInvalid
		}
		p := strings.TrimSpace(strings.ReplaceAll(raw, "\\", "/"))
		if strings.HasPrefix(p, "/") || strings.HasPrefix(p, "~") ||
			(len(p) >= 2 && p[1] == ':') {
			return ErrTouchInvalid
		}
		n := NormalizeTouch(p)
		if n == "" {
			continue
		}
		for _, seg := range strings.Split(n, "/") {
			if seg == "" || seg == "." || seg == ".." {
				return ErrTouchInvalid
			}
		}
	}
	return nil
}

// TouchesOverlap: una ruta es la otra o la contiene, por tramos enteros:
// `backend/internal` solapa con `backend/internal/core`, `backend/int` no.
func TouchesOverlap(a, b string) bool {
	a, b = NormalizeTouch(a), NormalizeTouch(b)
	if a == "" || b == "" || a == b {
		return true
	}
	return strings.HasPrefix(b, a+"/") || strings.HasPrefix(a, b+"/")
}

// PieceTouches: lo que la regla necesita de una pieza.
type PieceTouches struct {
	ID      string
	Title   string
	Touches []string
	// WaitsFor: las piezas (de las mismas) de las que depende directamente.
	WaitsFor []string
}

// OverlappingPair: dos piezas que tocan lo mismo y pueden correr a la vez.
type OverlappingPair struct {
	A, B  string // títulos
	Touch string // la ruta de A que solapa
}

// OverlappingPieces: los pares de piezas cuyos `touches` se solapan sin que
// una espere a la otra (directa o indirectamente). Dos piezas independientes
// son las que se pueden dar a dos agentes a la vez sin que se pisen; si tocan
// lo mismo, una tiene que esperar a la otra (decisión 84ba1cb1).
func OverlappingPieces(pieces []PieceTouches) []OverlappingPair {
	waits := map[string][]string{}
	for _, p := range pieces {
		waits[p.ID] = p.WaitsFor
	}
	reaches := func(from, to string) bool {
		seen := map[string]bool{from: true}
		stack := []string{from}
		for len(stack) > 0 {
			n := stack[len(stack)-1]
			stack = stack[:len(stack)-1]
			for _, m := range waits[n] {
				if m == to {
					return true
				}
				if !seen[m] {
					seen[m] = true
					stack = append(stack, m)
				}
			}
		}
		return false
	}
	var out []OverlappingPair
	for i := 0; i < len(pieces); i++ {
		for j := i + 1; j < len(pieces); j++ {
			a, b := pieces[i], pieces[j]
			touch, hit := "", false
			for _, ta := range a.Touches {
				for _, tb := range b.Touches {
					if TouchesOverlap(ta, tb) {
						touch, hit = NormalizeTouch(ta), true
						break
					}
				}
				if hit {
					break
				}
			}
			if !hit || reaches(a.ID, b.ID) || reaches(b.ID, a.ID) {
				continue
			}
			out = append(out, OverlappingPair{A: a.Title, B: b.Title, Touch: touch})
		}
	}
	sort.SliceStable(out, func(i, j int) bool { return out[i].A < out[j].A })
	return out
}

// PiecesOverlapError: el 409 `pieces-overlap`, diciendo cuáles.
type PiecesOverlapError struct{ Pairs []OverlappingPair }

func (e *PiecesOverlapError) Error() string {
	parts := make([]string, 0, len(e.Pairs))
	for _, p := range e.Pairs {
		where := p.Touch
		if where == "" {
			where = "the whole repository"
		}
		parts = append(parts, fmt.Sprintf("«%s» and «%s» (%s)", p.A, p.B, where))
	}
	return "these pieces touch the same paths and neither waits for the other; " +
		"make one blocked by the other or split them differently: " + strings.Join(parts, "; ")
}

// ─── claim-next ───────────────────────────────────────────────────────────────

// NothingReadyReason: por qué claim-next no dio ninguna pieza.
type NothingReadyReason string

const (
	NothingNoActiveGoal NothingReadyReason = "no-active-goal"
	NothingNoPieces     NothingReadyReason = "no-open-pieces"
	NothingAllTaken     NothingReadyReason = "all-taken"
	NothingAllWaiting   NothingReadyReason = "all-waiting"
	NothingAllManual    NothingReadyReason = "all-manual"
	NothingWaitOrManual NothingReadyReason = "waiting-or-manual"
)

// PieceCounts: cómo están las piezas abiertas de las metas activas en las que
// se buscó, para decir por qué no hay ninguna lista.
type PieceCounts struct {
	ActiveGoals int64 `json:"activeGoals"`
	Pending     int64 `json:"pending"`
	InProgress  int64 `json:"inProgress"`
	// Waiting: pendientes que esperan a otra tarea abierta o a un pedido.
	Waiting int64 `json:"waiting"`
	// Manual: pendientes, libres, pero que no son para un agente.
	Manual int64 `json:"manual"`
	// BudgetSpent: libres y para un agente, pero de una meta que gastó su
	// presupuesto. AtCapacity: igual, con presupuesto, pero su revisor ya
	// tiene su tope de PR abiertas (fase 3).
	BudgetSpent int64 `json:"budgetSpent"`
	AtCapacity  int64 `json:"atCapacity"`
}

// NothingReadyFor: el motivo, en el orden en que se le dice a quien pide.
func NothingReadyFor(c PieceCounts) NothingReadyReason {
	switch {
	case c.ActiveGoals == 0:
		return NothingNoActiveGoal
	case c.Pending == 0 && c.InProgress == 0:
		return NothingNoPieces
	case c.Pending == 0 || c.Pending > c.Waiting+c.Manual:
		// Lo que queda libre y es para un agente lo está tomando otro ahora
		// mismo (claim-next se lo saltó por bloqueado).
		return NothingAllTaken
	case c.Manual == 0:
		return NothingAllWaiting
	case c.Waiting == 0:
		return NothingAllManual
	default:
		return NothingWaitOrManual
	}
}

// NothingReadyError: el 409 `nothing-ready`, con el motivo y la cuenta.
type NothingReadyError struct {
	Reason NothingReadyReason `json:"reason"`
	Counts PieceCounts        `json:"counts"`
}

func (e *NothingReadyError) Error() string {
	switch e.Reason {
	case NothingNoActiveGoal:
		return "nothing ready: there is no active goal here"
	case NothingNoPieces:
		return "nothing ready: every piece is done or closed"
	case NothingAllTaken:
		return "nothing ready: every piece an agent could take is already taken"
	case NothingAllWaiting:
		return fmt.Sprintf("nothing ready: %d pending pieces wait for another task or for an answer", e.Counts.Waiting)
	case NothingAllManual:
		return fmt.Sprintf("nothing ready: the %d free pending pieces are manual, for a person", e.Counts.Manual)
	default:
		return fmt.Sprintf("nothing ready: %d pending pieces wait for another task or an answer, and %d are manual",
			e.Counts.Waiting, e.Counts.Manual)
	}
}

// ─── Lo que viaja ─────────────────────────────────────────────────────────────

type CreateGoalRequest struct {
	SpaceID       string         `json:"spaceId"       validate:"required,max=36"`
	Title         string         `json:"title"         validate:"required,min=1,max=300"`
	Objective     string         `json:"objective"`
	SourceKind    GoalSourceKind `json:"sourceKind"    validate:"omitempty,oneof=todo comment doc task manual"`
	SourceURL     string         `json:"sourceUrl"     validate:"omitempty,max=2000"`
	DoneCriterion string         `json:"doneCriterion"`
	// OwnerUserID: vacío, quien crea (con un token, la persona del token).
	OwnerUserID    string      `json:"ownerUserId"    validate:"omitempty,max=36"`
	SpecPageID     string      `json:"specPageId"     validate:"omitempty,max=36"`
	BudgetUSD      *float64    `json:"budgetUsd"      validate:"omitempty,gte=0"`
	WipPerReviewer *int        `json:"wipPerReviewer" validate:"omitempty,gte=1,lte=50"`
	Agent          *AgentStamp `json:"agent"`
}

type UpdateGoalRequest struct {
	Title          *string         `json:"title"          validate:"omitempty,min=1,max=300"`
	Objective      *string         `json:"objective"`
	SourceKind     *GoalSourceKind `json:"sourceKind"     validate:"omitempty,oneof=todo comment doc task manual"`
	SourceURL      *string         `json:"sourceUrl"      validate:"omitempty,max=2000"`
	DoneCriterion  *string         `json:"doneCriterion"`
	OwnerUserID    *string         `json:"ownerUserId"    validate:"omitempty,max=36"`
	SpecPageID     *string         `json:"specPageId"     validate:"omitempty,max=36"`
	BudgetUSD      *float64        `json:"budgetUsd"      validate:"omitempty,gte=0"`
	WipPerReviewer *int            `json:"wipPerReviewer" validate:"omitempty,gte=1,lte=50"`
	// PieceAutonomy y TouchScope: el techo y el alcance (GoalCeilingAllowed,
	// GoalScopeAllowed).
	PieceAutonomy *TaskAutonomy `json:"pieceAutonomy" validate:"omitnil,oneof=manual approve auto"`
	TouchScope    *[]string     `json:"touchScope"    validate:"omitempty,max=100,dive,max=300"`
	Agent         *AgentStamp   `json:"agent"`
}

type GoalStatusRequest struct {
	Status GoalStatus `json:"status" validate:"required,oneof=draft specified active done abandoned"`
	Note   string     `json:"note"   validate:"omitempty,max=4000"`
	// PieceAutonomy: el techo que fija el dueño al activar; sólo con `active`.
	PieceAutonomy TaskAutonomy `json:"pieceAutonomy" validate:"omitempty,oneof=manual approve auto"`
	Agent         *AgentStamp  `json:"agent"`
}

// NewPiece: una pieza en el lote de split. `After` son índices de otras piezas
// del mismo lote; `BlockedBy`, tareas que ya existen (id o ref).
type NewPiece struct {
	Title          string       `json:"title"          validate:"required,min=1,max=300"`
	Brief          string       `json:"brief"`
	Touches        []string     `json:"touches"        validate:"required,min=1,dive,max=300"`
	BlockedBy      []string     `json:"blockedBy"`
	After          []int        `json:"after"`
	Autonomy       TaskAutonomy `json:"autonomy"       validate:"omitempty,oneof=manual approve auto"`
	ListID         string       `json:"listId"         validate:"omitempty,max=36"`
	ReviewerUserID string       `json:"reviewerUserId" validate:"omitempty,max=36"`
	// AcceptanceTest: el comando o la descripción que corre el verificador.
	// Sin él, una pieza no hereda autonomía de la meta.
	AcceptanceTest string `json:"acceptanceTest" validate:"max=20000"`
}

type AddPiecesRequest struct {
	ListID string      `json:"listId" validate:"required,max=36"`
	Pieces []NewPiece  `json:"pieces" validate:"required,min=1,max=50,dive"`
	Note   string      `json:"note"`
	Agent  *AgentStamp `json:"agent"`
}

// AddPiecesResponse: las piezas creadas y cuáles quedaron por debajo de la
// autonomía que pidieron (posiciones del lote), para que el agente no crea que
// ya están en el tablero para otro agente. El porqué de cada una va aparte, en
// AutonomyLoweredWhy: el MCP 1.42.0 lee `autonomyLowered` como una lista de
// números.
type AddPiecesResponse struct {
	Pieces             []*TaskDetail  `json:"pieces"`
	AutonomyLowered    []int          `json:"autonomyLowered"`
	AutonomyLoweredWhy []LoweredPiece `json:"autonomyLoweredWhy"`
}

// SetAcceptanceTestRequest: cambiar la prueba de aceptación de una pieza
// (AcceptanceTestEditable).
type SetAcceptanceTestRequest struct {
	AcceptanceTest string      `json:"acceptanceTest" validate:"max=20000"`
	Agent          *AgentStamp `json:"agent"`
}

type AddGoalEntryRequest struct {
	Kind       GoalEntryKind `json:"kind"       validate:"required,oneof=spec contract split replan piece_done verdict spend note"`
	Body       string        `json:"body"       validate:"max=20000"`
	ItemID     string        `json:"itemId"     validate:"omitempty,max=60"`
	DecisionID string        `json:"decisionId" validate:"omitempty,max=36"`
	USD        *float64      `json:"usd"        validate:"omitempty,gte=0"`
	// Verdict: en una entrada `verdict`, PASA o FALLA. Sin él se lee de la
	// primera línea del informe (`**Veredicto: PASA**`).
	Verdict string      `json:"verdict"    validate:"omitempty,max=8"`
	Agent   *AgentStamp `json:"agent"`
}

type ClaimNextRequest struct {
	Agent *AgentStamp `json:"agent"`
}

// GoalPiece: una pieza como se enseña en la meta: quién la tiene, su PR y su
// último veredicto.
type GoalPiece struct {
	ID       string       `json:"id"`
	Ref      string       `json:"ref,omitempty"`
	Title    string       `json:"title"`
	Status   ReportStatus `json:"status"`
	Autonomy TaskAutonomy `json:"autonomy"`
	// AutonomyRequested: lo que pidió (`goal`: lo que diga la meta). Vacío en
	// las piezas viejas.
	AutonomyRequested TaskAutonomy  `json:"autonomyRequested,omitempty"`
	AcceptanceTest    string        `json:"acceptanceTest"`
	Touches           []string      `json:"touches"`
	ReviewerUserID    string        `json:"reviewerUserId,omitempty"`
	Claim             *TaskClaim    `json:"claim,omitempty"`
	BlockedBy         []TaskBlocker `json:"blockedBy"`
	PullRequests      []GoalPiecePR `json:"pullRequests"`
	LastVerdict       *GoalEntry    `json:"lastVerdict,omitempty"`
	SpentUSD          float64       `json:"spentUsd"`
	// MergedByLauncher: una PR suya la fusionó quien la reclamó (fase 3).
	MergedByLauncher bool `json:"mergedByLauncher"`
}

type GoalPiecePR struct {
	Number string `json:"number"`
	Repo   string `json:"repo,omitempty"`
	URL    string `json:"url,omitempty"`
	State  string `json:"state"`
	// MergedBy: el login de GitHub de quien la fusionó.
	MergedBy string `json:"mergedBy,omitempty"`
}

type GoalProgress struct {
	Total      int64 `json:"total"`
	Pending    int64 `json:"pending"`
	InProgress int64 `json:"inProgress"`
	Resolved   int64 `json:"resolved"`
	Closed     int64 `json:"closed"`
}

type GoalSummary struct {
	Goal
	Ref       string       `json:"ref,omitempty"`
	OwnerName string       `json:"ownerName,omitempty"`
	Progress  GoalProgress `json:"progress"`
}

type GoalDetail struct {
	GoalSummary
	Pieces  []GoalPiece `json:"pieces"`
	Entries []GoalEntry `json:"entries"`
}

// ClaimNextResponse: la pieza reclamada, con su detalle completo.
type ClaimNextResponse struct {
	GoalID string      `json:"goalId"`
	Task   *TaskDetail `json:"task"`
	// AcceptanceTest: lo que va a correr el verificador sobre esta pieza.
	AcceptanceTest string `json:"acceptanceTest"`
}
