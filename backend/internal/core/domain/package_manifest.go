package domain

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"errors"
	"fmt"
	"io"
	"path"
	"regexp"
	"slices"
	"strconv"
	"strings"

	"gopkg.in/yaml.v3"
)

// What a package must carry besides its playbooks. The manifest rules mirror
// the ones the client applies (`parse_manifest` in mcp/src/ansible.rs), so a
// published package never fails to load.

const (
	PackageManifestFile   = "cac.playbooks.yml"
	PackagePythonDeps     = "requirements.txt"
	PackageCollectionDeps = "requirements.yml"
	packageVenv           = ".venv"
	maxManifestBytes      = 256 << 10
	maxManifestPlaybooks  = 200
	maxExcludePatterns    = 100
	rollbackManual        = "manual"
)

const (
	ViolationManifestMissing     = "manifest-missing"
	ViolationBadManifest         = "bad-manifest"
	ViolationRequirementsMissing = "requirements-missing"
	ViolationRequirementUnpinned = "requirement-not-pinned"
	ViolationExcludedFile        = "excluded-file"
)

// PackagePlaybook is one entry of the manifest, as a list to choose from.
type PackagePlaybook struct {
	ID          string `json:"id"`
	Name        string `json:"name"`
	File        string `json:"file"`
	Description string `json:"description,omitempty"`
	Hosts       string `json:"hosts,omitempty"`
	Risk        string `json:"risk"`
	Verify      string `json:"verify,omitempty"`
	Rollback    string `json:"rollback,omitempty"`
}

type manifestVar struct {
	Name     string    `yaml:"name"`
	From     *string   `yaml:"from"`
	Secret   yaml.Node `yaml:"secret"`
	Required yaml.Node `yaml:"required"`
	Default  any       `yaml:"default"`
	Type     *string   `yaml:"type"`
}

type manifestPlaybook struct {
	ID           string        `yaml:"id"`
	File         string        `yaml:"file"`
	Name         string        `yaml:"name"`
	Description  string        `yaml:"description"`
	Hosts        string        `yaml:"hosts"`
	Risk         string        `yaml:"risk"`
	Verify       string        `yaml:"verify"`
	Rollback     string        `yaml:"rollback"`
	Become       yaml.Node     `yaml:"become"`
	BecomeRef    *string       `yaml:"become_password_ref"`
	BecomeRefAlt *string       `yaml:"becomePasswordRef"`
	BecomeFrom   *string       `yaml:"become_password_from"`
	BecomeAlt    *string       `yaml:"becomePasswordFrom"`
	Vars         []manifestVar `yaml:"vars"`
}

type packageManifest struct {
	Version   int                `yaml:"version"`
	Venv      string             `yaml:"venv"`
	Inventory string             `yaml:"inventory"`
	Exclude   []string           `yaml:"exclude"`
	Playbooks []manifestPlaybook `yaml:"playbooks"`
}

// decodeOneDocument: a second YAML document is an error for the client too.
func decodeOneDocument(content []byte, out any) error {
	dec := yaml.NewDecoder(bytes.NewReader(content))
	if err := dec.Decode(out); err != nil {
		return err
	}
	var extra any
	if err := dec.Decode(&extra); !errors.Is(err, io.EOF) {
		return errors.New("more than one document")
	}
	return nil
}

// clientBool: the client reads YAML 1.2, where only true and false are
// booleans; `yes`, a quoted "true" or an empty value stop it from loading the
// manifest. An absent key is false.
func clientBool(n yaml.Node) (value, ok bool) {
	if n.Kind == yaml.AliasNode {
		n = *n.Alias
	}
	if n.IsZero() {
		return false, true
	}
	return strings.EqualFold(n.Value, "true"), n.ShortTag() == "!!bool"
}

// secretVarName: the same names the secret scan looks at.
var secretVarName = regexp.MustCompile(`(?i)(password|passwd|passphrase|secret|token|secret_?key|api_?key|access_key|private_key|_pass|_pwd)$`)

// hasLiteral: a default that is a value and not a reference or a setting.
func hasLiteral(v any) bool {
	switch d := v.(type) {
	case nil:
		return false
	case []any:
		return slices.ContainsFunc(d, hasLiteral)
	case map[string]any:
		for _, x := range d {
			if hasLiteral(x) {
				return true
			}
		}
		return false
	}
	return longEnough(fmt.Sprint(v))
}

// hasMergeKey: the client does not apply `<<`, so it would read something else.
func hasMergeKey(n *yaml.Node) bool {
	if n.ShortTag() == "!!merge" {
		return true
	}
	for _, c := range n.Content {
		if hasMergeKey(c) {
			return true
		}
	}
	return false
}

