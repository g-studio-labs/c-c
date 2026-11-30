package domain

import (
	"errors"
	"fmt"
	"regexp"
	"strings"
	"time"
)

// Las puertas de una meta (command-and-control-606, fase 3): el veredicto
// limpio que cierra una pieza, el tope de PR en vuelo por revisor y el
// presupuesto declarado.

// ─── El veredicto limpio ──────────────────────────────────────────────────────

const (
	VerdictPass = "PASA"
	VerdictFail = "FALLA"
)

var (
	ErrNeedsCleanVerdict = errors.New("needs a clean verdict")
	// ErrVerdictInvalid: una entrada `verdict` sin PASA ni FALLA, o escrita
	// con un token sin decir su sesión: sin sesión no hay con qué compararla.
	ErrVerdictInvalid = errors.New("verdict-invalid")
)

// El informe de `record_verdict` (MCP) empieza con esta línea; un MCP que aún
// no manda el campo `verdict` se entiende por ella.
var verdictLine = regexp.MustCompile(`^\*\*Veredicto:\s*(PASA|FALLA)\*\*`)

// VerdictOf: el veredicto de una entrada, del campo si viene y si no de la
// primera línea del informe. Vacío si no dice ninguno de los dos.
func VerdictOf(explicit, body string) string {
	switch v := strings.ToUpper(strings.TrimSpace(explicit)); v {
	case VerdictPass, VerdictFail:
		return v
	case "":
	default:
		return ""
	}
	if m := verdictLine.FindStringSubmatch(strings.TrimSpace(body)); m != nil {
		return m[1]
	}
	return ""
}

// PieceVerdict: lo que hace falta saber de una tarea para decidir si se puede
// cerrar. Lo lee `pieceVerdict` del repositorio, igual por las dos puertas.
type PieceVerdict struct {
	// IsPiece: es pieza de una meta (GoalID). Las demás tareas no pasan por
	// aquí.
	IsPiece bool
	GoalID  string
	// Quién la reclamó la última vez (`items.last_claim_*`).
	ClaimUserID  string
	ClaimSession string
	ClaimedAt    *time.Time
	// El último veredicto de la pieza, si hay.
	Verdict *VerdictFacts
}

// VerdictFacts: un veredicto del registro, con quién lo dio.
type VerdictFacts struct {
	Value    string
	AuthorID string
	Session  string
	At       time.Time
}

// verifier y claimer: la identidad con que se comparan. Una sesión declarada
// es la identidad de un agente; sin ella, la persona (y sólo en persona: un
// token sin sesión no deja veredicto, ver ErrVerdictInvalid).
func (v VerdictFacts) identity() string {
	if v.Session != "" {
		return "session:" + v.Session
	}
	if v.AuthorID != "" {
		return "user:" + v.AuthorID
	}
	return ""
}

func (p PieceVerdict) claimer() string {
	if p.ClaimSession != "" {
		return "session:" + p.ClaimSession
	}
	if p.ClaimUserID != "" {
		return "user:" + p.ClaimUserID
	}
	return ""
}

// Clean: el último veredicto es PASA, es posterior al último reclamo y lo dio
// otra sesión (u otra persona en persona) que la que la reclamó.
//
// Que sea el **último** importa: un FALLA después de un PASA deja la pieza sin
// veredicto limpio. Y posterior al reclamo, porque quien la vuelve a tomar
// rehace trabajo que nadie ha visto todavía.
//
// Es una declaración, como `Via`: un agente con su token puede inventarse otra
// sesión. Frena el error, no el ataque; lo que no se finge es la fusión, que
// mide `merged_by`.
func (p PieceVerdict) Clean() bool {
	v := p.Verdict
	if v == nil || v.Value != VerdictPass {
		return false
	}
	who := v.identity()
	if who == "" || who == p.claimer() {
		return false
	}
	return p.ClaimedAt == nil || v.At.After(*p.ClaimedAt)
}

// CleanVerdictBlock: una pieza de meta no pasa a hecha sin un veredicto
// limpio, y a cerrada tampoco salvo que la descarte una persona en persona
// (`inPerson`: sin token; queda su motivo en el registro). Un agente no
// descarta trabajo que no pasó la revisión: eso sería cerrarlo sin verificar.
// En las dos máquinas, como las subtareas abiertas; reabrir y quedarse donde
// se está no se impiden nunca. Pura para que la copie el core
// (`clean_verdict_block`), atada por `verdictBlocks` de `state_machines.json`.
func CleanVerdictBlock(from, to ReportStatus, piece, clean, inPerson bool) bool {
	if !piece || clean || from.Canonical() == to.Canonical() {
		return false
	}
	switch to.Canonical() {
	case ReportResolved:
		return true
	case ReportClosed:
		return !inPerson
	}
	return false
}

