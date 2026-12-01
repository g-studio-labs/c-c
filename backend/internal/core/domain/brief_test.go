package domain

import (
	"testing"
	"time"
)

// Las zonas en las que se prueba: la del equipo, Greenwich, y las dos que
// esconden fallos simétricos (UTC−6 y UTC+13), como `test:timezones` de la app.
var briefZones = []string{"UTC", "Etc/GMT+6", "Etc/GMT-13", "America/Mexico_City"}

func zone(t *testing.T, name string) *time.Location {
	t.Helper()
	loc, err := time.LoadLocation(name)
	if err != nil {
		t.Fatal(err)
	}
	return loc
}

// withLocal pone la zona del proceso, como si el servidor corriera en ella.
func withLocal(t *testing.T, loc *time.Location) {
	t.Helper()
	old := time.Local
	time.Local = loc
	t.Cleanup(func() { time.Local = old })
}

func dueLines(in BriefInputs, now time.Time, loc *time.Location) []BriefLine {
	day, _ := BriefDue(now, loc)
	return BuildBrief(in, day, loc).Due
}

// «Vence hoy» se decide con el **día** de dueAt (una fecha guardada como
// instante, a medianoche UTC) contra el día local de la persona. Roturas que
// atrapa: comparar instantes (en UTC+13 la tarea de hoy aún «no vence»), leer
// el día de dueAt en la zona de la persona o en la del servidor (al oeste de
// Greenwich vence un día antes).
func TestDueTodayIsTheDateNotTheInstant(t *testing.T) {
	dec2 := time.Date(2026, 12, 2, 0, 0, 0, 0, time.UTC)
	task := func(due time.Time) BriefInputs {
		return BriefInputs{Tasks: []BriefTask{{ID: "t1", OrgID: "o", Title: "Inventada", Status: ReportPending, DueAt: &due}}}
	}
	for _, server := range briefZones {
		withLocal(t, zone(t, server))

		// En UTC−6, el martes 1 a las 20:00 (ya es miércoles en UTC): lo
		// del miércoles 2 todavía no vence.
		minus6 := zone(t, "Etc/GMT+6")
		now := time.Date(2026, 12, 1, 20, 0, 0, 0, minus6)
		if got := dueLines(task(dec2), now, minus6); len(got) != 0 {
			t.Fatalf("servidor en %s: en UTC−6 el martes, lo del miércoles salió como vencido: %+v", server, got)
		}

		// En UTC+13, el miércoles 2 a las 08:00 (aún martes en UTC): lo del
		// miércoles vence hoy, sin pasar.
		plus13 := zone(t, "Etc/GMT-13")
		now = time.Date(2026, 12, 2, 8, 0, 0, 0, plus13)
		got := dueLines(task(dec2), now, plus13)
		if len(got) != 1 || got[0].Due != "2026-12-02" || got[0].Overdue {
			t.Fatalf("servidor en %s: en UTC+13 el miércoles, lo del miércoles no salió como «vence hoy»: %+v", server, got)
		}

		// Una fecha guardada a la medianoche de Ciudad de México (06:00 UTC)
		// sigue siendo del miércoles, y vence ese miércoles aunque el
		// instante aún no haya llegado.
		got = dueLines(task(dec2.Add(6*time.Hour)), now, plus13)
		if len(got) != 1 || got[0].Due != "2026-12-02" || got[0].Overdue {
			t.Fatalf("servidor en %s: una fecha guardada con hora no salió como «vence hoy»: %+v", server, got)
		}

		// Y lo del martes, ese mismo miércoles, ya pasó.
		got = dueLines(task(dec2.AddDate(0, 0, -1)), now, plus13)
		if len(got) != 1 || !got[0].Overdue {
			t.Fatalf("servidor en %s: lo de ayer no salió vencido: %+v", server, got)
		}
	}
}

