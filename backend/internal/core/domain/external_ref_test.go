package domain

import (
	"reflect"
	"strings"
	"testing"
)

// Los ids, cuentas y repos de estas pruebas son inventados.

func refKeys(refs []ExternalRef) []string {
	out := []string{}
	for _, r := range refs {
		out = append(out, r.Key)
	}
	return out
}

func TestExtractExternalRefs(t *testing.T) {
	cases := []struct {
		name string
		text string
		want []string
	}{
		{"to-do de Basecamp",
			"ver https://3.basecamp.com/1111111/buckets/2222222/todos/90000001 para eso",
			[]string{"basecamp:90000001"}},
		{"mensaje de Basecamp",
			"https://3.basecamp.com/1111111/buckets/2222222/messages/90000002",
			[]string{"basecamp:90000002"}},
		{"comentario dentro de un to-do: cita las dos cosas",
			"https://3.basecamp.com/1111111/buckets/2222222/todos/90000001#__recording_90000003",
			[]string{"basecamp:90000001", "basecamp:90000003"}},
		{"tarjeta de un tablero",
			"https://3.basecamp.com/1111111/buckets/2222222/card_tables/cards/90000004",
			[]string{"basecamp:90000004"}},
		{"barra final y query string",
			"[el to-do](https://3.basecamp.com/1111111/buckets/2222222/todos/90000005/?foo=bar) y https://3.basecamp.com/1111111/buckets/2222222/uploads/90000006?x=1.",
			[]string{"basecamp:90000005", "basecamp:90000006"}},
		{"la API de Basecamp",
			"https://3.basecampapi.com/1111111/buckets/2222222/todos/90000007.json",
			[]string{"basecamp:90000007"}},
		{"número suelto",
			"el to-do 90000008 sigue abierto (y #90000009 también)",
			[]string{"number:90000008", "number:90000009"}},
		{"PR, issue y commit de GitHub",
			"https://github.com/Acme-Labs/Widget/pull/12 https://github.com/acme-labs/widget/issues/7 https://github.com/acme-labs/widget/commit/ABCDEF1234567",
			[]string{"github:acme-labs/widget#12", "github:acme-labs/widget#7", "github:acme-labs/widget@abcdef1234567"}},
		{"commit dentro de una PR",
			"https://github.com/acme-labs/widget/pull/12/commits/abcdef1",
			[]string{"github:acme-labs/widget@abcdef1"}},
		{"clave de Jira, suelta y en su URL",
			"WIDGET-165 y https://acme.atlassian.net/browse/WIDGET-166",
			[]string{"jira:WIDGET-165", "jira:WIDGET-166"}},
		{"una URL de otro host no cuenta aunque se parezca",
			"https://example.com/1111111/buckets/2222222/todos/90000010 https://gitlab.com/acme/widget/pull/3",
			[]string{}},
		{"el número de cuenta de una URL no es un número suelto",
			"https://example.com/cuentas/90000011/x?id=90000014",
			[]string{}},
		{"lo que no es un número suelto",
			"v1.123456789 2026-11-30 12345678-aaaa-bbbb-cccc-dddddddddddd +5255123456789 file_12345678 1234567 3.14159265358 ruta/12345678",
			[]string{}},
		{"repetido, una vez",
			"https://3.basecamp.com/1/buckets/2/todos/90000012 y otra https://3.basecamp.com/1/buckets/2/todos/90000012",
			[]string{"basecamp:90000012"}},
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			got := refKeys(ExtractExternalRefs(c.text))
			if !reflect.DeepEqual(got, c.want) {
				t.Errorf("got %v, want %v", got, c.want)
			}
		})
	}
}

// La URL y el número suelto se buscan por el mismo id: es lo que hace que no
// haga falta una convención para citar.
func TestABasecampURLAndItsBareNumberShareTheID(t *testing.T) {
	url := ExtractExternalRefs("https://3.basecamp.com/1/buckets/2/todos/90000013")
	bare := ExtractExternalRefs("90000013")
	if len(url) != 1 || len(bare) != 1 || url[0].ExtID != "90000013" || bare[0].ExtID != url[0].ExtID {
		t.Fatalf("url %+v, bare %+v", url, bare)
	}
}

func TestExternalRefsAreCapped(t *testing.T) {
	var b strings.Builder
	for i := 0; i < MaxExternalRefs+20; i++ {
		b.WriteString(" 9")
		b.WriteString(strings.Repeat("0", 6))
		b.WriteString(string(rune('0' + i/10)))
		b.WriteString(string(rune('0' + i%10)))
	}
	if got := len(ExtractExternalRefs(b.String())); got != MaxExternalRefs {
		t.Fatalf("tope %d, salieron %d", MaxExternalRefs, got)
	}
}

