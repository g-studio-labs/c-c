package domain

import (
	"bytes"
	"path"
	"regexp"
	"sort"
	"strings"
	"unicode"
)

// A net for the usual accidents, not a proof that a file holds no secret: a
// value under an innocent name, or inside a nested archive, passes.

var (
	privateKeyMarker = regexp.MustCompile(`-----BEGIN [A-Z0-9 ]*PRIVATE KEY( BLOCK)?-----|PuTTY-User-Key-File-|AGE-SECRET-KEY-1[0-9A-Z]{20,}|client-key-data:\s*[A-Za-z0-9+/=]{40,}`)

	// Credentials recognisable by their own shape, whatever they are called.
	knownToken = regexp.MustCompile(`\b(AKIA[0-9A-Z]{16}|gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{50,}|xox[abprs]-[A-Za-z0-9-]{20,}|ops_eyJ[A-Za-z0-9+/=]{40,})`)

	urlCredential = regexp.MustCompile(`[a-zA-Z][a-zA-Z0-9+.-]*://[^/\s:@'"]*:([^@\s'"/]+)@`)

	// `name: value` or `name=value` where the name says it is a secret.
	secretAssignment = regexp.MustCompile(`(?i)([A-Za-z0-9_.-]*(?:password|passwd|passphrase|secret|token|secret_?key|api_?key|access_key|private_key|_pass|_pwd))(["']?)[ \t]*(:|=)[ \t]*`)

	// `--password literal`; with `=` it is already an assignment.
	secretFlag = regexp.MustCompile(`(?i)(?:^|[\s'"\[,])--[A-Za-z0-9-]*(?:password|passwd|passphrase|secret|token|api-?key)[ \t]+`)

	authorizationHeader = regexp.MustCompile(`(?i)authorization["']?\s*[:=,]\s*["']?\s*(?:bearer|token|basic)\s+([A-Za-z0-9._~+/=-]{8,})`)

	// A fallback written into a template is the value when the variable is not
	// there.
	templateDefault = regexp.MustCompile(`\b(?:default|d)\(\s*(?:'([^']*)'|\\?"([^"\\]*))`)

	// The rest of `'name=value' in output`: a comparison, not an assignment.
	membershipTest = regexp.MustCompile(`^\s*((not\s+)?in\s|==|!=)`)
	// What such a comparison may look for after the `=`: a state, not a value.
	stateWord = regexp.MustCompile(`(?i)^(present|absent|missing|set|unset|empty|defined|undefined)$`)

	// `{{ 'literal' }}` and `{{ x or 'literal' }}`.
	templateLiteral = regexp.MustCompile(`\{\{-?(?:[^{}]*?\bor)?\s*(?:'([^']*)'|\\?"([^"\\]*))`)

	uuidShape = regexp.MustCompile(`^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$`)

	kubernetesName = regexp.MustCompile(`^[a-z0-9]([a-z0-9.-]{0,251}[a-z0-9])?$`)

	codeExpression = regexp.MustCompile(`^[A-Za-z_][A-Za-z0-9_.]*[\(\[]`)
	filePath       = regexp.MustCompile(`^(/|\./|~/)[A-Za-z0-9._-]+(/[A-Za-z0-9._-]*)*$`)
)

// How much of a line is read around one match. Without a bound, a long line
// full of matches costs its length squared.
const secretWindow = 4 << 10

// Candidates examined in one upload, across every pattern. A real folder has a
// few hundred; a crafted file with millions would keep a processor busy for
// minutes. Past it the package is refused: what was not read is never accepted.
const maxSecretNames = 20000

// Values of a secret-looking name that are settings, not secrets.
var notSecretValues = map[string]bool{
	"true": true, "false": true, "yes": true, "no": true, "on": true, "off": true,
	"null": true, "none": true, "~": true, "always": true, "never": true,
	"on_create": true, "required": true, "optional": true, "omit": true,
	"*": true, "!": true, "!!": true,
}

func scanForSecrets(name string, content []byte, budget *int) (code string, line int) {
	if loc := privateKeyMarker.FindIndex(content); loc != nil {
		return ViolationPrivateKey, lineAt(content, loc[0])
	}
	if loc := knownToken.FindIndex(content); loc != nil {
		return ViolationPlaintextSecret, lineAt(content, loc[0])
	}
	if bytes.IndexByte(content, 0) >= 0 {
		return "", 0
	}
	kind := textKindOf(name, content)
	structured := isStructured(name)
	for i, l := range strings.Split(string(content), "\n") {
		if lineHasSecret(l, kind, structured, budget) {
			return ViolationPlaintextSecret, i + 1
		}
		if *budget < 0 {
			return ViolationTooManySecretNames, i + 1
		}
	}
	return "", 0
}

// textKind decides what an unquoted value can be.
type textKind int

