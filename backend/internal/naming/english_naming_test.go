package naming_test

import (
	"fmt"
	"go/ast"
	"go/parser"
	"go/token"
	"io/fs"
	"os"
	"path/filepath"
	"reflect"
	"sort"
	"strings"
	"testing"
	"unicode"
)

// Guard that enforces English naming for Go code identifiers and filenames across backend/
// (command-and-control-188). Comments, SQL queries, struct tags (such as GORM column mappings),
// and UI catalog strings are not code identifiers and are intentionally ignored.

var (
	spanishSuffixes5 = []string{"ado", "ada", "ados", "adas", "ido", "ida", "idos", "idas"}
	spanishSuffixes6 = []string{"cion", "ciones", "miento", "mientos", "ando", "iendo", "idad", "idades", "dora", "dores", "doras"}
)

type identifierFinding struct {
	key      string
	location string
	name     string
	matched  []string
}

type pathFinding struct {
	relPath string
	matched []string
}

type scanFindings struct {
	paths       map[string]pathFinding
	identifiers map[string]identifierFinding
}

type ratchetReport struct {
	allowlistOrderErrors []string
	newPaths             []pathFinding
	stalePaths           []string
	newIdentifiers       []identifierFinding
	staleIdentifiers     []string
}

func (r ratchetReport) ok() bool {
	return len(r.allowlistOrderErrors) == 0 &&
		len(r.newPaths) == 0 &&
		len(r.stalePaths) == 0 &&
		len(r.newIdentifiers) == 0 &&
		len(r.staleIdentifiers) == 0
}

func (r ratchetReport) formatFailure() string {
	var sections []string
	if len(r.allowlistOrderErrors) > 0 {
		sections = append(sections, "allowlist must remain strictly sorted without duplicates:\n  "+
			strings.Join(r.allowlistOrderErrors, "\n  "))
	}
	if len(r.newPaths) > 0 {
		var lines []string
		for _, p := range r.newPaths {
			lines = append(lines, fmt.Sprintf("%s (Spanish: %s)", p.relPath, strings.Join(p.matched, ", ")))
		}
		sections = append(sections, "new Spanish filenames/directories found (rename to English; do not add to legacySpanishPaths):\n  "+
			strings.Join(lines, "\n  "))
	}
	if len(r.newIdentifiers) > 0 {
		var lines []string
		for _, id := range r.newIdentifiers {
			lines = append(lines, fmt.Sprintf("%s: %s (Spanish: %s)", id.location, id.name, strings.Join(id.matched, ", ")))
		}
		sections = append(sections, "new Spanish Go identifiers found (rename to English; do not add to legacySpanishIdentifiers):\n  "+
			strings.Join(lines, "\n  "))
	}
	if len(r.stalePaths) > 0 {
		sections = append(sections, "stale entries in legacySpanishPaths (remove these lines so the allowlist only shrinks):\n  "+
			strings.Join(r.stalePaths, "\n  "))
	}
	if len(r.staleIdentifiers) > 0 {
		sections = append(sections, "stale entries in legacySpanishIdentifiers (remove these lines so the allowlist only shrinks):\n  "+
			strings.Join(r.staleIdentifiers, "\n  "))
	}
	return strings.Join(sections, "\n\n")
}

func hasSpanishDiacritic(word string) bool {
	return strings.ContainsAny(word, "áéíóúüñÁÉÍÓÚÜÑ")
}

func splitIdentifierWords(name string) []string {
	runes := []rune(name)
	var words []string
	var current []rune
	flush := func() {
		if len(current) > 0 {
			words = append(words, strings.ToLower(string(current)))
			current = nil
		}
	}
	for i := 0; i < len(runes); i++ {
		r := runes[i]
		if !unicode.IsLetter(r) {
			flush()
			continue
		}
		if len(current) > 0 {
			prev := current[len(current)-1]
			if unicode.IsLower(prev) && unicode.IsUpper(r) {
				flush()
			} else if unicode.IsUpper(prev) && unicode.IsUpper(r) && i+1 < len(runes) && unicode.IsLower(runes[i+1]) {
				// Keep pluralized acronyms together (e.g. URLs, IDs, SLAs, BasecampURLsIn).
				isAcronymPluralS := runes[i+1] == 's' &&
					(i+2 == len(runes) || !unicode.IsLetter(runes[i+2]) || unicode.IsUpper(runes[i+2]))
				if !isAcronymPluralS {
					flush()
				}
			}
		}
		current = append(current, r)
	}
	flush()
	return words
}