func TestParseRefQuery(t *testing.T) {
	cases := []struct {
		name string
		q    string
		want []RefQuery
		ok   bool
	}{
		{"URL de un to-do", "https://3.basecamp.com/1/buckets/2/todos/90000001",
			[]RefQuery{{Key: "basecamp:90000001", ExtID: "90000001"}}, true},
		{"URL con comentario", "https://3.basecamp.com/1/buckets/2/todos/90000001#__recording_90000003",
			[]RefQuery{{Key: "basecamp:90000001", ExtID: "90000001"}, {Key: "basecamp:90000003", ExtID: "90000003"}}, true},
		{"varios ids hacen OR", "90000001 90000002, #90000003",
			[]RefQuery{{ExtID: "90000001"}, {ExtID: "90000002"}, {ExtID: "90000003"}}, true},
		{"sha", "ABCDEF1", []RefQuery{{ExtID: "abcdef1", Prefix: true}}, true},
		{"commit", "https://github.com/acme-labs/widget/commit/abcdef1234",
			[]RefQuery{{Key: "github:acme-labs/widget@abcdef1234", ExtID: "abcdef1234", Prefix: true}}, true},
		{"PR", "https://github.com/acme-labs/widget/pull/12", []RefQuery{{Key: "github:acme-labs/widget#12"}}, true},
		{"Jira", "WIDGET-165", []RefQuery{{Key: "jira:WIDGET-165"}}, true},
		{"una ref de cac no es de fuera", "widget-165", nil, false},
		{"URL de proveedor desconocido", "https://example.com/todos/90000001", nil, false},
		{"palabras", "despliegue 90000001", nil, false},
		{"número corto", "1234567", nil, false},
		{"palabra hexadecimal sin cifras", "deadbeef", nil, false},
		{"vacía", "  ", nil, false},
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			got, ok := ParseRefQuery(c.q)
			if ok != c.ok || !reflect.DeepEqual(got, c.want) {
				t.Errorf("got %+v %v, want %+v %v", got, ok, c.want, c.ok)
			}
		})
	}
}

// Una URL de GitHub con un dueño o un repo más largos de lo que GitHub deja
// no es una ref, y ninguna ref pasa de sus columnas (revisión de la 595).
//
// Roturas que atrapa: quitar el tope del dueño o del repo en el regex, o
// quitar la comprobación de las columnas.
func TestAGitHubURLLongerThanGitHubAllowsIsNotARef(t *testing.T) {
	owner39, repo100 := strings.Repeat("o", 39), strings.Repeat("r", 100)
	if got := refKeys(ExtractExternalRefs("https://github.com/" + owner39 + "/" + repo100 + "/pull/1")); len(got) != 1 {
		t.Errorf("39 y 100 son los topes de GitHub y valen: %v", got)
	}
	for _, u := range []string{
		"https://github.com/" + strings.Repeat("o", 40) + "/widget/pull/1",
		"https://github.com/acme/" + strings.Repeat("r", 101) + "/commit/abcdef1",
		"https://github.com/" + strings.Repeat("x", 250) + "/x/pull/1",
	} {
		if got := refKeys(ExtractExternalRefs(u)); len(got) != 0 {
			t.Errorf("%d letras no son un repo de GitHub: %v", len(u), got)
		}
	}
	if (ExternalRef{Key: strings.Repeat("k", MaxRefKeyLen+1)}).Fits() ||
		(ExternalRef{Key: "k", ExtID: strings.Repeat("1", MaxRefExtIDLen+1)}).Fits() ||
		!(ExternalRef{Key: strings.Repeat("k", MaxRefKeyLen), ExtID: strings.Repeat("1", MaxRefExtIDLen)}).Fits() {
		t.Error("Fits no dice si la ref cabe en sus columnas")
	}
}

// Roturas que atrapa: quitar el recorte de la puntuación que cierra la frase.
func TestAURLAtTheEndOfASentenceIsExtracted(t *testing.T) {
	for _, text := range []string{
		"Ver https://3.basecamp.com/1/buckets/2/todos/90000001.",
		"¿Es https://3.basecamp.com/1/buckets/2/todos/90000001?",
		"(lo dice https://3.basecamp.com/1/buckets/2/todos/90000001), y ya",
	} {
		if got := refKeys(ExtractExternalRefs(text)); len(got) != 1 || got[0] != "basecamp:90000001" {
			t.Errorf("%q: %v", text, got)
		}
	}
}

// Una codificación, un hash o una norma no son tickets de Jira.
//
// Roturas que atrapa: no mirar la lista en la extracción, o en la consulta.
func TestEncodingsHashesAndStandardsAreNotJiraKeys(t *testing.T) {
	if got := refKeys(ExtractExternalRefs("en UTF-8, con SHA-256 y fechas ISO-8601 (RFC-3339); el ticket es WIDGET-12")); len(got) != 1 || got[0] != "jira:WIDGET-12" {
		t.Errorf("sólo WIDGET-12 es un ticket: %v", got)
	}
	for _, q := range []string{"SHA-256", "UTF-8", "ISO-8601"} {
		if _, ok := ParseRefQuery(q); ok {
			t.Errorf("%q no es una búsqueda por referencia", q)
		}
	}
}
