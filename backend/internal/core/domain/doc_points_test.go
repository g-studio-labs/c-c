package domain

import (
	"fmt"
	"reflect"
	"strings"
	"testing"
	"time"
)

// Cuatro páginas de propuestas, con valores inventados, reducidas a su forma y
// marcadas como las marcaría el agente: una por cada manera de poner un punto.
const (
	pageClinic = `# Propuestas SEO · clinic-demo.example

## 1. Títulos

| # | Página | Hoy | Propuesta |
|---|---|---|---|
| [[1.1 aprobar]] | Inicio | Dra. Demo | Dra. Demo · Cirujano plástico en CDMX |
| [[1.2]] | Rinoplastia | Rinoplastia | Rinoplastia en CDMX \| Dra. Demo |

## 3. Imágenes

| # | Página | Hoy | Propuesta |
|---|---|---|---|
| [[3.1 aprobar]] | Portada | ![hoy](/api/v1/docs/d/attachments/a1/raw) | ![propuesta](/api/v1/docs/d/attachments/a2/raw) |

## 4. Preguntas para el doctor

- [[4.1 dato]] ¿La foto es el doctor? Si no, ¿cuál ponemos?
- [[4.2 aprobar]] ¿El logo es el oficial y se puede usar?
  Lo tomamos de la página de contacto.
`

	pageFilter = `# Oferta Filtro Demo

## 1. Título de la portada [[1 elegir:A,B]]

A: Instala tu filtro en un día
B: Filtro Demo, agua limpia en tu casa

## 2. Descripción [[2 elegir:A,B,C]]

A: Primera
B: Segunda
C: Tercera

### Notas del punto 2

Texto que cuelga del 2.

## 3. Garantía [[3 aprobar]]

Cinco años de garantía.
`

	pageHouse = `# Casa Demo

**Garrafón en portada** [[garrafon-portada]] Cambiar la foto del garrafón por la de la casa.

Texto suelto sin punto.

[[casa-1 dato]] Qué nombre de colonia usamos en la descripción.
`

	pageSyrup = `# Jarabe Demo

## Títulos

1. [[t1 aprobar]] Jarabe Demo · jarabe para la gripa
2. [[t2 elegir:hoy,nuevo]] Jarabe D · antigripal

| Imagen | Estado |
|--|--|
| [[i1 aprobar]] | Pendiente |

> [[q1 dato]] ¿Cuál es el precio vigente?
`
)

func pointShape(points []DocPoint) []string {
	out := []string{}
	for _, p := range points {
		out = append(out, p.ID+":"+p.Block)
	}
	return out
}

func TestEveryMarkerOfTheFourDemoPagesIsFound(t *testing.T) {
	cases := []struct {
		name string
		body string
		want []string
	}{
		{"clinic", pageClinic, []string{
			"1.1:row", "1.2:row", "3.1:row", "4.1:item", "4.2:item",
		}},
		{"filter", pageFilter, []string{
			"1:heading", "2:heading", "3:heading",
		}},
		{"house", pageHouse, []string{
			"garrafon-portada:paragraph", "casa-1:paragraph",
		}},
		{"syrup", pageSyrup, []string{
			"t1:item", "t2:item", "i1:row", "q1:paragraph",
		}},
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			points, warnings := ParsePoints(c.body)
			if got := pointShape(points); !reflect.DeepEqual(got, c.want) {
				t.Errorf("puntos = %v, quería %v", got, c.want)
			}
			if len(warnings) != 0 {
				t.Errorf("avisos inesperados: %v", warnings)
			}
		})
	}
}

