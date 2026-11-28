package domain

import (
	"crypto/sha256"
	"encoding/hex"
	"regexp"
	"strings"
)

// Los puntos de una página compartida: lo que un enlace deja aprobar, elegir
// o contestar. Se marcan en el markdown con `[[<id>]]` o `[[<id> <tipo>]]`
// (command-and-control-577, D1). Las palabras del tipo van en castellano a
// propósito: las escribe y las lee quien redacta páginas en castellano, y el
// parser no acepta alias.
const (
	PointKindApprove = "aprobar"
	PointKindChoose  = "elegir"
	PointKindData    = "dato"

	PointBlockRow       = "row"
	PointBlockItem      = "item"
	PointBlockHeading   = "heading"
	PointBlockParagraph = "paragraph"

	PointWarnDuplicate     = "duplicate"
	PointWarnSecondInBlock = "second-in-block"
	PointWarnBadKind       = "bad-kind"
	PointWarnBadOptions    = "bad-options"

	maxPointTextRunes = 1000
)

// DocPoint es un punto de la página tal como el parser lo encuentra. `Text`
// es el texto de su bloque **sin el marcador** y `Hash` sale sólo de ese
// texto: cambiar el tipo no cambia el hash, cambiar lo que se pide aprobar sí.
type DocPoint struct {
	ID      string   `json:"id"`
	Kind    string   `json:"kind"`
	Options []string `json:"options"`
	Text    string   `json:"text"`
	Hash    string   `json:"hash"`
	Block   string   `json:"block"`
}

// PointWarning: algo del marcador que el parser no adivina. El punto no se
// registra (bad-kind, bad-options, duplicate, second-in-block) y quien
// escribe se entera en la respuesta.
type PointWarning struct {
	ID   string `json:"id"`
	Kind string `json:"kind"`
}

// Acepta la forma escapada `\[\[1.1\]\]`: es lo que deja el editor web
// (tiptap-markdown escapa los corchetes) y no se le toca para no cambiar el
// hash del cuerpo bajo sus pies. El id no lleva `\` ni `_` válidos a
// propósito: `esc()` de prosemirror escapa `_`, y un id con ella no
// sobreviviría a un guardado.
var (
	pointMarkerRe = regexp.MustCompile(`\\?\[\\?\[([^\[\]\\\s]+)(?:\s+([^\[\]\\]*))?\\?\]\\?\]`)
	pointIDRe     = regexp.MustCompile(`^[0-9A-Za-z][0-9A-Za-z.-]{0,19}$`)
	pointOptionRe = regexp.MustCompile(`^[0-9A-Za-z-]{1,20}$`)
	inlineCodeRe  = regexp.MustCompile("`[^`]*`")
	listItemRe    = regexp.MustCompile(`^\s*(?:[-*+]|\d{1,9}[.)])\s+`)
)

// PointHash: sha256 del texto con los espacios colapsados.
func PointHash(text string) string {
	sum := sha256.Sum256([]byte(collapseSpaces(text)))
	return hex.EncodeToString(sum[:])
}

func collapseSpaces(s string) string { return strings.Join(strings.Fields(s), " ") }

type pointMarker struct {
	start, end int
	id, kind   string
	options    []string
	warn       string
}

// ParsePoints devuelve los puntos de un cuerpo, en el orden en que aparecen,
// y lo que no pudo aceptar. Un marcador dentro de un bloque de código (de
// valla o en línea) es texto.
func ParsePoints(body string) ([]DocPoint, []PointWarning) {
	var lines []string
	var code []bool
	var headingLevel []int
	scanMarkdownLines(body, func(line string, inCode bool, _ string, level int) {
		lines = append(lines, line)
		code = append(code, inCode)
		headingLevel = append(headingLevel, level)
	})

	markers := make([][]pointMarker, len(lines))
	for i, line := range lines {
		markers[i] = findPointMarkers(line)
	}

	points := []DocPoint{}
	warnings := []PointWarning{}
	seen := map[string]bool{}

	// register mira los marcadores de un bloque: el primero vale, un segundo
	// del mismo bloque se avisa y se ignora.
	register := func(block string, idx []int, text func() string) {
		taken := false
		for _, i := range idx {
			for _, m := range markers[i] {
				switch {
				case m.warn != "":
					warnings = append(warnings, PointWarning{ID: m.id, Kind: m.warn})
				case taken:
					warnings = append(warnings, PointWarning{ID: m.id, Kind: PointWarnSecondInBlock})
				case seen[m.id]:
					warnings = append(warnings, PointWarning{ID: m.id, Kind: PointWarnDuplicate})
					taken = true
				default:
					seen[m.id] = true
					taken = true
					t := text()
					points = append(points, DocPoint{
						ID: m.id, Kind: m.kind, Options: m.options,
						Text: t, Hash: PointHash(t), Block: block,
					})
				}
			}
		}
	}

	for i := 0; i < len(lines); {
		switch {
		case code[i] || strings.TrimSpace(lines[i]) == "":
			i++
		case headingLevel[i] > 0:
			start, level := i, headingLevel[i]
			end := start + 1
			for end < len(lines) && (code[end] || headingLevel[end] == 0 || headingLevel[end] > level) {
				end++
			}
			register(PointBlockHeading, []int{start}, func() string {
				heading, _ := markdownHeading(lines[start])
				parts := []string{stripPointMarkers(heading)}
				for j := start + 1; j < end; j++ {
					if !code[j] {
						parts = append(parts, stripPointMarkers(lines[j]))
					}
				}
				return clipPointText(strings.Join(parts, " "))
			})
			i++
		case isTableRow(lines[i]):
			row := i
			if !isTableSeparator(lines[i]) {
				register(PointBlockRow, []int{row}, func() string {
					return clipPointText(rowText(lines[row], markers[row]))
				})
			}
			i++
		case listItemRe.MatchString(lines[i]):
			start := i
			end := i + 1
			for end < len(lines) && !code[end] && strings.TrimSpace(lines[end]) != "" &&
				startsIndented(lines[end]) && !isTableRow(lines[end]) && !listItemRe.MatchString(lines[end]) {
				end++
			}
			idx := rangeOf(start, end)
			register(PointBlockItem, idx, func() string {
				first := removeMarkers(lines[start], markers[start])
				parts := []string{listItemRe.ReplaceAllString(first, "")}
				for j := start + 1; j < end; j++ {
					parts = append(parts, removeMarkers(lines[j], markers[j]))
				}
				return clipPointText(strings.Join(parts, " "))
			})
			i = end
		default:
			start := i
			end := i + 1
			for end < len(lines) && !code[end] && strings.TrimSpace(lines[end]) != "" &&
				headingLevel[end] == 0 && !isTableRow(lines[end]) && !listItemRe.MatchString(lines[end]) {
				end++
			}
			register(PointBlockParagraph, rangeOf(start, end), func() string {
				parts := make([]string, 0, end-start)
				for j := start; j < end; j++ {
					parts = append(parts, removeMarkers(lines[j], markers[j]))
				}
				return clipPointText(strings.Join(parts, " "))
			})
			i = end
		}
	}
	return points, warnings
}

