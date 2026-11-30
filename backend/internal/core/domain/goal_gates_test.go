package domain

import (
	"testing"
	"time"
)

// Las puertas de una meta (command-and-control-606, fase 3), sin base.

// Qué es un veredicto limpio. Roturas que atrapa: contar un PASA de la misma
// sesión que la reclamó; comparar personas y no sesiones (dos sesiones de Ana
// son dos agentes); tomar por limpio un FALLA o una pieza sin veredicto;
// aceptar un PASA anterior al último reclamo; y dejar que la persona en
// persona que la reclamó se dé el veredicto a sí misma.
func TestACleanVerdictIsAPassFromSomeoneElseAfterTheClaim(t *testing.T) {
	claimed := time.Date(2026, 11, 30, 10, 0, 0, 0, time.UTC)
	after, before := claimed.Add(time.Minute), claimed.Add(-time.Minute)
	bySession := PieceVerdict{IsPiece: true, ClaimUserID: "u-ana", ClaimSession: "s1", ClaimedAt: &claimed}
	byPerson := PieceVerdict{IsPiece: true, ClaimUserID: "u-ana", ClaimedAt: &claimed}
	never := PieceVerdict{IsPiece: true}
	v := func(value, author, session string, at time.Time) *VerdictFacts {
		return &VerdictFacts{Value: value, AuthorID: author, Session: session, At: at}
	}
	cases := []struct {
		name  string
		piece PieceVerdict
		v     *VerdictFacts
		clean bool
	}{
		{"sin veredicto", bySession, nil, false},
		{"PASA de otra sesión de la misma persona", bySession, v(VerdictPass, "u-ana", "s2", after), true},
		{"PASA de la misma sesión", bySession, v(VerdictPass, "u-ana", "s1", after), false},
		{"FALLA de otra sesión", bySession, v(VerdictFail, "u-bea", "s2", after), false},
		{"PASA anterior al reclamo", bySession, v(VerdictPass, "u-bea", "s2", before), false},
		{"PASA en el mismo instante del reclamo", bySession, v(VerdictPass, "u-bea", "s2", claimed), false},
		{"PASA de una persona en persona", bySession, v(VerdictPass, "u-ana", "", after), true},
		{"la persona que la reclamó en persona", byPerson, v(VerdictPass, "u-ana", "", after), false},
		{"otra persona en persona", byPerson, v(VerdictPass, "u-bea", "", after), true},
		{"una sesión, sobre lo que reclamó una persona", byPerson, v(VerdictPass, "u-ana", "s9", after), true},
		{"nunca reclamada", never, v(VerdictPass, "u-bea", "s2", after), true},
		{"sin nadie detrás", never, v(VerdictPass, "", "", after), false},
	}
	for _, c := range cases {
		c.piece.Verdict = c.v
		if got := c.piece.Clean(); got != c.clean {
			t.Errorf("%s: limpio %v, quería %v", c.name, got, c.clean)
		}
	}
}

// La puerta, sola. Roturas que atrapa: pedírselo a una tarea que no es pieza
// o a una pieza limpia; vigilar sólo «hecho» y dejar cerrar; dejar cerrar sin
// veredicto a un token, o no dejar descartar a una persona en persona; dejar
// que una persona en persona la dé por hecha sin veredicto; impedir reabrir o
// quedarse donde se está; no entender `done`.
func TestOnlyAPieceWithoutACleanVerdictIsKeptFromFinishing(t *testing.T) {
	all := []ReportStatus{ReportPending, ReportInProgress, ReportResolved, ReportClosed}
	for _, from := range all {
		for _, to := range all {
			moves := from != to
			if got, want := CleanVerdictBlock(from, to, true, false, false), moves && (to == ReportResolved || to == ReportClosed); got != want {
				t.Errorf("pieza sin veredicto, con token, %s → %s: %v, quería %v", from, to, got, want)
			}
			if got, want := CleanVerdictBlock(from, to, true, false, true), moves && to == ReportResolved; got != want {
				t.Errorf("pieza sin veredicto, en persona, %s → %s: %v, quería %v", from, to, got, want)
			}
			for _, person := range []bool{false, true} {
				if CleanVerdictBlock(from, to, false, false, person) || CleanVerdictBlock(from, to, true, true, person) {
					t.Errorf("%s → %s: una tarea suelta o una pieza limpia no se paran", from, to)
				}
			}
		}
	}
	if !CleanVerdictBlock("in_progress", "done", true, false, true) {
		t.Error("`done` es hecha")
	}
	unclean := PieceVerdict{IsPiece: true, ClaimSession: "s1"}
	if !DiscardsPiece(ReportInProgress, ReportClosed, unclean, true) ||
		DiscardsPiece(ReportInProgress, ReportClosed, unclean, false) ||
		DiscardsPiece(ReportInProgress, ReportResolved, unclean, true) ||
		DiscardsPiece(ReportClosed, ReportClosed, unclean, true) ||
		DiscardsPiece(ReportInProgress, ReportClosed, PieceVerdict{}, true) {
		t.Error("descartar es cerrar en persona una pieza sin veredicto limpio, y nada más")
	}
}