func TestEachBlockGivesItsTextWithoutTheMarker(t *testing.T) {
	points, _ := ParsePoints(pageClinic + "\n" + pageFilter)
	text := map[string]string{}
	for _, p := range points {
		text[p.ID] = p.Text
	}
	checks := map[string]string{
		"1.2": "Rinoplastia | Rinoplastia | Rinoplastia en CDMX | Dra. Demo",
		"4.2": "¿El logo es el oficial y se puede usar? Lo tomamos de la página de contacto.",
		"1":   "1. Título de la portada A: Instala tu filtro en un día B: Filtro Demo, agua limpia en tu casa",
	}
	for id, w := range checks {
		if text[id] != w {
			t.Errorf("texto de %s = %q, quería %q", id, text[id], w)
		}
	}
	// El título 2 cubre su sección entera, subtítulos incluidos, y no llega al 3.
	if !strings.Contains(text["2"], "Texto que cuelga del 2.") || strings.Contains(text["2"], "Cinco años") {
		t.Errorf("la sección del título 2 = %q", text["2"])
	}
}

func TestAnEscapedMarkerIsTheSameMarker(t *testing.T) {
	plain := "| [[1.1 elegir:A,B]] | Inicio |\n- [[4.1 dato]] Pregunta\n\n## Título [[7]]\n"
	escaped := strings.NewReplacer("[[", `\[\[`, "]]", `\]\]`).Replace(plain)
	if plain == escaped {
		t.Fatal("la prueba no escapó nada")
	}
	a, aw := ParsePoints(plain)
	b, bw := ParsePoints(escaped)
	if len(a) != 3 || !reflect.DeepEqual(a, b) || len(aw)+len(bw) != 0 {
		t.Errorf("escapado y sin escapar deben dar lo mismo\nplano: %+v %v\nescapado: %+v %v", a, aw, b, bw)
	}
}

func TestAMarkerInsideCodeIsText(t *testing.T) {
	body := "```\n[[1.1]] dentro de una valla\n```\n\n~~~\n[[1.2]]\n~~~\n\nUsa `[[1.3]]` así.\n\nY este sí [[1.4]].\n"
	points, warnings := ParsePoints(body)
	if got := pointShape(points); !reflect.DeepEqual(got, []string{"1.4:paragraph"}) || len(warnings) != 0 {
		t.Errorf("puntos = %v avisos = %v", got, warnings)
	}
	// El código en línea se queda en el texto del punto.
	points, _ = ParsePoints("Usa `[[1.3]]` y [[1.4]].")
	if len(points) != 1 || points[0].Text != "Usa `[[1.3]]` y ." {
		t.Errorf("texto = %+v", points)
	}
}

func TestTheMarkerIsNotPartOfThePointText(t *testing.T) {
	a, _ := ParsePoints("- [[2.1 aprobar]] Cambiar el título")
	b, _ := ParsePoints("- [[2.1 dato]]   Cambiar   el título")
	c, _ := ParsePoints("- [[9.9 aprobar]] Cambiar el título\n")
	d, _ := ParsePoints("- [[2.1 aprobar]] Cambiar otro título")
	if len(a) != 1 || len(b) != 1 || len(c) != 1 || len(d) != 1 {
		t.Fatalf("no salió un punto en cada una: %v %v %v %v", a, b, c, d)
	}
	if a[0].Text != "Cambiar el título" || strings.Contains(a[0].Text, "[[") {
		t.Errorf("el texto lleva el marcador: %q", a[0].Text)
	}
	if a[0].Hash != b[0].Hash || a[0].Hash != c[0].Hash {
		t.Error("el hash cambió por el tipo, el id o los espacios, no por el texto")
	}
	if a[0].Hash == d[0].Hash {
		t.Error("el hash no cambió al cambiar el texto")
	}
	if a[0].Hash != PointHash("Cambiar el título") {
		t.Error("el hash no es PointHash del texto")
	}
	if PointHash("Cambiar   el\ttítulo ") != a[0].Hash {
		t.Error("PointHash no colapsa los espacios")
	}
}

