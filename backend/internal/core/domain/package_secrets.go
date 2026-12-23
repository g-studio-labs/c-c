package domain

import (
	"bytes"
	"path"
	"regexp"
	"strings"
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

// Values of a secret-looking name that are settings, not secrets.
var notSecretValues = map[string]bool{
	"true": true, "false": true, "yes": true, "no": true, "on": true, "off": true,
	"null": true, "none": true, "~": true, "always": true, "never": true,
	"on_create": true, "required": true, "optional": true, "omit": true,
	"*": true, "!": true, "!!": true,
}

func scanForSecrets(name string, content []byte) (code string, line int) {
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
		if lineHasSecret(l, kind, structured) {
			return ViolationPlaintextSecret, i + 1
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

// hasTemplateLiteral looks for a value written into the template that follows
// a secret name.
func hasTemplateLiteral(segment string, isName func(string) bool) bool {
	if !strings.Contains(segment, "(") && !strings.Contains(segment, "{{") {
		return false
	}
	for _, re := range []*regexp.Regexp{templateDefault, templateLiteral} {
		for _, m := range re.FindAllStringSubmatch(segment, -1) {
			if v := m[1] + m[2]; longEnough(v) && !isName(v) {
				return true
			}
		}
	}
	return false
}

func lineHasSecret(line string, kind textKind, structured bool) bool {
	for _, m := range urlCredential.FindAllStringSubmatch(line, -1) {
		if !isPlaceholder(m[1]) {
			return true
		}
	}
	for _, m := range authorizationHeader.FindAllStringSubmatch(line, -1) {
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
	for _, m := range secretFlag.FindAllStringIndex(line, -1) {
		rest := line[m[1]:min(len(line), m[1]+secretWindow)]
		value, ok := literalValue(rest, true, true)
		if !ok || strings.HasPrefix(value, "-") {
			continue
		}
		// In prose, «pass --token when asked» goes on with more words.
		if words := strings.Fields(rest); prose && len(words) > 1 && !strings.HasPrefix(words[1], "-") && words[1] != `\` {
			continue
		}
		return true
	}
	matches := secretAssignment.FindAllStringSubmatchIndex(line, -1)
	for n, m := range matches {
		key := strings.ToLower(line[m[2]:m[3]])
		sep := line[m[6]:m[7]]
		// With `:` the name must start a key (line, list item or inline map);
		// «name: set the password: …» is a sentence.
		before := line[max(0, m[2]-secretWindow):m[2]]
		isName := func(v string) bool { return structured && sep == ":" && namesAResource(key, v) }
		// The template of this name ends where the next key starts.
		end := min(len(line), m[1]+secretWindow)
		if n+1 < len(matches) {
			if next := matches[n+1][2]; next < end && followsComma(line[max(0, next-secretWindow):next]) {
				end = next
			}
		}
		if hasTemplateLiteral(line[m[1]:end], isName) {
			return true
		}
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
		if value, ok := literalValue(rest, oneWordOnly, sep == "="); ok && !isName(value) {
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

// followsComma: the next key of an inline map. Not `{`, which also opens a
// template.
func followsComma(before string) bool {
	return strings.HasSuffix(strings.TrimSpace(strings.TrimRight(before, `"'`)), ",")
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
		if words := strings.Fields(value); len(words) > 1 {
			// After `=` the value is one word (`key=value other=value`).
			if assigns {
				value = words[0]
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
