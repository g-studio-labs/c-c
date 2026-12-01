package domain

import "testing"

func sp(s string) *string { return &s }

func pointErrorCode(err error) string {
	if pe, ok := AsPointError(err); ok {
		return pe.Code
	}
	return ""
}

// Cada tipo de punto admite sólo lo suyo, comprobado en el servidor (D4).
//
// Roturas que atrapa: aceptar una opción en un `aprobar`; «con este texto»
// con un no; una opción que no está entre las del marcador; un adjunto en el
// comentario general; un voto en el comentario general; y, desde P13, negar
// un fichero en un punto de aprobar o de elegir («súbanla aquí»).
func TestEachKindTakesOnlyItsFields(t *testing.T) {
	approve := &DocPagePoint{Kind: PointKindApprove}
	choose := &DocPagePoint{Kind: PointKindChoose, Options: []string{"A", "B"}}
	data := &DocPagePoint{Kind: PointKindData}
	cases := []struct {
		name  string
		a     PointAnswer
		pt    *DocPagePoint
		file  bool
		error string
	}{
		{"choice on approve", PointAnswer{Choice: sp("A")}, approve, false, PointErrFieldNotAllowed},
		{"amended with reject", PointAnswer{Verdict: sp("reject"), AmendedText: sp("x")}, approve, false, PointErrFieldNotAllowed},
		{"amended without verdict", PointAnswer{AmendedText: sp("x")}, approve, false, PointErrFieldNotAllowed},
		{"a strange verdict", PointAnswer{Verdict: sp("maybe")}, approve, false, PointErrFieldNotAllowed},
		{"choice not among the options", PointAnswer{Choice: sp("C")}, choose, false, PointErrFieldNotAllowed},
		{"approve on choose", PointAnswer{Verdict: sp("approve")}, choose, false, PointErrFieldNotAllowed},
		{"choice and reject", PointAnswer{Choice: sp("A"), Verdict: sp("reject")}, choose, false, PointErrFieldNotAllowed},
		{"verdict on data", PointAnswer{Verdict: sp("approve")}, data, false, PointErrFieldNotAllowed},
		{"vote on the general comment", PointAnswer{Verdict: sp("approve")}, nil, false, PointErrFieldNotAllowed},
		{"file on the general comment", PointAnswer{Body: sp("x")}, nil, true, PointErrFieldNotAllowed},
		{"nothing", PointAnswer{Body: sp("   ")}, data, false, PointErrEmpty},

		{"yes", PointAnswer{Verdict: sp("approve")}, approve, false, ""},
		{"yes with this text", PointAnswer{Verdict: sp("approve"), AmendedText: sp("Otro título")}, approve, false, ""},
		{"no with a comment", PointAnswer{Verdict: sp("reject"), Body: sp("no me gusta")}, approve, false, ""},
		{"a comment alone", PointAnswer{Body: sp("¿y esto?")}, approve, false, ""},
		{"an option", PointAnswer{Choice: sp("B")}, choose, false, ""},
		{"an option with this text", PointAnswer{Choice: sp("B"), AmendedText: sp("B, pero en azul")}, choose, false, ""},
		{"none", PointAnswer{Verdict: sp("reject")}, choose, false, ""},
		{"a text", PointAnswer{Body: sp("la del faro")}, data, false, ""},
		{"a file", PointAnswer{}, data, true, ""},
		{"a yes with a file", PointAnswer{Verdict: sp("approve")}, approve, true, ""},
		{"a file alone on approve", PointAnswer{}, approve, true, ""},
		{"an option with a file", PointAnswer{Choice: sp("A")}, choose, true, ""},
		{"the general comment", PointAnswer{Body: sp("gracias")}, nil, false, ""},
	}
	for _, c := range cases {
		c.a.Name = "Ana"
		_, err := NormalizeAnswer(c.a, c.pt, c.file)
		if got := pointErrorCode(err); got != c.error {
			t.Errorf("%s: got %q (%v), want %q", c.name, got, err, c.error)
		}
	}
	if _, err := NormalizeAnswer(PointAnswer{Body: sp("x"), Name: " \n "}, data, false); pointErrorCode(err) != PointErrName {
		t.Errorf("an answer without a name: %v", err)
	}
}

func outside(who, name string, verdict, choice, amended, body *string) DocPointMessage {
	return DocPointMessage{ResponderID: &who, NameAtTime: name, Verdict: verdict, Choice: choice,
		AmendedText: amended, Body: body, Kind: PointMsgMessage}
}

