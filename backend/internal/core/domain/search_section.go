package domain

import (
	"strings"
	"unicode"

	"golang.org/x/text/unicode/norm"
)

// SearchSection: el título de la sección de `body` donde cae lo buscado, o ""
// si el documento no tiene títulos o no se encuentra.
//
// Only repo docs use it now: tabs and pages rank their stored sections in SQL
// (command-and-control-684), and a repo .md has none.
//
// Para que un agente lea **esa sección** y no la pestaña entera: con sólo la
// pestaña, tenía que pedir el índice y adivinar en cuál de veinte títulos
// estaba lo que encontró la búsqueda. El título sale tal como lo pide
// `get_doc(tab, section)` del MCP.
//
// Los títulos se reconocen con las mismas reglas que `sections` del MCP
// (`mcp/src/server.rs`): de uno a seis `#` y un espacio, y nunca dentro
// de un bloque de código, donde un `# comentario` no es un título. Si las dos
// difieren, aquí saldría un título que allí no existe.
//
// Cada sección es lo que hay bajo su título **hasta el siguiente título de
// cualquier nivel**, así que gana la más concreta. Gana la que contiene más
// palabras distintas de la consulta; a igualdad, la primera. Las palabras se
// comparan como en la búsqueda (`SearchTSQuery`, `cac_simple`): por prefijo
// salvo las cortas, sin mayúsculas y sin acentos.
func SearchSection(body, query string) string {
	terms := searchTerms(query)
	if len(terms) == 0 {
		return ""
	}
	for i := range terms {
		// Sin acentos, como compara `foldWords` el texto. Una referencia no:
		// lleva guiones, y se busca tal cual en la línea.
		if terms[i].ref {
			continue
		}
		if f := foldWords(terms[i].word); len(f) > 0 {
			terms[i].word = f[0]
		}
	}
	best, bestScore := "", 0
	heading, seen := "", map[string]bool{}
	closeSection := func() {
		if heading != "" && len(seen) > bestScore {
			best, bestScore = heading, len(seen)
		}
	}
	scanMarkdown(body, func(line, text string, level int) {
		if level > 0 {
			closeSection()
			heading, seen = text, map[string]bool{}
		}
		lower := strings.ToLower(line)
		for _, term := range terms {
			if term.ref && strings.Contains(lower, term.word) {
				seen[term.word] = true
			}
		}
		for _, w := range foldWords(line) {
			for _, term := range terms {
				if term.ref {
					continue
				}
				if w == term.word || (term.prefix && strings.HasPrefix(w, term.word)) {
					seen[term.word] = true
				}
			}
		}
	})
	closeSection()
	return best
}

// MarkdownHeading: un título de un markdown, como lo cuenta `get_doc` del MCP.
type MarkdownHeading struct {
	Text  string `json:"text"`
	Level int    `json:"level"`
	// ID: el de su sección (ver DocSection), cuando se sabe. Decisions: los
	// ids de las decisiones vigentes que se le aplican; el cuerpo, con
	// `get_decision`.
	ID        string   `json:"id,omitempty"`
	Decisions []string `json:"decisions,omitempty"`
}

// MarkdownHeadings: los títulos de un markdown hasta el nivel `maxLevel`, con
// las reglas de `SearchSection`. Es el índice de una pestaña sin su cuerpo.
func MarkdownHeadings(body string, maxLevel int) []MarkdownHeading {
	out := []MarkdownHeading{}
	scanMarkdown(body, func(_, text string, level int) {
		if level > 0 && level <= maxLevel {
			out = append(out, MarkdownHeading{Text: text, Level: level})
		}
	})
	return out
}

// scanMarkdown recorre un markdown línea a línea y dice en cuáles hay un
// título (`level` > 0) y cuál es su texto. Un `#` dentro de un bloque de
// código no es un título.
func scanMarkdown(body string, each func(line, heading string, level int)) {
	scanMarkdownLines(body, func(line string, _ bool, heading string, level int) {
		each(line, heading, level)
	})
}

// scanMarkdownLines es scanMarkdown diciendo además si la línea es de un
// bloque de código (la de las vallas incluida), para quien busca algo que
// dentro de un bloque de código es sólo texto.
func scanMarkdownLines(body string, each func(line string, inCode bool, heading string, level int)) {
	fence := ""
	for line := range strings.SplitSeq(body, "\n") {
		t := strings.TrimLeft(line, " \t")
		marker := ""
		if strings.HasPrefix(t, "```") {
			marker = "```"
		} else if strings.HasPrefix(t, "~~~") {
			marker = "~~~"
		}
		switch {
		case fence == "" && marker != "":
			fence = marker
		case fence != "" && marker == fence:
			fence = ""
		}
		inCode := fence != "" || marker != ""
		text, level := "", 0
		if !inCode {
			text, level = markdownHeading(line)
		}
		each(line, inCode, text, level)
	}
}

// markdownHeading: el texto y el nivel de un título ATX (`## Correo`), sin los
// `#` de los lados; nivel 0 si no lo es. Como `sections` del MCP: sin espacio
// delante y con uno detrás.
func markdownHeading(line string) (string, int) {
	n := 0
	for n < len(line) && line[n] == '#' {
		n++
	}
	if n < 1 || n > 6 || !strings.HasPrefix(line[n:], " ") {
		return "", 0
	}
	return strings.TrimSpace(strings.TrimRight(strings.TrimSpace(line[n:]), "#")), n
}

// foldWords: las palabras de un texto en minúsculas y sin acentos, partiendo
// por lo que no es letra ni dígito (como `SearchTSQuery`).
func foldWords(s string) []string {
	var out []string
	var cur []rune
	flush := func() {
		if len(cur) > 0 {
			out = append(out, string(cur))
			cur = cur[:0]
		}
	}
	for _, r := range norm.NFD.String(strings.ToLower(s)) {
		switch {
		case unicode.Is(unicode.Mn, r):
			// La tilde suelta que deja NFD: «ó» es «o» más esto.
		case unicode.IsLetter(r) || unicode.IsDigit(r):
			cur = append(cur, r)
		default:
			flush()
		}
	}
	flush()
	return out
}
