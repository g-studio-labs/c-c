package domain

import (
	"net/url"
	"regexp"
	"strings"
	"time"
)

// ─── Lo que un texto cita de fuera (command-and-control-595) ─────────────────
//
// Al lado de `ExtractLinks` (refs.go) y por lo mismo: es la misma pregunta
// («qué nombra este texto») hecha al mismo texto, sólo que aquí lo nombrado
// vive fuera de cac: un to-do o un mensaje de Basecamp, una PR o un commit de
// GitHub, un ticket de Jira.
//
// El índice de texto completo no lo encontraba: Postgres guarda
// `https://3.basecamp.com/…/todos/<id>` como un solo `url_path` y el id no sale
// como palabra propia, y una URL pegada en la búsqueda se partía en ocho
// palabras sueltas. Y unas tareas citan la URL y otras el número suelto: sin
// llevarlas a una misma clave, buscar una forma no encontraba la otra. Aquí se
// llevan las dos a la misma (`basecamp:<id>` y su id suelto), sin pedirle a
// nadie una convención.
//
// Puro, como `ExtractLinks`: entra un texto, sale lo que dice. No afirma que lo
// citado exista; quien pregunta trae su valla de org.

// ExternalRefProvider: de dónde es lo citado.
type ExternalRefProvider string

const (
	RefBasecamp ExternalRefProvider = "basecamp"
	RefGitHub   ExternalRefProvider = "github"
	RefJira     ExternalRefProvider = "jira"
	// RefNumber: un número largo escrito suelto (un id de Basecamp copiado
	// sin su URL, como lo cita media casa). No se sabe de quién es; casa con
	// el id suelto de cualquier otra ref.
	RefNumber ExternalRefProvider = "number"
)

// ExternalRefSource: de qué parte del texto de la cosa sale la ref. Una
// tarea cita en su título, su descripción o su hilo; lo demás, en su cuerpo.
type ExternalRefSource string

const (
	RefInTitle       ExternalRefSource = "title"
	RefInDescription ExternalRefSource = "description"
	RefInComment     ExternalRefSource = "comment"
	RefInBody        ExternalRefSource = "body"
)

// RefSourceRank: de lo que más dice «esta tarea va de eso» a lo que menos.
// Es el orden de los aciertos de una búsqueda por referencia.
var RefSourceRank = map[ExternalRefSource]int{RefInTitle: 0, RefInDescription: 1, RefInComment: 2, RefInBody: 3}

// ExternalRef: una cosa de fuera que nombra el texto de algo de cac.
//
// `Key` es la clave canónica (`basecamp:<id>`, `github:<owner>/<repo>#<n>`,
// `github:<owner>/<repo>@<sha>`, `jira:<CLAVE>`, `number:<n>`). `ExtID` es el
// id suelto por el que alguien lo puede buscar sin su URL (el número de
// Basecamp, el sha, el número suelto); vacío en una PR, cuyo `#12` solo no
// dice nada.
type ExternalRef struct {
	FromKind EntityKind          `gorm:"type:varchar(12);primaryKey" json:"fromKind"`
	FromID   string              `gorm:"type:varchar(36);primaryKey;index" json:"fromId"`
	Source   ExternalRefSource   `gorm:"type:varchar(12);primaryKey" json:"source"`
	Key      string              `gorm:"type:varchar(200);primaryKey;index:idx_external_refs_key,priority:2" json:"key"`
	OrgID    string              `gorm:"type:varchar(36);not null;index:idx_external_refs_key,priority:1;index:idx_external_refs_ext,priority:1" json:"-"`
	Provider ExternalRefProvider `gorm:"type:varchar(12);not null" json:"provider"`
	ExtID    string              `gorm:"type:varchar(60);not null;default:'';index:idx_external_refs_ext,priority:2" json:"extId,omitempty"`
	// Version: con qué versión del extractor se guardó (ExternalRefsVersion).
	// El relleno al arrancar rehace lo de una versión anterior.
	Version   int       `gorm:"not null;default:0" json:"-"`
	CreatedAt time.Time `json:"-"`
}

func (ExternalRef) TableName() string { return "external_refs" }

// ExternalRefsVersion: súbela al cambiar qué extrae ExtractExternalRefs; el
// relleno al arrancar vuelve a pasar por todo lo guardado con otra.
const ExternalRefsVersion = 1

// Lo que cabe en las columnas de `external_refs` (ver ExternalRef).
const (
	MaxRefKeyLen   = 200
	MaxRefExtIDLen = 60
)

// Fits: si la ref cabe en sus columnas. Las que no se descartan una a una:
// todas van en un solo INSERT, y una que no cabe tumbaba las de toda la cosa
// (revisión de la 595: una URL de GitHub de 250 letras dejaba la tarea sin
// encontrarse por nada).
func (r ExternalRef) Fits() bool {
	return len(r.Key) <= MaxRefKeyLen && len(r.ExtID) <= MaxRefExtIDLen
}