// DiscardsPiece: el cambio es el descarte en persona de una pieza sin
// veredicto limpio, que la puerta deja pasar y apunta en el registro.
func DiscardsPiece(from, to ReportStatus, p PieceVerdict, inPerson bool) bool {
	return p.IsPiece && inPerson && !p.Clean() && from.Canonical() != to.Canonical() &&
		to.Canonical() == ReportClosed
}

// NeedsCleanVerdictReason: la frase, en inglés, del 409 `needs-clean-verdict`.
func NeedsCleanVerdictReason(to ReportStatus, p PieceVerdict) string {
	act, only := "mark this piece done", ""
	if to.Canonical() == ReportClosed {
		act, only = "close this piece", " (only a person, in person, discards it without one)"
	}
	why := "it has no verdict yet"
	if v := p.Verdict; v != nil {
		switch {
		case v.Value != VerdictPass:
			why = "its last verdict is " + v.Value
		case v.identity() == p.claimer():
			why = "its PASA came from the same session that claimed it"
		default:
			why = "its PASA is older than its last claim"
		}
	}
	return fmt.Sprintf("cannot %s: %s — it needs a PASA from a session other than the one that claimed it%s", act, why, only)
}

// ─── El tope en vuelo y el presupuesto ────────────────────────────────────────

// ReviewerLoad: lo que tiene en vuelo un revisor en piezas de metas activas
// (PR abiertas más piezas en curso sin PR), contra el tope de la meta.
type ReviewerLoad struct {
	UserID string `json:"userId"`
	Open   int64  `json:"open"`
	Cap    int    `json:"cap"`
}

// ReviewerAtCapacityError: el 409 `reviewer-at-capacity`. Lo que queda para un
// agente es de revisores que ya tienen su tope de PR abiertas: el techo lo
// pone la revisión humana, no la máquina.
type ReviewerAtCapacityError struct {
	Pieces    int64          `json:"pieces"`
	Reviewers []ReviewerLoad `json:"reviewers"`
}

func (e *ReviewerAtCapacityError) Error() string {
	parts := make([]string, 0, len(e.Reviewers))
	for _, r := range e.Reviewers {
		parts = append(parts, fmt.Sprintf("%d of %d", r.Open, r.Cap))
	}
	return fmt.Sprintf("reviewer at capacity: %d pieces wait for a reviewer who already has their cap of pull requests and pieces in flight (%s) — merge or close some first",
		e.Pieces, strings.Join(parts, ", "))
}

// GoalSpend: lo gastado y el presupuesto de una meta, declarados.
type GoalSpend struct {
	GoalID    string  `json:"goalId"`
	BudgetUSD float64 `json:"budgetUsd"`
	SpentUSD  float64 `json:"spentUsd"`
}

// BudgetSpentError: el 409 `budget-spent`. Sólo el dueño en persona sube el
// presupuesto, así que el agente para y el dueño se entera.
type BudgetSpentError struct {
	Pieces int64       `json:"pieces"`
	Goals  []GoalSpend `json:"goals"`
}

func (e *BudgetSpentError) Error() string {
	parts := make([]string, 0, len(e.Goals))
	for _, g := range e.Goals {
		parts = append(parts, fmt.Sprintf("%.2f of %.2f USD", g.SpentUSD, g.BudgetUSD))
	}
	return fmt.Sprintf("budget spent: %d pieces belong to goals that spent their budget (%s) — only the owner, in person, raises it",
		e.Pieces, strings.Join(parts, ", "))
}

// GateFor: si lo que queda libre para un agente está todo detrás del
// presupuesto o del tope, cuál de las dos puertas lo dice. El presupuesto va
// primero: es lo que sólo resuelve el dueño. Nil si queda algo libre que no
// detiene ninguna (lo estaba tomando otro) o no hay nada detrás de ellas.
func GateFor(c PieceCounts) NothingReadyReason {
	free := c.Pending - c.Waiting - c.Manual
	gated := c.BudgetSpent + c.AtCapacity
	if c.ActiveGoals == 0 || gated == 0 || free > gated {
		return ""
	}
	if c.BudgetSpent > 0 {
		return GateBudgetSpent
	}
	return GateReviewerAtCapacity
}

const (
	GateBudgetSpent        NothingReadyReason = "budget-spent"
	GateReviewerAtCapacity NothingReadyReason = "reviewer-at-capacity"
)

// ─── Quién fusiona ────────────────────────────────────────────────────────────

var (
	ErrGitHubLoginInvalid = errors.New("github-login-invalid")
	githubLogin           = regexp.MustCompile(`^[a-z0-9](?:[a-z0-9-]{0,38})$`)
)

// NormalizeGitHubLogin: sin espacios, sin la @ y en minúsculas, que es como
// lo compara GitHub. Vacío vale: es borrarlo.
func NormalizeGitHubLogin(raw string) (string, error) {
	login := strings.ToLower(strings.TrimPrefix(strings.TrimSpace(raw), "@"))
	if login != "" && !githubLogin.MatchString(login) {
		return "", ErrGitHubLoginInvalid
	}
	return login, nil
}