const (
	// YAML, ini, env and the rest: an unquoted value is a literal.
	textData textKind = iota
	// Shell: a literal is a single word.
	textWords
	// Markdown: the same, and a flag followed by more words is a sentence.
	textProse
	// A programming language: an unquoted value is an expression.
	textSource
)

func textKindOf(name string, content []byte) textKind {
	first, _, _ := bytes.Cut(content, []byte("\n"))
	shebang := ""
	if bytes.HasPrefix(first, []byte("#!")) {
		shebang = string(first)
	}
	switch ext := strings.ToLower(path.Ext(name)); {
	case ext == ".py" || ext == ".js" || ext == ".ts" || ext == ".go" || ext == ".rb" ||
		strings.Contains(shebang, "python") || strings.Contains(shebang, "node") || strings.Contains(shebang, "ruby"):
		return textSource
	case ext == ".md":
		return textProse
	case ext == ".sh" || shebang != "":
		return textWords
	}
	return textData
}

// isStructured: YAML or JSON, templated or not. Only there can a value be the
// name of a Kubernetes Secret.
func isStructured(name string) bool {
	switch strings.ToLower(path.Ext(strings.TrimSuffix(name, ".j2"))) {
	case ".yml", ".yaml", ".json":
		return true
	}
	return false
}

func lineAt(content []byte, offset int) int {
	return bytes.Count(content[:offset], []byte("\n")) + 1
}

// namesAResource: the key carries the *name* of a Kubernetes Secret, not its
// content. A bare `secret:` counts only when the value looks like such a name
// with a separator (`my-secret`), so `secret: hunter22` is still refused.
func namesAResource(key, value string) bool {
	if !kubernetesName.MatchString(value) || uuidShape.MatchString(value) {
		return false
	}
	k := strings.NewReplacer("_", "", "-", "").Replace(key)
	for _, suffix := range []string{"configsecret", "existingsecret", "tlssecret", "pullsecret", "pullsecrets"} {
		if strings.HasSuffix(k, suffix) {
			return true
		}
	}
	return key == "secret" && strings.ContainsAny(value, "-.")
}

// longEnough: under four characters it is a setting or a test fixture.
func longEnough(v string) bool { return len(v) >= 4 && !isPlaceholder(v) }

// spend takes what a pattern found out of the budget. Every search asks for one
// more than what is left, so a truncated result always ends below zero.
func spend(found int, budget *int) bool {
	*budget -= found
	return *budget >= 0
}

// hasTemplateLiteral looks for a value written into a template after a secret
// name: it belongs to the closest name before it. One pass over the line,
// however many names it has.
func hasTemplateLiteral(line string, names [][]int, budget *int, isName func(match []int, value string) bool) bool {
	if len(names) == 0 || (!strings.Contains(line, "(") && !strings.Contains(line, "{{")) {
		return false
	}
	for _, re := range []*regexp.Regexp{templateDefault, templateLiteral} {
		found := re.FindAllStringSubmatchIndex(line, *budget+1)
		if !spend(len(found), budget) {
			return false
		}
		for _, m := range found {
			start, value := m[2], ""
			if start < 0 {
				start = m[4]
			}
			if start >= 0 {
				value = line[start:max(m[3], m[5])]
			}
			n := sort.Search(len(names), func(i int) bool { return names[i][1] > start }) - 1
			if n >= 0 && start-names[n][1] < secretWindow && longEnough(value) && !isName(names[n], value) {
				return true
			}
		}
	}
	return false
}