// notJiraPrefixes: lo que se escribe `LETRAS-número` y no es un ticket: una
// codificación, un hash, una norma. `SHA-256` como `jira:` sólo es ruido.
var notJiraPrefixes = map[string]bool{
	"UTF": true, "UCS": true, "SHA": true, "MD": true, "ISO": true, "IEC": true, "IEEE": true, "RFC": true,
	"ECMA": true, "CVE": true, "CWE": true, "AES": true, "RSA": true, "TLS": true, "SSL": true, "HTTP": true,
	"PEP": true, "WCAG": true, "COVID": true, "GPT": true, "BASE": true,
}

// isJiraKey: una clave de tracker que no es una de esas.
func isJiraKey(k string) bool {
	prefix, _, _ := strings.Cut(k, "-")
	return !notJiraPrefixes[prefix]
}

// MaxExternalRefs: cuántas refs se guardan como mucho por cada parte de una
// cosa. Una descripción que pega un informe entero no llena la tabla.
const MaxExternalRefs = 50

var (
	// basecampPath: el id de la grabación en la ruta. Los ids de grabación
	// son únicos entre to-dos, mensajes, docs, uploads, tarjetas y
	// comentarios, así que la clase no hace falta en la clave.
	basecampPath = regexp.MustCompile(`/(?:todos|messages|documents|uploads|cards|comments)/(\d{1,20})(?:\.json)?(?:/|$)`)
	// basecampRecording: `#__recording_<id>`, un comentario dentro de lo que
	// dice la ruta. La URL cita las dos cosas.
	basecampRecording = regexp.MustCompile(`^__recording_(\d{1,20})$`)
	// El dueño y el repo con los topes de GitHub (39 y 100): una URL pegada de
	// 250 letras no es un repo, y su clave no cabría en la columna.
	githubIssue  = regexp.MustCompile(`^/([A-Za-z0-9_.-]{1,39})/([A-Za-z0-9_.-]{1,100})/(?:pull|issues)/(\d{1,9})(?:/|$)`)
	githubCommit = regexp.MustCompile(`^/([A-Za-z0-9_.-]{1,39})/([A-Za-z0-9_.-]{1,100})/(?:pull/\d+/)?commits?/([0-9a-fA-F]{7,40})(?:/|$)`)
	digitRun     = regexp.MustCompile(`\d+`)
	hexWord      = regexp.MustCompile(`^[0-9a-f]{7,40}$`)
)

// Un número suelto cuenta desde 8 cifras: más corto es un año, un puerto o un
// folio. Hasta 20, lo que cabe en un id de 64 bits.
const (
	minBareNumber = 8
	maxBareNumber = 20
)

// ExtractExternalRefs: lo que un texto cita de fuera, sin repetir clave, en
// el orden en que aparece y como mucho MaxExternalRefs.
func ExtractExternalRefs(text string) []ExternalRef {
	var out []ExternalRef
	seen := map[string]bool{}
	add := func(r ExternalRef) bool {
		if seen[r.Key] || !r.Fits() {
			return true
		}
		if len(out) == MaxExternalRefs {
			return false
		}
		seen[r.Key] = true
		out = append(out, r)
		return true
	}
	// Las URLs primero; después se tapan, para que el número de cuenta o del
	// proyecto que va dentro de una URL no cuente como un número suelto.
	masked := []byte(text)
	for _, loc := range linkPattern.FindAllStringIndex(text, -1) {
		for _, r := range refsInURL(text[loc[0]:loc[1]]) {
			if !add(r) {
				return out
			}
		}
		for i := loc[0]; i < loc[1]; i++ {
			masked[i] = ' '
		}
	}
	// Jira sobre el texto entero: una clave dentro de `…/browse/PROTEUS-165`
	// es la misma clave.
	for _, k := range externalKey.FindAllString(text, -1) {
		if !isJiraKey(k) {
			continue
		}
		if !add(ExternalRef{Provider: RefJira, Key: "jira:" + k, ExtID: k}) {
			return out
		}
	}
	for _, n := range bareNumbers(string(masked)) {
		if !add(ExternalRef{Provider: RefNumber, Key: "number:" + n, ExtID: n}) {
			return out
		}
	}
	return out
}