// El consenso: el último voto de cada quien, y nunca «aprobado» con un no.
//
// Roturas que atrapa: contar todos los votos y no el último de cada quien;
// llamar aprobado a un desacuerdo; dejar que vote un miembro; un `elegir`
// con dos opciones distintas como acuerdo.
func TestTheConsensusIsTheLastVoteOfEachAndNeverHidesADisagreement(t *testing.T) {
	member := "u-1"
	team := DocPointMessage{AuthorUserID: &member, NameAtTime: "Jose", Verdict: sp("reject"), Kind: PointMsgMessage}

	c := Consensus(PointKindApprove, []DocPointMessage{
		outside("r1", "Ana", sp("approve"), nil, nil, nil),
		outside("r2", "Pato", sp("reject"), nil, nil, nil),
	})
	if c.State != ConsensusDisagreement || len(c.Votes) != 2 {
		t.Errorf("Ana yes, Pato no: %+v", c)
	}
	c = Consensus(PointKindApprove, []DocPointMessage{
		outside("r2", "Pato", sp("reject"), nil, nil, nil),
		outside("r1", "Ana", sp("approve"), nil, sp("Otro texto"), nil),
		outside("r2", "Pato", sp("approve"), nil, nil, nil),
		team,
	})
	if c.State != ConsensusApproved || len(c.Votes) != 2 || len(c.Amended) != 1 || c.Amended[0].Text != "Otro texto" {
		t.Errorf("Pato changes to yes, the team does not vote: %+v", c)
	}
	if c := Consensus(PointKindApprove, []DocPointMessage{team, outside("r1", "Ana", nil, nil, nil, sp("pregunta"))}); c.State != ConsensusNone {
		t.Errorf("a comment and a member are not votes: %+v", c)
	}
	if c := Consensus(PointKindApprove, []DocPointMessage{outside("r1", "Ana", sp("reject"), nil, nil, nil)}); c.State != ConsensusRejected {
		t.Errorf("only a no: %+v", c)
	}

	c = Consensus(PointKindChoose, []DocPointMessage{
		outside("r1", "Ana", nil, sp("A"), nil, nil),
		outside("r2", "Pato", nil, sp("B"), nil, nil),
	})
	if c.State != ConsensusDisagreement || c.Counts["A"] != 1 || c.Counts["B"] != 1 {
		t.Errorf("A and B: %+v", c)
	}
	c = Consensus(PointKindChoose, []DocPointMessage{
		outside("r1", "Ana", nil, sp("A"), nil, nil),
		outside("r2", "Pato", nil, sp("A"), nil, nil),
	})
	if c.State != ConsensusAgreement || c.Counts["A"] != 2 {
		t.Errorf("A and A: %+v", c)
	}
	if c := Consensus(PointKindChoose, []DocPointMessage{
		outside("r1", "Ana", nil, sp("A"), nil, nil), outside("r2", "Pato", sp("reject"), nil, nil, nil),
	}); c.State != ConsensusDisagreement {
		t.Errorf("A and none: %+v", c)
	}

	if c := Consensus(PointKindData, []DocPointMessage{outside("r1", "Ana", nil, nil, nil, sp("la del faro"))}); c.State != ConsensusAnswered {
		t.Errorf("a data answer: %+v", c)
	}
	if c := Consensus(PointKindData, []DocPointMessage{{AuthorUserID: &member, Body: sp("x")}}); c.State != ConsensusNone {
		t.Errorf("a member's text does not answer a data point: %+v", c)
	}
}

// Un nombre de fuera no se disfraza de otro con caracteres de formato: el
// U+202E da la vuelta a lo que sigue y el U+200B no se ve. En el cuerpo el
// U+200D se queda, porque une los emoji compuestos.
func TestANameLosesFormatCharacters(t *testing.T) {
	for in, want := range map[string]string{
		"Ana‮":      "Ana",
		"A​na":      "Ana",
		"⁦Pato⁩":    "Pato",
		"Dr.​ ​Ana": "Dr. Ana",
	} {
		if got := CleanName(in); got != want {
			t.Errorf("CleanName(%q) = %q, want %q", in, got, want)
		}
	}
	family := "👨‍👩‍👧"
	if got := CleanText(family); got != family {
		t.Errorf("CleanText broke a joined emoji: %q", got)
	}
}
