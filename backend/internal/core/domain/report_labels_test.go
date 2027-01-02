package domain

import (
	"slices"
	"strings"
	"testing"
	"unicode/utf8"
)

func TestTenantTagsAreCleanedAndNeverRefused(t *testing.T) {
	got := NormalizeTenantTags([]string{" Factura ", "", "factura", "Entrega", "FACTURA"})
	if !slices.Equal(got, []string{"Factura", "Entrega"}) {
		t.Errorf("got %q", got)
	}
	var many []string
	for i := range 30 {
		many = append(many, strings.Repeat("x", i+1))
	}
	if n := len(NormalizeTenantTags(many)); n != 10 {
		t.Errorf("%d tags kept, want 10", n)
	}
	if NormalizeTenantTags(nil) != nil {
		t.Error("no tags must stay nil, so the field is left out of the answer")
	}
}

// Postgres refuses invalid UTF-8, and with it the whole report.
func TestLongLabelsAreCutBetweenLetters(t *testing.T) {
	long := strings.Repeat("a", 59) + "éxito"
	for name, got := range map[string]string{"area": NormalizeArea(long), "tag": NormalizeTenantTags([]string{long})[0]} {
		if !utf8.ValidString(got) || got != strings.Repeat("a", 59)+"é" {
			t.Errorf("%s = %q", name, got)
		}
	}
}