func TestBadKindsAndOptionsWarnInsteadOfGuessing(t *testing.T) {
	nine := "elegir:" + strings.Join(strings.Fields("a b c d e f g h i"), ",")
	cases := []struct {
		name, marker, warn string
	}{
		{"un tipo que no existe", "[[1 aprobado]]", PointWarnBadKind},
		{"un alias en inglés", "[[1 approve]]", PointWarnBadKind},
		{"una sola opción", "[[1 elegir:A]]", PointWarnBadOptions},
		{"nueve opciones", "[[1 " + nine + "]]", PointWarnBadOptions},
		{"una opción vacía", "[[1 elegir:A,,B]]", PointWarnBadOptions},
		{"opciones repetidas", "[[1 elegir:A,A]]", PointWarnBadOptions},
		{"una opción con espacio", "[[1 elegir:A b,C]]", PointWarnBadOptions},
		{"elegir sin dos puntos", "[[1 elegir]]", PointWarnBadKind},
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			points, warnings := ParsePoints("- " + c.marker + " texto")
			if len(points) != 0 {
				t.Errorf("registró un punto que no entendió: %+v", points)
			}
			if !reflect.DeepEqual(warnings, []PointWarning{{ID: "1", Kind: c.warn}}) {
				t.Errorf("avisos = %v, quería %s", warnings, c.warn)
			}
		})
	}
	// Ocho opciones es el tope y vale.
	eight := "elegir:" + strings.Join(strings.Fields("a b c d e f g h"), ",")
	points, warnings := ParsePoints("- [[1 " + eight + "]] texto")
	if len(points) != 1 || len(points[0].Options) != 8 || len(warnings) != 0 {
		t.Errorf("ocho opciones: %+v %v", points, warnings)
	}
}

func TestAnIDWithAnUnderscoreOrJunkIsNotAMarker(t *testing.T) {
	for _, body := range []string{"[[a_b]] texto", `[[a\_b]] texto`, "[[ ]] texto", "[[" + strings.Repeat("9", 21) + "]]", "[[.5]]"} {
		points, warnings := ParsePoints(body)
		if len(points) != 0 || len(warnings) != 0 {
			t.Errorf("%q: puntos %v avisos %v", body, points, warnings)
		}
	}
	points, _ := ParsePoints("[[" + strings.Repeat("9", 20) + "]] texto")
	if len(points) != 1 {
		t.Error("un id de 20 caracteres es el tope y vale")
	}
}

func TestADuplicateOrASecondMarkerInABlockIsIgnoredWithAWarning(t *testing.T) {
	body := "- [[1 aprobar]] uno\n- [[1 dato]] repetido\n\n| [[2]] [[3]] | celda |\n\nPárrafo [[4]]\ncontinúa [[5]]\n"
	points, warnings := ParsePoints(body)
	if got := pointShape(points); !reflect.DeepEqual(got, []string{"1:item", "2:row", "4:paragraph"}) {
		t.Errorf("puntos = %v", got)
	}
	want := []PointWarning{
		{ID: "1", Kind: PointWarnDuplicate},
		{ID: "3", Kind: PointWarnSecondInBlock},
		{ID: "5", Kind: PointWarnSecondInBlock},
	}
	if !reflect.DeepEqual(warnings, want) {
		t.Errorf("avisos = %v", warnings)
	}
	if points[0].Kind != PointKindApprove {
		t.Errorf("el repetido pisó al primero: %+v", points[0])
	}
}

func TestPointKindsAndOptionsAreParsed(t *testing.T) {
	points, _ := ParsePoints("- [[a]] x\n- [[b dato]] y\n- [[c elegir:A,B-2]] z\n")
	got := fmt.Sprintf("%s %s|%s %v|%s %v", points[0].Kind, points[0].Options, points[1].Kind, points[1].Options, points[2].Kind, points[2].Options)
	if got != "aprobar []|dato []|elegir [A B-2]" {
		t.Errorf("got %s", got)
	}
}

func TestTheTextOfAPointIsOneLineAndClipped(t *testing.T) {
	long := strings.Repeat("palabra ", 400)
	points, _ := ParsePoints("## T [[1]]\n\n" + long + "\n\nsegundo\npárrafo\n")
	if len(points) != 1 {
		t.Fatalf("puntos = %+v", points)
	}
	if n := len([]rune(points[0].Text)); n > maxPointTextRunes || n < maxPointTextRunes-10 {
		t.Errorf("largo = %d", n)
	}
	if strings.ContainsAny(points[0].Text, "\n\t") || strings.Contains(points[0].Text, "  ") {
		t.Error("el texto no es una línea")
	}
}