func rangeOf(start, end int) []int {
	out := make([]int, 0, end-start)
	for i := start; i < end; i++ {
		out = append(out, i)
	}
	return out
}

func startsIndented(line string) bool {
	return strings.HasPrefix(line, " ") || strings.HasPrefix(line, "\t")
}

func isTableRow(line string) bool { return strings.HasPrefix(strings.TrimSpace(line), "|") }

func isTableSeparator(line string) bool {
	t := strings.Trim(strings.TrimSpace(line), "|")
	return strings.TrimLeft(t, "-:| ") == "" && strings.Contains(t, "-")
}

// findPointMarkers busca los marcadores de una línea, sin mirar dentro de un
// código en línea. Un marcador con id inválido no es un marcador: se queda
// como texto, sin aviso.
func findPointMarkers(line string) []pointMarker {
	masked := inlineCodeRe.ReplaceAllStringFunc(line, func(s string) string { return strings.Repeat(" ", len(s)) })
	var out []pointMarker
	for _, loc := range pointMarkerRe.FindAllStringSubmatchIndex(masked, -1) {
		id := masked[loc[2]:loc[3]]
		if !pointIDRe.MatchString(id) {
			continue
		}
		rest := ""
		if loc[4] >= 0 {
			rest = strings.TrimSpace(masked[loc[4]:loc[5]])
		}
		m := pointMarker{start: loc[0], end: loc[1], id: id}
		m.kind, m.options, m.warn = parsePointKind(rest)
		out = append(out, m)
	}
	return out
}

func parsePointKind(rest string) (kind string, options []string, warn string) {
	switch {
	case rest == "" || rest == PointKindApprove:
		return PointKindApprove, []string{}, ""
	case rest == PointKindData:
		return PointKindData, []string{}, ""
	case strings.HasPrefix(rest, PointKindChoose+":"):
		opts := strings.Split(strings.TrimPrefix(rest, PointKindChoose+":"), ",")
		if len(opts) < 2 || len(opts) > 8 {
			return "", nil, PointWarnBadOptions
		}
		seen := map[string]bool{}
		for _, o := range opts {
			if !pointOptionRe.MatchString(o) || seen[o] {
				return "", nil, PointWarnBadOptions
			}
			seen[o] = true
		}
		return PointKindChoose, opts, ""
	}
	return "", nil, PointWarnBadKind
}

// removeMarkers quita de una línea los marcadores (los que el parser reconoce
// como tales, con o sin aviso).
func removeMarkers(line string, ms []pointMarker) string {
	var b strings.Builder
	pos := 0
	for _, m := range ms {
		b.WriteString(line[pos:m.start])
		pos = m.end
	}
	b.WriteString(line[pos:])
	return b.String()
}

func stripPointMarkers(s string) string { return removeMarkers(s, findPointMarkers(s)) }

// rowText: las celdas de una fila sin el marcador, unidas con « | ». Un `\|`
// es una barra dentro de una celda, no un límite.
func rowText(line string, ms []pointMarker) string {
	clean := strings.ReplaceAll(removeMarkers(line, ms), `\|`, "\x00")
	cells := []string{}
	for _, c := range strings.Split(clean, "|") {
		if c = collapseSpaces(strings.ReplaceAll(c, "\x00", "|")); c != "" {
			cells = append(cells, c)
		}
	}
	return strings.Join(cells, " | ")
}

func clipPointText(s string) string {
	s = collapseSpaces(s)
	if r := []rune(s); len(r) > maxPointTextRunes {
		return strings.TrimSpace(string(r[:maxPointTextRunes]))
	}
	return s
}