// El veredicto se lee del campo o, si no viene, de la línea con que empieza
// el informe del MCP. Roturas que atrapa: no leer el informe; leer cualquier
// «PASA» que salga en el texto; no aceptar minúsculas en el campo.
func TestAVerdictIsReadFromTheFieldOrTheReport(t *testing.T) {
	cases := []struct{ explicit, body, want string }{
		{"pasa", "", VerdictPass},
		{"FALLA", "**Veredicto: PASA**", VerdictFail},
		{"", "**Veredicto: PASA**\n\nTodo en verde.", VerdictPass},
		{"", "  **Veredicto: FALLA**", VerdictFail},
		{"", "El builder dijo que PASA.", ""},
		{"", "**Veredicto: listo**", ""},
		{"quizá", "**Veredicto: PASA**", ""},
	}
	for _, c := range cases {
		if got := VerdictOf(c.explicit, c.body); got != c.want {
			t.Errorf("VerdictOf(%q, %q) = %q, quería %q", c.explicit, c.body, got, c.want)
		}
	}
}

// La frase dice por qué. Roturas que atrapa: una frase fija que no distinga
// la falta de veredicto, un FALLA y un PASA de la misma sesión.
func TestTheRefusalSaysWhyThePieceIsNotClean(t *testing.T) {
	p := PieceVerdict{IsPiece: true, ClaimSession: "s1"}
	cases := []struct {
		v    *VerdictFacts
		to   ReportStatus
		want string
	}{
		{nil, ReportResolved, "cannot mark this piece done: it has no verdict yet — it needs a PASA from a session other than the one that claimed it"},
		{&VerdictFacts{Value: VerdictFail, Session: "s2"}, ReportClosed, "cannot close this piece: its last verdict is FALLA — it needs a PASA from a session other than the one that claimed it (only a person, in person, discards it without one)"},
		{&VerdictFacts{Value: VerdictPass, Session: "s1"}, ReportResolved, "cannot mark this piece done: its PASA came from the same session that claimed it — it needs a PASA from a session other than the one that claimed it"},
	}
	for _, c := range cases {
		p.Verdict = c.v
		if got := NeedsCleanVerdictReason(c.to, p); got != c.want {
			t.Errorf("%q", got)
		}
	}
}

// Qué puerta lo dice cuando no hay pieza. Roturas que atrapa: tapar con el
// presupuesto o el tope una pieza libre que otro está tomando (eso es
// `all-taken`); dar el tope antes que el presupuesto; y decirlo sin meta
// activa.
func TestTheBudgetAndTheCapOnlyAnswerWhenTheyAreWhatStops(t *testing.T) {
	cases := []struct {
		c    PieceCounts
		want NothingReadyReason
	}{
		{PieceCounts{ActiveGoals: 1, Pending: 2, BudgetSpent: 2}, GateBudgetSpent},
		{PieceCounts{ActiveGoals: 1, Pending: 2, AtCapacity: 2}, GateReviewerAtCapacity},
		{PieceCounts{ActiveGoals: 1, Pending: 3, BudgetSpent: 1, AtCapacity: 2}, GateBudgetSpent},
		{PieceCounts{ActiveGoals: 1, Pending: 3, Waiting: 1, Manual: 1, AtCapacity: 1}, GateReviewerAtCapacity},
		{PieceCounts{ActiveGoals: 1, Pending: 3, AtCapacity: 2}, ""},
		{PieceCounts{ActiveGoals: 1, Pending: 1}, ""},
		{PieceCounts{ActiveGoals: 0, BudgetSpent: 1, Pending: 1}, ""},
	}
	for _, c := range cases {
		if got := GateFor(c.c); got != c.want {
			t.Errorf("%+v: %q, quería %q", c.c, got, c.want)
		}
	}
}

// Un login de GitHub se guarda como lo compara GitHub. Roturas que atrapa: no
// quitar la @ o las mayúsculas; aceptar algo que no puede ser un login.
func TestAGitHubLoginIsStoredTheWayGitHubComparesIt(t *testing.T) {
	for raw, want := range map[string]string{" @Ana-GH ": "ana-gh", "bea": "bea", "": ""} {
		if got, err := NormalizeGitHubLogin(raw); err != nil || got != want {
			t.Errorf("%q → %q, %v; quería %q", raw, got, err, want)
		}
	}
	for _, bad := range []string{"ana gh", "-ana", "ana/gh", "a234567890123456789012345678901234567890"} {
		if _, err := NormalizeGitHubLogin(bad); err != ErrGitHubLoginInvalid {
			t.Errorf("%q no es un login y pasó", bad)
		}
	}
}