// readManifest returns the manifest, or nil after saying why. The details are
// fixed phrases and positions, never a quote from the file.
func readManifest(entries map[string]*packageEntry, in *inspector) *packageManifest {
	e := entries[PackageManifestFile]
	if e == nil || e.Mode == PackageModeLink {
		in.add(PackageManifestFile, ViolationManifestMissing, 0)
		return nil
	}
	bad := func(detail string) {
		in.addDetail(PackageManifestFile, ViolationBadManifest, detail)
	}
	var m packageManifest
	if len(e.content) > maxManifestBytes || decodeOneDocument(e.content, &m) != nil {
		bad("not a readable manifest")
		return nil
	}
	var tree yaml.Node
	if decodeOneDocument(e.content, &tree) == nil && hasMergeKey(&tree) {
		bad("merge keys (<<) are not supported")
	}
	if m.Version != 2 {
		bad("version must be 2")
		return nil
	}
	// The client puts <venv>/bin first on the PATH: anything else would let the
	// package supply its own binaries.
	if m.Venv != "" && m.Venv != packageVenv {
		bad("venv must be .venv")
	}
	if len(m.Exclude) > maxExcludePatterns {
		bad("too many exclude patterns")
		m.Exclude = nil
	}
	for i, p := range m.Exclude {
		if !validExclude(p) {
			bad("exclude[" + strconv.Itoa(i) + "] is not a valid pattern")
		}
	}
	if len(m.Playbooks) == 0 || len(m.Playbooks) > maxManifestPlaybooks {
		bad("playbooks must list from 1 to 200 entries")
		return &m
	}
	risks := map[string]string{}
	for i, p := range m.Playbooks {
		at := "playbooks[" + strconv.Itoa(i) + "]: "
		if _, repeated := risks[p.ID]; repeated || !PlaybookIDPattern.MatchString(p.ID) {
			bad(at + "id is repeated or not an id")
		}
		risks[p.ID] = p.Risk
		if p.Name == "" {
			bad(at + "name is required")
		}
		file := strings.TrimPrefix(p.File, "./")
		if !safePackagePath(file) || entries[file] == nil {
			bad(at + "file is not in the package")
		}
		if p.Risk != RiskRead && p.Risk != RiskChange && p.Risk != RiskDestructive {
			bad(at + "risk must be read, change or destructive")
		}
		if p.BecomeRef != nil || p.BecomeRefAlt != nil {
			bad(at + "use become_password_from, not a reference")
		}
		if _, ok := clientBool(p.Become); !ok {
			bad(at + "become must be true or false")
		}
		if p.BecomeFrom != nil && p.BecomeAlt != nil {
			bad(at + "become_password_from is written twice")
		}
		for _, from := range []*string{p.BecomeFrom, p.BecomeAlt} {
			if from != nil && !SecretNamePattern.MatchString(*from) {
				bad(at + "become_password_from is not the name of a secret")
			}
		}
		for j, v := range p.Vars {
			where := at + "vars[" + strconv.Itoa(j) + "] "
			secret, secretOK := clientBool(v.Secret)
			if _, requiredOK := clientBool(v.Required); !secretOK || !requiredOK {
				bad(where + "secret and required must be true or false")
			}
			switch {
			case !VarNamePattern.MatchString(v.Name):
				bad(where + "has no valid name")
			case v.From != nil && !SecretNamePattern.MatchString(*v.From):
				bad(where + "from is not the name of a secret")
			case (secret || v.From != nil) && v.Default != nil:
				bad(where + "is secret and cannot have a default")
			case secretVarName.MatchString(v.Name) && hasLiteral(v.Default):
				bad(where + "is named like a secret and cannot have a literal default")
			case v.Type != nil && *v.Type != "list":
				bad(where + "type can only be list")
			case v.Type != nil && v.Default != nil:
				if _, ok := v.Default.([]any); !ok {
					bad(where + "is a list and its default is not")
				}
			}
		}
	}
	for i, p := range m.Playbooks {
		if p.Risk != RiskChange && p.Risk != RiskDestructive {
			continue
		}
		at := "playbooks[" + strconv.Itoa(i) + "]: "
		if risks[p.Verify] != RiskRead {
			bad(at + "verify must name a read playbook")
		}
		if _, known := risks[p.Rollback]; !known && p.Rollback != rollbackManual {
			bad(at + "rollback must name a playbook or be manual")
		}
	}
	return &m
}

func (m *packageManifest) list() []PackagePlaybook {
	out := make([]PackagePlaybook, 0, len(m.Playbooks))
	for _, p := range m.Playbooks {
		out = append(out, PackagePlaybook{ID: p.ID, Name: p.Name, File: strings.TrimPrefix(p.File, "./"),
			Description: p.Description, Hosts: p.Hosts, Risk: p.Risk, Verify: p.Verify, Rollback: p.Rollback})
	}
	return out
}

// ─── exclude ──────────────────────────────────────────────────────────────────

func validExclude(p string) bool {
	trimmed := strings.TrimSuffix(p, "/")
	return safePackagePath(trimmed) && !strings.Contains(p, "[") && !strings.Contains(p, "**")
}