func spanishWordsIn(name string) []string {
	words := splitIdentifierWords(name)
	var hits []string
	for idx, w := range words {
		if hasSpanishDiacritic(w) {
			hits = append(hits, w)
			continue
		}
		if len(w) < 2 || englishAllowWords[w] {
			continue
		}
		if w == "el" {
			if len(words) > 1 && idx < len(words)-1 {
				hits = append(hits, w)
			}
			continue
		}
		if multiWordSpanishParticles[w] {
			if len(words) > 1 {
				hits = append(hits, w)
			}
			continue
		}
		if spanishVocabulary[w] {
			hits = append(hits, w)
			continue
		}
		if len(w) >= 7 && strings.HasSuffix(w, "mente") {
			hits = append(hits, w)
			continue
		}
		matched := false
		if len(w) >= 6 {
			for _, suffix := range spanishSuffixes6 {
				if strings.HasSuffix(w, suffix) {
					hits = append(hits, w)
					matched = true
					break
				}
			}
		}
		if !matched && len(w) >= 5 {
			for _, suffix := range spanishSuffixes5 {
				if strings.HasSuffix(w, suffix) {
					hits = append(hits, w)
					break
				}
			}
		}
	}
	return hits
}

func scanBackendTree(root string) (scanFindings, error) {
	findings := scanFindings{
		paths:       make(map[string]pathFinding),
		identifiers: make(map[string]identifierFinding),
	}
	err := filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		if err != nil || path == root {
			return err
		}
		name := d.Name()
		if strings.HasPrefix(name, ".") || name == "vendor" {
			if d.IsDir() {
				return filepath.SkipDir
			}
			return nil
		}
		rel, err := filepath.Rel(root, path)
		if err != nil {
			return err
		}
		rel = filepath.ToSlash(rel)

		if matched := spanishWordsIn(name); len(matched) > 0 {
			findings.paths[rel] = pathFinding{relPath: rel, matched: matched}
		}
		if d.IsDir() || !strings.HasSuffix(name, ".go") {
			return nil
		}

		fset := token.NewFileSet()
		file, err := parser.ParseFile(fset, path, nil, 0)
		if err != nil {
			return fmt.Errorf("parse %s: %w", rel, err)
		}

		recordIdent := func(id *ast.Ident) {
			if id == nil || id.Name == "" || id.Name == "_" {
				return
			}
			matched := spanishWordsIn(id.Name)
			if len(matched) == 0 {
				return
			}
			key := rel + ":" + id.Name
			if _, exists := findings.identifiers[key]; exists {
				return
			}
			pos := fset.Position(id.Pos())
			findings.identifiers[key] = identifierFinding{
				key:      key,
				location: fmt.Sprintf("%s:%d", rel, pos.Line),
				name:     id.Name,
				matched:  matched,
			}
		}
		recordFields := func(fl *ast.FieldList) {
			if fl == nil {
				return
			}
			for _, field := range fl.List {
				for _, id := range field.Names {
					recordIdent(id)
				}
			}
		}

		recordIdent(file.Name)
		ast.Inspect(file, func(n ast.Node) bool {
			switch x := n.(type) {
			case *ast.FuncDecl:
				recordIdent(x.Name)
				recordFields(x.Recv)
			case *ast.FuncType:
				recordFields(x.TypeParams)
				recordFields(x.Params)
				recordFields(x.Results)
			case *ast.TypeSpec:
				recordIdent(x.Name)
				recordFields(x.TypeParams)
			case *ast.StructType:
				// Only field.Names are checked; field.Tag (e.g. GORM column mappings) is ignored.
				recordFields(x.Fields)
			case *ast.InterfaceType:
				recordFields(x.Methods)
			case *ast.ValueSpec:
				for _, id := range x.Names {
					recordIdent(id)
				}
			case *ast.ImportSpec:
				if x.Name != nil && x.Name.Name != "." && x.Name.Name != "_" {
					recordIdent(x.Name)
				}
			case *ast.AssignStmt:
				if x.Tok == token.DEFINE {
					for _, lhs := range x.Lhs {
						if id, ok := lhs.(*ast.Ident); ok {
							recordIdent(id)
						}
					}
				}
			case *ast.RangeStmt:
				if x.Tok == token.DEFINE {
					if id, ok := x.Key.(*ast.Ident); ok {
						recordIdent(id)
					}
					if id, ok := x.Value.(*ast.Ident); ok {
						recordIdent(id)
					}
				}
			case *ast.LabeledStmt:
				recordIdent(x.Label)
			}
			return true
		})
		return nil
	})
	return findings, err
}

