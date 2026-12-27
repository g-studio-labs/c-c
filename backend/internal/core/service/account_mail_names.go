package service

import (
	"regexp"
	"strings"
	"unicode"

	"github.com/guz-studio/cac/backend/internal/core/i18n"
	"golang.org/x/text/unicode/norm"
)

// Los nombres los escribe cualquiera y salen en correos que firma cac: se les
// quitan las direcciones, que muchos lectores de correo convierten en enlaces.

// lookalikes: signos que un lector puede tomar por los de una dirección y que
// NFKC no iguala.
var lookalikes = strings.NewReplacer("\u3002", ".", "\u2044", "/", "\u2215", "/", "\\", "/", "\ua789", ":", "\u2236", ":")

var (
	// Con esquema, `www.`, correo, ruta, puerto o IP: se quita entera.
	webAddress = regexp.MustCompile(`(?i)://|^\W*(www\.|(https?|ftp|mailto|tel|sms|data|javascript):)|@[^@]*\.|[\p{L}\p{N}-]\.\p{L}{2,}\.?[/:?#]|//|(^|\D)\d{1,3}(\.\d{1,3}){3}($|\D)`)
	// Un dominio pelón se separa en el punto: deja de ser dirección, y «J.Pérez»
	// se sigue leyendo.
	bareDot = regexp.MustCompile(`([\p{L}\p{M}\p{N}-])\.([\p{L}\p{N}][\p{L}\p{M}\p{N}-])`)
)

// cleanName deja un nombre en una línea y sin direcciones web.
func cleanName(name string) string {
	name = lookalikes.Replace(norm.NFKC.String(name))
	// Los invisibles (ancho cero, sentido del texto) se quitan sin dejar hueco.
	name = strings.Map(func(r rune) rune {
		switch {
		case unicode.IsSpace(r) || unicode.IsControl(r):
			return ' '
		case unicode.Is(unicode.Cf, r) || unicode.Is(unicode.Variation_Selector, r):
			return -1
		}
		return r
	}, name)
	var out []string
	for _, word := range strings.Fields(name) {
		if webAddress.MatchString(word) {
			continue
		}
		// Dos pasadas: en «a.bc.de» las coincidencias se solapan.
		word = bareDot.ReplaceAllString(bareDot.ReplaceAllString(word, "$1. $2"), "$1. $2")
		out = append(out, word)
	}
	return strings.Join(out, " ")
}

// cleanNames limpia lo que va a un correo. Quien invita y la organización no se
// quedan en blanco; el nombre del saludo sí, y el saludo va sin él.
func cleanNames(l i18n.Locale, args map[string]string) map[string]string {
	empty := map[string]string{"inviter": "email.someone", "org": "email.anOrg"}
	out := make(map[string]string, len(args))
	for k, v := range args {
		if out[k] = cleanName(v); out[k] == "" && empty[k] != "" {
			out[k] = i18n.T(l, empty[k], nil)
		}
	}
	return out
}
