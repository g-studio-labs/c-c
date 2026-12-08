package domain

import "testing"

// Breakages caught: a `#` inside a code block taken as the first heading (the
// lead stops early); a lead that runs past the first heading; a page with no
// headings losing its body.
func TestLeadText(t *testing.T) {
	cases := []struct{ name, body, want string }{
		{"no headings", "Uno.\n\nDos  tres.", "Uno. Dos tres."},
		{"before the first heading", "Intro.\n\n## A\n\ntexto de A", "Intro."},
		{"heading first", "# A\n\ntexto", ""},
		{"hash in code", "Antes.\n```sh\n# not a heading\necho hi\n```\nDespués.\n\n## A\n\nfuera", "Antes. ```sh # not a heading echo hi ``` Después."},
	}
	for _, c := range cases {
		if got := LeadText(c.body); got != c.want {
			t.Errorf("%s: LeadText = %q, want %q", c.name, got, c.want)
		}
	}
}

// Breakages caught: dropping where or the heading from the passage; a
// separator that changes the hash when a part is empty.
func TestPassageText(t *testing.T) {
	cases := []struct{ where, heading, text, want string }{
		{"Cobranza", "Facturas", "Se emiten el día 1.", "Cobranza › Facturas\n\nSe emiten el día 1."},
		{"Cobranza", "", "Intro.", "Cobranza\n\nIntro."},
		{"", "Facturas", "texto", "Facturas\n\ntexto"},
		{"Cobranza", "Facturas", "", "Cobranza › Facturas"},
		{"", "", "  solo  ", "solo"},
	}
	for _, c := range cases {
		if got := PassageText(c.where, c.heading, c.text); got != c.want {
			t.Errorf("PassageText(%q, %q, %q) = %q, want %q", c.where, c.heading, c.text, got, c.want)
		}
	}
}

// SourceHash must equal Postgres' md5(a || chr(31) || b); the expected value
// is what `SELECT md5('a' || chr(31) || 'b')` answers. And the separator
// keeps ("ab","") apart from ("a","b").
func TestSourceHashMatchesTheSQLOne(t *testing.T) {
	if got := SourceHash("a", "b"); got != "dde141cc50d6118a5ddaae1a01b74f99" {
		t.Fatalf("SourceHash(a, b) = %s", got)
	}
	if SourceHash("ab", "") == SourceHash("a", "b") {
		t.Fatal("parts are not separated")
	}
}

// A lead whose page has no title and starts with a heading still embeds
// something: an empty text would stay pending forever and block the queue.
func TestAUnitTextIsNeverEmpty(t *testing.T) {
	u := EmbeddingUnit{Unit: EmbeddingUnitLead, Body: "# Solo un título\n"}
	if u.Text() == "" {
		t.Fatal("empty lead text")
	}
	s := EmbeddingUnit{Unit: EmbeddingUnitSection, Where: "P", Heading: "H", OwnText: "x"}
	if s.Text() != "P › H\n\nx" {
		t.Fatalf("section text %q", s.Text())
	}
}