// refsInURL: lo que nombra una URL de un proveedor conocido; nada si es de
// otro host, aunque su ruta se parezca.
func refsInURL(raw string) []ExternalRef {
	// Lo que cierra una frase no es de la URL: «mira https://…/todos/1.».
	raw = strings.TrimRight(raw, ".,;:!?")
	u, err := url.Parse(raw)
	if err != nil {
		return nil
	}
	host := strings.ToLower(u.Hostname())
	switch {
	case isHost(host, "basecamp.com") || isHost(host, "basecampapi.com"):
		var out []ExternalRef
		if m := basecampPath.FindStringSubmatch(u.Path); m != nil {
			out = append(out, basecampRef(m[1]))
		}
		if m := basecampRecording.FindStringSubmatch(u.Fragment); m != nil {
			out = append(out, basecampRef(m[1]))
		}
		return out
	case host == "github.com" || host == "www.github.com":
		if m := githubCommit.FindStringSubmatch(u.Path); m != nil {
			sha := strings.ToLower(m[3])
			return []ExternalRef{{Provider: RefGitHub, Key: "github:" + repoKey(m[1], m[2]) + "@" + sha, ExtID: sha}}
		}
		if m := githubIssue.FindStringSubmatch(u.Path); m != nil {
			return []ExternalRef{{Provider: RefGitHub, Key: "github:" + repoKey(m[1], m[2]) + "#" + m[3]}}
		}
	}
	return nil
}

func isHost(host, domain string) bool { return host == domain || strings.HasSuffix(host, "."+domain) }

func basecampRef(id string) ExternalRef {
	id = strings.TrimLeft(id, "0")
	return ExternalRef{Provider: RefBasecamp, Key: "basecamp:" + id, ExtID: id}
}

func repoKey(owner, repo string) string {
	return strings.ToLower(owner) + "/" + strings.ToLower(strings.TrimSuffix(repo, ".git"))
}

// bareNumbers: los números de minBareNumber a maxBareNumber cifras que van
// solos. No cuentan los que forman parte de otra cosa: una versión o un
// decimal (`.`), una ruta (`/`), un uuid o una fecha (`-`), un identificador
// (`_`, letras) o un teléfono (`+`).
func bareNumbers(text string) []string {
	var out []string
	for _, loc := range digitRun.FindAllStringIndex(text, -1) {
		n := loc[1] - loc[0]
		if n < minBareNumber || n > maxBareNumber {
			continue
		}
		if loc[0] > 0 && strings.ContainsRune("./-_+", rune(text[loc[0]-1])) || loc[0] > 0 && isWordByte(text[loc[0]-1]) {
			continue
		}
		if loc[1] < len(text) {
			next := text[loc[1]]
			if isWordByte(next) || next == '-' || next == '_' || next == '/' {
				continue
			}
			if next == '.' && loc[1]+1 < len(text) && text[loc[1]+1] >= '0' && text[loc[1]+1] <= '9' {
				continue
			}
		}
		out = append(out, strings.TrimLeft(text[loc[0]:loc[1]], "0"))
	}
	return out
}

func isWordByte(c byte) bool {
	return c >= '0' && c <= '9' || c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c >= 0x80
}

// RefQuery: una referencia que pide una búsqueda. Casa con una ref guardada
// por su clave, o por su id suelto (`ExtID`); con `Prefix`, por el principio
// del id en los dos sentidos (un sha corto y el largo son el mismo commit).
type RefQuery struct {
	Key    string
	ExtID  string
	Prefix bool
}

// MaxRefQueries: cuántas referencias puede llevar una sola búsqueda.
const MaxRefQueries = 10

// ParseRefQuery: si la consulta es **sólo** referencias —URLs de un proveedor
// conocido, ids largos, shas o claves de Jira, separadas por espacios o
// comas—, cuáles son. Varias valen como «cualquiera de ellas». Con una sola
// palabra que no lo sea (o una URL de otro sitio), no es una búsqueda por
// referencia y va por el texto completo, como siempre.
func ParseRefQuery(q string) ([]RefQuery, bool) {
	words := strings.FieldsFunc(q, func(r rune) bool { return r == ' ' || r == '\t' || r == '\n' || r == ',' })
	if len(words) == 0 || len(words) > MaxRefQueries {
		return nil, false
	}
	var out []RefQuery
	seen := map[RefQuery]bool{}
	add := func(r RefQuery) {
		if !seen[r] {
			seen[r] = true
			out = append(out, r)
		}
	}
	for _, w := range words {
		if strings.HasPrefix(w, "http://") || strings.HasPrefix(w, "https://") {
			refs := refsInURL(w)
			if len(refs) == 0 {
				return nil, false
			}
			for _, r := range refs {
				q := RefQuery{Key: r.Key, ExtID: r.ExtID}
				if r.Provider == RefGitHub && r.ExtID != "" {
					q.Prefix = true
				}
				add(q)
			}
			continue
		}
		if IsExternalKey(w) {
			if !isJiraKey(w) {
				return nil, false
			}
			add(RefQuery{Key: "jira:" + w})
			continue
		}
		bare := strings.TrimPrefix(w, "#")
		if n := len(bare); n >= minBareNumber && n <= maxBareNumber && digitRun.FindString(bare) == bare {
			add(RefQuery{ExtID: strings.TrimLeft(bare, "0")})
			continue
		}
		if l := strings.ToLower(bare); hexWord.MatchString(l) && strings.ContainsAny(l, "abcdef") && strings.ContainsAny(l, "0123456789") {
			add(RefQuery{ExtID: l, Prefix: true})
			continue
		}
		return nil, false
	}
	return out, true
}