// Roturas que atrapa: armar en fin de semana, antes de las ocho locales, o
// mirar la hora del servidor en vez de la de la persona.
func TestNoBriefOnWeekendsOrBeforeEight(t *testing.T) {
	for _, server := range briefZones {
		withLocal(t, zone(t, server))
		for _, z := range briefZones {
			loc := zone(t, z)
			cases := []struct {
				now  time.Time
				want bool
			}{
				{time.Date(2026, 12, 1, 7, 59, 0, 0, loc), false}, // martes antes de las 8
				{time.Date(2026, 12, 1, 8, 0, 0, 0, loc), true},   // martes a las 8
				{time.Date(2026, 12, 1, 23, 30, 0, 0, loc), true}, // martes noche
				{time.Date(2026, 12, 5, 9, 0, 0, 0, loc), false},  // sábado
				{time.Date(2026, 12, 6, 9, 0, 0, 0, loc), false},  // domingo
				{time.Date(2026, 12, 7, 8, 0, 0, 0, loc), true},   // lunes
			}
			for _, c := range cases {
				day, got := BriefDue(c.now.UTC(), loc)
				if got != c.want {
					t.Fatalf("servidor %s, persona %s, %s: toca=%v, quería %v", server, z, c.now, got, c.want)
				}
				if want := c.now.Format("2006-01-02"); DayString(day) != want {
					t.Fatalf("servidor %s, persona %s: el día es %s, quería %s", server, z, DayString(day), want)
				}
			}
		}
	}
}

// Un handoff está viejo con más de dos días hábiles; el fin de semana no
// cuenta. Roturas que atrapa: contar días naturales (el handoff del viernes
// saldría viejo el lunes), cambiar el umbral, o no caer a `updatedAt` cuando
// no hay handoff.
func TestAStaleHandoffCountsBusinessDays(t *testing.T) {
	loc := zone(t, "America/Mexico_City")
	tuesday := time.Date(2026, 12, 8, 9, 0, 0, 0, loc)
	at := func(y, m, d int) *time.Time { v := time.Date(y, time.Month(m), d, 18, 0, 0, 0, loc); return &v }
	in := BriefInputs{Tasks: []BriefTask{
		{ID: "fri", OrgID: "o", Status: ReportInProgress, HandoffAt: at(2026, 12, 4)},   // vie → lun, mar = 2
		{ID: "thu", OrgID: "o", Status: ReportInProgress, HandoffAt: at(2026, 12, 3)},   // jue → vie, lun, mar = 3
		{ID: "none", OrgID: "o", Status: ReportInProgress, UpdatedAt: *at(2026, 12, 1)}, // sin handoff, por updatedAt
		{ID: "open", OrgID: "o", Status: ReportPending, HandoffAt: at(2026, 11, 1)},     // no está en curso
	}}
	day, _ := BriefDue(tuesday, loc)
	got := map[string]bool{}
	for _, l := range BuildBrief(in, day, loc).StaleHandoff {
		got[l.TaskID] = true
	}
	if got["fri"] || !got["thu"] || !got["none"] || got["open"] || len(got) != 2 {
		t.Fatalf("handoffs viejos: %v; quería thu y none", got)
	}
}

// En sombra salen todos los pedidos abiertos; en `enforce`, sólo los de
// clase 3 y 4 (y los de antes de las clases). Roturas que atrapa: filtrar en
// sombra, no filtrar en enforce, o cortar en la clase equivocada.
func TestShadowShowsEveryOpenRequest(t *testing.T) {
	class := func(c int16) *int16 { return &c }
	reqs := func(org string) []BriefRequest {
		return []BriefRequest{
			{Code: org + "-1", OrgID: org, Class: class(1)}, {Code: org + "-2", OrgID: org, Class: class(2)},
			{Code: org + "-3", OrgID: org, Class: class(3)}, {Code: org + "-4", OrgID: org, Class: class(4)},
			{Code: org + "-old", OrgID: org},
		}
	}
	in := BriefInputs{PolicyModes: map[string]string{"sh": PolicyShadow, "off": PolicyOff, "en": PolicyEnforce}}
	for _, o := range []string{"sh", "off", "en"} {
		in.Requests = append(in.Requests, reqs(o)...)
	}
	got := map[string]bool{}
	for _, l := range BuildBrief(in, time.Date(2026, 12, 1, 0, 0, 0, 0, time.UTC), time.UTC).AwaitingMe {
		got[l.Code] = true
		if l.Link != RequestLink(l.Code) {
			t.Fatalf("la línea de un pedido lleva a su pedido: %+v", l)
		}
	}
	for _, o := range []string{"sh", "off"} {
		for _, c := range []string{"-1", "-2", "-3", "-4", "-old"} {
			if !got[o+c] {
				t.Fatalf("en %s falta el pedido %s: %v", o, o+c, got)
			}
		}
	}
	if got["en-1"] || got["en-2"] || !got["en-3"] || !got["en-4"] || !got["en-old"] {
		t.Fatalf("en enforce sólo salen las clases 3 y 4 (y las de antes): %v", got)
	}
}