// docPointsContract es lo que lee el core en Rust (`core/tests/fixtures/doc_points.json`):
// cada caso con su cuerpo y lo que el parser de Go saca de él. El parser de
// Rust tiene que dar lo mismo.
func docPointsContract() map[string]any {
	nine := "elegir:" + strings.Join(strings.Fields("a b c d e f g h i"), ",")
	bodies := []struct{ name, body string }{
		{"clinic", pageClinic},
		{"filter", pageFilter},
		{"house", pageHouse},
		{"syrup", pageSyrup},
		{"escaped", `| \[\[1.1 elegir:A,B\]\] | Inicio |` + "\n" + `- \[\[4.1 dato\]\] Pregunta`},
		// Lo que el editor web (tiptap-markdown) guarda de verdad al abrir y
		// guardar una página con puntos: escapa los corchetes y el `#` de la
		// cabecera. Lo saca `saved-by-the-editor.test.ts` de la app, que lo
		// compara con este cuerpo.
		{"saved_by_the_web_editor", "## Títulos\n\n| \\# | Página | Hoy |\n| --- | --- | --- |\n| \\[\\[1.1 aprobar\\]\\] | Inicio | Dra. Demo |\n| \\[\\[1.2 elegir:A,B\\]\\] | Otra | X |\n\n- \\[\\[4.1 dato\\]\\] ¿La foto es el doctor?\n- \\[\\[4.2\\]\\] ¿El logo es oficial?\n\n## 3. Título \\[\\[3\\]\\]\n\nTexto del punto.\n\nUn párrafo \\[\\[5 aprobar\\]\\] suelto con `[[9]]` en código."},
		// El `\s` de Go es sólo ASCII: un espacio de no separar es parte del id,
		// que entonces no vale, y no hay punto ni aviso.
		{"non_breaking_space_is_not_a_separator", "- [[1\u00a0aprobar]] texto"},
		{"crlf_body", "- [[1]] uno\r\n- [[2 aprobar]] dos\r\n\r\n| [[3]] | celda |\r\n"},
		{"form_feed_separates_id_and_kind", "- [[1\faprobar]] texto"},
		{"carriage_return_separates_id_and_kind", "- [[2\raprobar]] texto"},
		{"form_feed_after_the_bullet", "-\f[[3]] texto"},
		{"carriage_return_after_the_bullet", "1.\r[[4]] texto"},
		{"plus_bullet", "+ [[1]] texto con más"},
		{"seven_hashes_is_not_a_heading", "####### [[2]] no es título\n\n###### [[3]] sí lo es"},
		{"tilde_fence", "~~~\n[[1]] dentro de la valla\n~~~\n\n- [[2]] fuera"},
		{"separator_without_dashes", "| a | b |\n|:|:|\n| [[1]] | celda |"},
		{"tab_continuation", "- [[1]] primera línea\n\tcontinúa con tabulador\n- [[2]] otra"},
		{"fence_inside_a_heading_section", "## Título [[3]]\n\nTexto\n\n```\ncódigo\n# no es título\n```\n\nDespués"},
		{"kind_with_trailing_blanks", "- [[4 dato ]] texto"},
		{"inside_code", "```\n[[1.1]] valla\n```\n\nUsa `[[1.2]]` así y [[1.3]]."},
		{"two_in_one_block", "| [[2]] [[3]] | celda |\n\n- [[4]] uno\n- [[4 dato]] repetido"},
		{"one_option", "- [[1 elegir:A]] texto"},
		{"nine_options", "- [[1 " + nine + "]] texto"},
		{"id_with_underscore", "- [[a_b]] texto"},
		{"bad_kind", "- [[1 aprobado]] texto"},
		{"pipe_at_the_edge_of_a_cell", `| [[1]] | a \| | b |`},
		{"long_text_is_clipped", "- [[1]] " + strings.Repeat("abc ", 400)},
		{"ten_digit_number_is_not_a_list", "1234567890. [[2]] texto"},
	}
	type tcase struct {
		Name     string         `json:"name"`
		Body     string         `json:"body"`
		Points   []DocPoint     `json:"points"`
		Warnings []PointWarning `json:"warnings"`
	}
	cases := make([]tcase, 0, len(bodies))
	for _, b := range bodies {
		points, warnings := ParsePoints(b.body)
		cases = append(cases, tcase{b.name, b.body, points, warnings})
	}
	return map[string]any{"cases": cases}
}