// lineHasSecret spends one of `budget` per candidate and stops when there is
// none left; the caller then refuses the package.
func lineHasSecret(line string, kind textKind, structured bool, budget *int) bool {
	urls := urlCredential.FindAllStringSubmatch(line, *budget+1)
	if !spend(len(urls), budget) {
		return false
	}
	for _, m := range urls {
		if !isPlaceholder(m[1]) {
			return true
		}
	}
	headers := authorizationHeader.FindAllStringSubmatch(line, *budget+1)
	if !spend(len(headers), budget) {
		return false
	}
	for _, m := range headers {
		if longEnough(m[1]) {
			return true
		}
	}
	trimmed := strings.TrimSpace(line)
	// In a comment or in prose only a single word counts: «password: see the
	// vault» is a sentence, «password: hunter2» is a password.
	comment := strings.HasPrefix(trimmed, "#") || strings.HasPrefix(trimmed, ";") || strings.HasPrefix(trimmed, "//")
	oneWordOnly := kind == textWords || kind == textProse || comment
	prose := comment || kind == textProse
	flags := secretFlag.FindAllStringIndex(line, *budget+1)
	if !spend(len(flags), budget) {
		return false
	}
	for _, m := range flags {
		rest := line[m[1]:min(len(line), m[1]+secretWindow)]
		value, ok := literalValue(rest, true, true)
		if !ok || strings.HasPrefix(value, "-") {
			continue
		}
		// In prose, «pass --token when asked» goes on with more words.
		if _, after := cutWord(rest); prose {
			if next, _ := cutWord(after); next != "" && !strings.HasPrefix(next, "-") && next != `\` {
				continue
			}
		}
		return true
	}
	matches := secretAssignment.FindAllStringSubmatchIndex(line, *budget+1)
	if !spend(len(matches), budget) {
		return false
	}
	isName := func(m []int, value string) bool {
		return structured && line[m[6]:m[7]] == ":" && namesAResource(strings.ToLower(line[m[2]:m[3]]), value)
	}
	if hasTemplateLiteral(line, matches, budget, isName) {
		return true
	}
	if *budget < 0 {
		return false
	}
	for _, m := range matches {
		sep := line[m[6]:m[7]]
		// With `:` the name must start a key (line, list item or inline map);
		// «name: set the password: …» is a sentence.
		before := line[max(0, m[2]-secretWindow):m[2]]
		if sep == ":" && !startsKey(before) {
			continue
		}
		rest := line[m[1]:min(len(line), m[1]+secretWindow)]
		if sep == "=" && comparesText(before, rest) {
			continue
		}
		quoted := strings.HasPrefix(rest, `"`) || strings.HasPrefix(rest, "'")
		if kind == textSource && !quoted {
			continue
		}
		// Inside an inline map the value ends at the next comma or brace.
		if !quoted && inInlineMap(before) {
			if i := strings.IndexAny(rest, ",}"); i >= 0 {
				rest = rest[:i]
			}
		}
		if value, ok := literalValue(rest, oneWordOnly, sep == "="); ok && !isName(m, value) {
			return true
		}
	}
	return false
}

// comparesText: the match sits inside a quoted string that is then looked for
// or compared (`'token=present' not in output`).
func comparesText(before, rest string) bool {
	if before == "" {
		return false
	}
	q := before[len(before)-1]
	if q != '\'' && q != '"' {
		return false
	}
	end := strings.IndexByte(rest, q)
	return end >= 0 && stateWord.MatchString(rest[:end]) && membershipTest.MatchString(rest[end+1:])
}

func startsKey(before string) bool {
	b := strings.TrimSpace(strings.TrimRight(before, `"'`))
	b = strings.TrimSpace(strings.TrimLeft(b, "#;/ "))
	return b == "" || b == "-" || b == "export" || b == "- export" ||
		inInlineMap(before)
}

// inInlineMap: the key follows the `{` or `,` of a YAML or JSON map. The `{`
// of a shell `${VAR:-}` is not one.
func inInlineMap(before string) bool {
	b := strings.TrimSpace(strings.TrimRight(before, `"'`))
	return strings.HasSuffix(b, ",") || (strings.HasSuffix(b, "{") && !strings.HasSuffix(b, "${"))
}

// literalValue reads what follows the name, and reports whether it is the
// secret itself.
func literalValue(rest string, oneWordOnly, assigns bool) (string, bool) {
	rest = strings.TrimSpace(rest)
	if rest == "" {
		return "", false
	}
	var value string
	if q := rest[0]; q == '"' || q == '\'' {
		end := strings.IndexByte(rest[1:], q)
		if end < 0 {
			return "", false
		}
		value = rest[1 : 1+end]
	} else {
		if i := strings.Index(rest, " #"); i >= 0 {
			rest = rest[:i]
		}
		value = strings.TrimSpace(rest)
		if word, more := cutWord(value); strings.TrimSpace(more) != "" {
			// After `=` the value is one word (`key=value other=value`).
			if assigns {
				value = word
			} else if oneWordOnly {
				return "", false
			}
		}
		value = strings.TrimRight(value, `,;}"'`)
		if codeExpression.MatchString(value) {
			return "", false
		}
	}
	value = strings.TrimSpace(value)
	return value, longEnough(value)
}

// cutWord splits off the first word without copying the rest of the line.
func cutWord(s string) (word, rest string) {
	s = strings.TrimLeftFunc(s, unicode.IsSpace)
	if i := strings.IndexFunc(s, unicode.IsSpace); i >= 0 {
		return s[:i], s[i:]
	}
	return s, ""
}

// isPlaceholder: a reference, a template, a setting or a path — anything but
// the secret itself.
func isPlaceholder(v string) bool {
	if v == "" || notSecretValues[strings.ToLower(v)] || filePath.MatchString(v) {
		return true
	}
	for _, p := range []string{"$", "{", "[", "<", "!vault", "|", ">", "&", "%", "op://", "op-env://", "`", "(?"} {
		if strings.HasPrefix(v, p) {
			return true
		}
	}
	return strings.Contains(v, "{{") || strings.Contains(v, "${") || strings.Contains(v, "$(") || strings.Trim(v, "*.xX") == ""
}