// Al leer se vuelve a filtrar con las membresías de ese momento, y la cuenta
// es de lo filtrado, no de lo guardado; se enseñan 7 por apartado pero se
// cuentan todos. Roturas que atrapa: no refiltrar, contar antes de filtrar,
// o contar después de recortar.
func TestTheBriefIsFilteredAgainWhenRead(t *testing.T) {
	var s BriefSections
	for i := 0; i < 9; i++ {
		s.AwaitingMe = append(s.AwaitingMe, BriefLine{OrgID: "kept", Code: "k"})
	}
	s.AwaitingMe = append(s.AwaitingMe, BriefLine{OrgID: "left", Code: "gone"})
	s.Due = []BriefLine{{OrgID: "left", Title: "De la que se fue"}}

	v := s.VisibleTo(map[string]bool{"kept": true})
	if c := v.Counts(); c.AwaitingMe != 9 || c.Due != 0 {
		t.Fatalf("cuentas tras refiltrar: %+v", c)
	}
	capped := v.Capped()
	if len(capped.AwaitingMe) != BriefSectionCap || BriefSectionCap != 7 {
		t.Fatalf("se enseñan %d por apartado, quería 7", len(capped.AwaitingMe))
	}
	for _, l := range capped.AwaitingMe {
		if l.OrgID != "kept" {
			t.Fatalf("salió una línea de una organización que ya no es suya: %+v", l)
		}
	}
}

// Lo que espera en Basecamp: «mío» sólo si el hilo está enlazado a una tarea
// mía; el resto es del equipo, nunca «tuyo». Y el CI rojo es sólo el último
// run fallido. Roturas que atrapa: meter todos los hilos en «míos», o
// contar como rojo un run en curso o cancelado.
func TestThreadsAndRunsGoWhereTheyBelong(t *testing.T) {
	in := BriefInputs{
		Threads: []BriefThread{{OrgID: "o", Title: "Mío", Mine: true}, {OrgID: "o", Title: "Del equipo"}},
		Runs: []BriefRun{
			{OrgID: "o", Status: "completed", Conclusion: "failure", Repo: "a/b", Branch: "x", Workflow: "ci"},
			{OrgID: "o", Status: "completed", Conclusion: "cancelled"},
			{OrgID: "o", Status: "in_progress"},
			{OrgID: "o", Status: "completed", Conclusion: "success"},
		},
	}
	s := BuildBrief(in, time.Date(2026, 12, 1, 0, 0, 0, 0, time.UTC), time.UTC)
	if len(s.BasecampMine) != 1 || s.BasecampMine[0].Title != "Mío" || len(s.BasecampTeam) != 1 {
		t.Fatalf("hilos: míos %+v, del equipo %+v", s.BasecampMine, s.BasecampTeam)
	}
	if len(s.CIRed) != 1 {
		t.Fatalf("CI rojo: %+v", s.CIRed)
	}
}

// Una zona se guarda sólo si es IANA y existe; vacío la borra. Roturas que
// atrapa: aceptar cualquier texto (el armador caería a CDMX sin decirlo),
// aceptar «Local» (la zona del servidor), o no dejar borrarla.
func TestATimezoneMustBeIANA(t *testing.T) {
	for _, ok := range []string{"America/Bogota", "Etc/GMT-13", "UTC", " Europe/Madrid "} {
		if _, err := NormalizeTimezone(ok); err != nil {
			t.Fatalf("%q es válida: %v", ok, err)
		}
	}
	if got, err := NormalizeTimezone(" Europe/Madrid "); err != nil || got != "Europe/Madrid" {
		t.Fatalf("se guarda sin espacios: %q %v", got, err)
	}
	if got, err := NormalizeTimezone(""); err != nil || got != "" {
		t.Fatalf("vacía la borra: %q %v", got, err)
	}
	for _, bad := range []string{"Local", "CDMX", "GMT-6:00", "America/Atlantida", "../../etc/passwd"} {
		if _, err := NormalizeTimezone(bad); err != ErrTimezoneInvalid {
			t.Fatalf("%q no es una zona y pasó: %v", bad, err)
		}
	}
}