func checkSortedUnique(listName string, entries []string) []string {
	var errs []string
	for i := 1; i < len(entries); i++ {
		if entries[i] == entries[i-1] {
			errs = append(errs, fmt.Sprintf("%s contains duplicate %q", listName, entries[i]))
		} else if entries[i] < entries[i-1] {
			errs = append(errs, fmt.Sprintf("%s out of order: %q after %q", listName, entries[i], entries[i-1]))
		}
	}
	return errs
}

func evaluateRatchet(found scanFindings, allowedPaths, allowedIdentifiers []string) ratchetReport {
	var report ratchetReport
	report.allowlistOrderErrors = append(report.allowlistOrderErrors, checkSortedUnique("legacySpanishPaths", allowedPaths)...)
	report.allowlistOrderErrors = append(report.allowlistOrderErrors, checkSortedUnique("legacySpanishIdentifiers", allowedIdentifiers)...)

	allowedPathSet := make(map[string]bool, len(allowedPaths))
	for _, p := range allowedPaths {
		allowedPathSet[p] = true
		if _, exists := found.paths[p]; !exists {
			report.stalePaths = append(report.stalePaths, p)
		}
	}
	for rel, pf := range found.paths {
		if !allowedPathSet[rel] {
			report.newPaths = append(report.newPaths, pf)
		}
	}
	sort.Slice(report.newPaths, func(i, j int) bool {
		return report.newPaths[i].relPath < report.newPaths[j].relPath
	})

	allowedIdentSet := make(map[string]bool, len(allowedIdentifiers))
	for _, id := range allowedIdentifiers {
		allowedIdentSet[id] = true
		if _, exists := found.identifiers[id]; !exists {
			report.staleIdentifiers = append(report.staleIdentifiers, id)
		}
	}
	for key, idf := range found.identifiers {
		if !allowedIdentSet[key] {
			report.newIdentifiers = append(report.newIdentifiers, idf)
		}
	}
	sort.Slice(report.newIdentifiers, func(i, j int) bool {
		return report.newIdentifiers[i].key < report.newIdentifiers[j].key
	})

	return report
}

func TestBackendUsesEnglishNames(t *testing.T) {
	backendRoot := filepath.Join("..", "..")
	findings, err := scanBackendTree(backendRoot)
	if err != nil {
		t.Fatalf("failed to scan backend tree: %v", err)
	}
	report := evaluateRatchet(findings, legacySpanishPaths, legacySpanishIdentifiers)
	if !report.ok() {
		t.Fatalf("English naming guard failed:\n\n%s", report.formatFailure())
	}
}

func TestSplitIdentifierWords(t *testing.T) {
	cases := []struct {
		input string
		want  []string
	}{
		{"nombreVisible", []string{"nombre", "visible"}},
		{"subtarea_interna_test.go", []string{"subtarea", "interna", "test", "go"}},
		{"avisos-del-sistema.test.tsx", []string{"avisos", "del", "sistema", "test", "tsx"}},
		{"BasecampURLsIn", []string{"basecamp", "urls", "in"}},
		{"CheckSLAs", []string{"check", "slas"}},
		{"TestNoIDs", []string{"test", "no", "ids"}},
		{"reciénAsignados", []string{"recién", "asignados"}},
	}
	for _, tc := range cases {
		if got := splitIdentifierWords(tc.input); !reflect.DeepEqual(got, tc.want) {
			t.Errorf("splitIdentifierWords(%q) = %v, want %v", tc.input, got, tc.want)
		}
	}
}

func TestSpanishWordsIn(t *testing.T) {
	spanishCases := []string{
		"nombreVisible",
		"subtarea_interna_test.go",
		"bandeja.ts",
		"TestElTimbreSuenaEnUnSoloEscritorio",
		"reciénAsignados",
		"cambiarContraseña",
		"sincronizandoDatos",
		"autenticacionFallida",
		"desplazamientoMaximo",
		"visibilidadPublica",
		"automaticamente",
		"orgDelCanal",
		"EN_EL_MENU",
	}
	for _, name := range spanishCases {
		if hits := spanishWordsIn(name); len(hits) == 0 {
			t.Errorf("expected %q to be detected as Spanish, got no matches", name)
		}
	}

	englishCases := []string{
		"AccountHandler",
		"Agenda",
		"Actor",
		"AgentResolver",
		"BasecampTodoUncompleted",
		"Canonical",
		"CerebroSignatureHeader",
		"CheckSLAs",
		"Decision",
		"DocResponderHeader",
		"UserLoID",
		"english_naming_test.go",
	}
	for _, name := range englishCases {
		if hits := spanishWordsIn(name); len(hits) > 0 {
			t.Errorf("expected %q to pass as English, got false-positive matches %v", name, hits)
		}
	}
}