// ExcludedFromPackage: whoever packs leaves these files out, and the server
// refuses them. A pattern with a `/` in it starts at the root; one without
// matches a name at any depth. `*` and `?` do not cross a `/`. Matching a
// directory takes everything under it; a trailing `/` matches only
// directories.
func ExcludedFromPackage(file string, patterns []string) bool {
	segs := strings.Split(file, "/")
	for _, pattern := range patterns {
		dirOnly := strings.HasSuffix(pattern, "/")
		pattern = strings.TrimSuffix(pattern, "/")
		anchored := strings.Contains(pattern, "/")
		for i := range segs {
			if dirOnly && i == len(segs)-1 {
				break
			}
			candidate := segs[i]
			if anchored {
				candidate = strings.Join(segs[:i+1], "/")
			}
			if ok, _ := path.Match(pattern, candidate); ok {
				return true
			}
		}
	}
	return false
}

// ─── Dependencies ─────────────────────────────────────────────────────────────

var (
	// `name==version` and nothing else: no options, no URLs, no index of its own.
	pinnedPython     = regexp.MustCompile(`^([A-Za-z0-9][A-Za-z0-9._-]*)(\[[A-Za-z0-9._,-]+\])?==[0-9]+(\.[0-9]+)*([.-]?(a|b|rc|post|dev)[0-9]*)?(\s+#.*)?$`)
	pinnedCollection = regexp.MustCompile(`^(v?[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?|[0-9a-f]{40})$`)
)

func checkRequirements(entries map[string]*packageEntry, in *inspector) {
	py := entries[PackagePythonDeps]
	if py == nil || py.Mode == PackageModeLink {
		in.add(PackagePythonDeps, ViolationRequirementsMissing, 0)
	} else {
		core := false
		for i, line := range strings.Split(string(py.content), "\n") {
			line = strings.TrimSpace(line)
			if line == "" || strings.HasPrefix(line, "#") {
				continue
			}
			m := pinnedPython.FindStringSubmatch(line)
			if m == nil {
				in.add(PackagePythonDeps, ViolationRequirementUnpinned, i+1)
				continue
			}
			core = core || strings.EqualFold(strings.ReplaceAll(m[1], "_", "-"), "ansible-core")
		}
		if !core {
			in.addDetail(PackagePythonDeps, ViolationRequirementsMissing, "ansible-core==X.Y.Z is required")
		}
	}

	col := entries[PackageCollectionDeps]
	if col == nil {
		return
	}
	unpinned := func(line int) { in.add(PackageCollectionDeps, ViolationRequirementUnpinned, line) }
	var doc yaml.Node
	if col.Mode == PackageModeLink || decodeOneDocument(col.content, &doc) != nil || len(doc.Content) != 1 {
		unpinned(0)
		return
	}
	check := func(list *yaml.Node) {
		if list.Kind != yaml.SequenceNode {
			unpinned(list.Line)
			return
		}
		for _, item := range list.Content {
			var dep struct {
				Version string `yaml:"version"`
			}
			if item.Kind != yaml.MappingNode || item.Decode(&dep) != nil || !pinnedCollection.MatchString(dep.Version) {
				unpinned(item.Line)
			}
		}
	}
	switch root := doc.Content[0]; root.Kind {
	case yaml.SequenceNode:
		check(root)
	case yaml.MappingNode:
		for i := 0; i+1 < len(root.Content); i += 2 {
			if key := root.Content[i].Value; key != "collections" && key != "roles" {
				unpinned(root.Content[i].Line)
				continue
			}
			check(root.Content[i+1])
		}
	default:
		unpinned(root.Line)
	}
}

// SecretVars: los nombres que el manifiesto de una versión publicada declara
// secretos, por `secret` o porque su valor sale de una referencia (`from`).
func SecretVars(archive []byte) (SecretNames, error) {
	gz, err := gzip.NewReader(bytes.NewReader(archive))
	if err != nil {
		return nil, err
	}
	tr := tar.NewReader(gz)
	for {
		h, err := tr.Next()
		if errors.Is(err, io.EOF) {
			return nil, errors.New("the package has no manifest")
		}
		if err != nil {
			return nil, err
		}
		if strings.TrimPrefix(h.Name, "./") != PackageManifestFile {
			continue
		}
		content, err := io.ReadAll(io.LimitReader(tr, maxManifestBytes))
		if err != nil {
			return nil, err
		}
		var manifest packageManifest
		if err := decodeOneDocument(content, &manifest); err != nil {
			return nil, err
		}
		names := SecretNames{}
		for _, playbook := range manifest.Playbooks {
			for _, v := range playbook.Vars {
				if secret, _ := clientBool(v.Secret); secret || v.From != nil {
					names.Add(v.Name)
					if v.From != nil {
						names.Add(*v.From)
					}
				}
			}
		}
		return names, nil
	}
}
