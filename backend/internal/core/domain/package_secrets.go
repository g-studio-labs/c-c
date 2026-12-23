package domain

import (
	"bytes"
	"path"
	"regexp"
	"slices"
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
	for i, l := range strings.Split(string(content), "\n") {
		if lineHasSecret(l, kind) {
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
	// Prose and shell: a literal is a single word.
	textWords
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
	case ext == ".md" || ext == ".sh" || shebang != "":
		return textWords
	}
	return textData
}

func lineAt(content []byte, offset int) int {
	return bytes.Count(content[:offset], []byte("\n")) + 1
}

// Keys that carry the *name* of a Kubernetes Secret, not its content.
var secretNameKeys = []string{"configsecret", "existingsecret", "tlssecret"}

func lineHasSecret(line string, kind textKind) bool {
	for _, m := range urlCredential.FindAllStringSubmatch(line, -1) {
		if !isPlaceholder(m[1]) {
			return true
		}
	}
	trimmed := strings.TrimSpace(line)
	// In a comment or in prose only a single word counts: «password: see the
	// vault» is a sentence, «password: hunter2» is a password.
	oneWordOnly := kind == textWords || strings.HasPrefix(trimmed, "#") || strings.HasPrefix(trimmed, ";") || strings.HasPrefix(trimmed, "//")
	for _, m := range secretAssignment.FindAllStringSubmatchIndex(line, -1) {
		key := strings.ToLower(line[m[2]:m[3]])
		if slices.ContainsFunc(secretNameKeys, func(s string) bool { return strings.HasSuffix(key, s) }) {
			continue
		}
		sep := line[m[6]:m[7]]
		// With `:` the name must start a key (line, list item or inline map);
		// «name: set the password: …» is a sentence.
		before := line[max(0, m[2]-secretWindow):m[2]]
		if sep == ":" && !startsKey(before) {
			continue
		}
		rest := line[m[1]:min(len(line), m[1]+secretWindow)]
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
		if isLiteralSecret(rest, oneWordOnly, sep == "=") {
			return true
		}
	}
	return false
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

func isLiteralSecret(rest string, oneWordOnly, assigns bool) bool {
	rest = strings.TrimSpace(rest)
	if rest == "" {
		return false
	}
	var value string
	if q := rest[0]; q == '"' || q == '\'' {
		end := strings.IndexByte(rest[1:], q)
		if end < 0 {
			return false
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
				return false
			}
		}
		value = strings.TrimRight(value, `,;}"'`)
		if codeExpression.MatchString(value) {
			return false
		}
	}
	value = strings.TrimSpace(value)
	// Under four characters it is a setting or a test fixture.
	return len(value) >= 4 && !isPlaceholder(value)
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