// docPointWireContract: lo que el core lee de las respuestas, con **todos los
// campos puestos** (command-and-control-577, P6). Valores inventados.
func docPointWireContract() map[string]any {
	at := time.Date(2026, 11, 20, 10, 0, 0, 0, time.UTC)
	target, verdict, choice, amended, body, status := "docs/guide.md#install", "approve", "B", "Nuevo texto", "Un comentario", "applied"
	taskID := "t1"
	consensus := PointConsensus{
		State:   ConsensusDisagreement,
		Votes:   []ConsensusVote{{Name: "Ana", Verdict: VerdictApprove}, {Name: "Beto", Choice: "B"}},
		Counts:  map[string]int{"A": 1, "B": 2, "reject": 1},
		Amended: []ConsensusAmend{{Name: "Ana", Text: "Nuevo texto"}},
	}
	files := []PointAttachment{
		{FileName: "foto.png", ContentType: "image/png", Bytes: 2048, URL: "/api/v1/doc-point-messages/m1/attachments/0"},
		{FileName: "plano.pdf", ContentType: "application/pdf", Bytes: 4096, URL: "/api/v1/doc-point-messages/m1/attachments/1"},
	}
	attachment := &files[0]
	member := MemberPointMessage{
		ID: "m1", Seq: 7, Kind: PointMsgMessage,
		Author:  PointAuthor{Name: "Ana", External: true, Verified: false, ViaAgent: false, Audience: "Equipo de ejemplo"},
		Verdict: &verdict, Choice: &choice, AmendedText: &amended, Body: &body, Status: &status,
		Attachment: attachment, Attachments: files, BaseHashStale: true, Stale: true, CreatedAt: at,
	}
	points := MemberPoints{
		Points: []MemberPoint{{
			ID: "1.1", Kind: PointKindChoose, Options: []string{"A", "B"}, Text: "Título", Target: &target,
			Status: PointApplied, StatusNote: "hecho", AppliedSHA: "abc123", StatusAt: &at, Retired: true, Stale: true, Pending: true,
			Consensus: consensus, Messages: []MemberPointMessage{member},
		}},
		General: []MemberPointMessage{member},
		Cursor:  7,
	}
	share := DocShareResponse{
		ID: "s1", PageID: "p1", ExpiresAt: at, CreatedBy: "u1", CreatedByName: "Ana Ruiz", Link: "s1.firma",
		Mode: DocShareModeRespond, Roster: []string{"Ana", "Beto"}, Audience: "Equipo de ejemplo", Sees: DocShareSeesPage, TaskID: &taskID,
		DocShareCounts: DocShareCounts{ResponseCount: 3, ResponderCount: 2, LastResponseAt: &at},
	}
	return map[string]any{
		"points": points,
		"wait":   PointWait{New: true, Points: &points},
		"share":  share,
		"orgShare": OrgDocShareResponse{
			ID: "s1", PageID: "p1", PageTitle: "Propuesta", DocKind: "list", OwnerID: "l1", OwnerName: "App",
			SpaceID: "e1", SpaceName: "Producto", ExpiresAt: at, CreatedBy: "u1", CreatedByName: "Ana Ruiz",
			Mode: DocShareModeRespond, Audience: "Equipo de ejemplo", Sees: DocShareSeesLink, Link: "s1.firma", Roster: []string{"Ana", "Beto"},
			DocShareCounts: DocShareCounts{ResponseCount: 3, ResponderCount: 2, LastResponseAt: &at},
		},
		"publicPoint": PublicPoint{
			ID: "1.1", Kind: PointKindChoose, Options: []string{"A", "B"}, Text: "Título", Status: PointStateAnswered,
			StatusNote: "nota", StatusAt: &at, Retired: true, Consensus: consensus,
		},
	}
}