func TestGoRatchetCatchesViolationsRespectsTagsAndSQLAndShrinksAllowlist(t *testing.T) {
	dir := t.TempDir()

	// 1. Clean English code that maps Spanish database columns via struct tags and SQL strings,
	// and carries Spanish comments, must pass with an empty allowlist.
	cleanGo := `package repository

// Comentario en castellano permitido: se mapea en el borde hacia identificadores en inglés.
type UserRecord struct {
	DisplayName string ` + "`gorm:\"column:nombre_visible\" json:\"display_name\"`" + `
	CreatedAt   string ` + "`gorm:\"column:fecha_creacion\"`" + `
}

func FindActiveUsers() string {
	query := "SELECT nombre_visible, fecha_creacion FROM usuarios_activos WHERE borrado = false"
	return query
}
`
	cleanPath := filepath.Join(dir, "user_repository.go")
	if err := os.WriteFile(cleanPath, []byte(cleanGo), 0o600); err != nil {
		t.Fatal(err)
	}

	findings, err := scanBackendTree(dir)
	if err != nil {
		t.Fatal(err)
	}
	if report := evaluateRatchet(findings, nil, nil); !report.ok() {
		t.Fatalf("expected clean English file with Spanish SQL/tags/comments to pass, got:\n%s", report.formatFailure())
	}

	// 2. Synthetic mutation: adding a Spanish filename and Spanish identifiers must fail.
	spanishGo := `package repository

type filtroBandeja struct {
	soloAbiertas bool
}

func obtenerNombreVisible(usuarioActual string) string {
	mensajeSalida := usuarioActual
	return mensajeSalida
}
`
	spanishPath := filepath.Join(dir, "bandeja_entrada.go")
	if err := os.WriteFile(spanishPath, []byte(spanishGo), 0o600); err != nil {
		t.Fatal(err)
	}

	findings, err = scanBackendTree(dir)
	if err != nil {
		t.Fatal(err)
	}
	report := evaluateRatchet(findings, nil, nil)
	if report.ok() {
		t.Fatal("expected synthetic Spanish filename and identifiers to fail the guard")
	}
	if len(report.newPaths) != 1 || report.newPaths[0].relPath != "bandeja_entrada.go" {
		t.Fatalf("expected newPaths to report bandeja_entrada.go, got %+v", report.newPaths)
	}
	wantIdents := []string{
		"bandeja_entrada.go:filtroBandeja",
		"bandeja_entrada.go:mensajeSalida",
		"bandeja_entrada.go:obtenerNombreVisible",
		"bandeja_entrada.go:soloAbiertas",
		"bandeja_entrada.go:usuarioActual",
	}
	var gotIdents []string
	for _, id := range report.newIdentifiers {
		gotIdents = append(gotIdents, id.key)
	}
	if !reflect.DeepEqual(gotIdents, wantIdents) {
		t.Fatalf("got newIdentifiers %v, want %v", gotIdents, wantIdents)
	}

	// 3. Ratchet shrink check: once the legacy Spanish file is renamed/removed, leaving its
	// entries in the allowlist must fail with stalePaths and staleIdentifiers.
	if err := os.Remove(spanishPath); err != nil {
		t.Fatal(err)
	}
	findings, err = scanBackendTree(dir)
	if err != nil {
		t.Fatal(err)
	}
	staleReport := evaluateRatchet(findings, []string{"bandeja_entrada.go"}, wantIdents)
	if staleReport.ok() {
		t.Fatal("expected stale allowlist entries to fail the ratchet check")
	}
	if !reflect.DeepEqual(staleReport.stalePaths, []string{"bandeja_entrada.go"}) {
		t.Fatalf("unexpected stalePaths: %v", staleReport.stalePaths)
	}
	if !reflect.DeepEqual(staleReport.staleIdentifiers, wantIdents) {
		t.Fatalf("unexpected staleIdentifiers: %v", staleReport.staleIdentifiers)
	}
}
