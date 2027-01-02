package domain

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"io"
	"path"
	"sort"
	"strings"
	"time"
	"unicode"
	"unicode/utf8"
)

// The contract of this file is written in docs/integrations/provisioning.md
// («Paquetes»): cac-mcp builds against it.

const (
	// The uploaded tar.gz.
	MaxPackageArchiveBytes = 3 << 20
	// Everything inside it, decompressed.
	MaxPackageBytes     = 10 << 20
	MaxPackageFileBytes = 2 << 20
	// Tar entries, directories included.
	MaxPackageEntries = 2000
	maxPackagePath    = 400
	maxViolations     = 50
)

const (
	ViolationBadArchive         = "bad-archive"
	ViolationUnsupportedEntry   = "unsupported-entry"
	ViolationUnsafePath         = "unsafe-path"
	ViolationDuplicatePath      = "duplicate-path"
	ViolationForbiddenDir       = "forbidden-directory"
	ViolationEnvFile            = "env-file"
	ViolationTooManySecretNames = "too-many-secret-names"
	ViolationCredentialsFile    = "credentials-file"
	ViolationPrivateKey         = "private-key"
	ViolationPlaintextSecret    = "plaintext-secret"
	ViolationSymlinkEscapes     = "symlink-escapes"
	ViolationSymlinkTarget      = "symlink-target"
	ViolationFileTooLarge       = "file-too-large"
	ViolationTooLarge           = "package-too-large"
	ViolationTooManyFiles       = "too-many-files"
	ViolationEmpty              = "empty-package"
)

// PackageViolation says which file and why. It never carries file content:
// what was found is exactly what must not travel back or reach a log.
type PackageViolation struct {
	Path string `json:"path,omitempty"`
	Code string `json:"code"`
	Line int    `json:"line,omitempty"`
	// Which rule of the manifest or the requirements; a fixed phrase.
	Detail string `json:"detail,omitempty"`
}

type PackageRejection struct {
	Violations []PackageViolation `json:"violations"`
}

var ErrPackageRejected = errors.New("package-rejected")

func (r *PackageRejection) Error() string { return ErrPackageRejected.Error() }
func (r *PackageRejection) Unwrap() error { return ErrPackageRejected }

const (
	PackageModeFile       = "644"
	PackageModeExecutable = "755"
	PackageModeLink       = "link"
)

// PackageFile is one entry of a version. For a link, Sha256 and Size are those
// of its target string.
type PackageFile struct {
	Path   string `json:"path"`
	Mode   string `json:"mode"`
	Size   int    `json:"size"`
	Sha256 string `json:"sha256"`
	Target string `json:"target,omitempty"`
}

// PackageBundle is an accepted upload, already rebuilt in canonical form:
// nothing of the original container survives (order, dates, owners, extra
// records), so what is stored is exactly what was checked.
type PackageBundle struct {
	Hash      string
	Size      int
	Files     []PackageFile
	Playbooks []PackagePlaybook
	Archive   []byte
}

type packageEntry struct {
	PackageFile
	content []byte
}

type inspector struct {
	violations []PackageViolation
}

func (in *inspector) add(p, code string, line int) {
	if len(in.violations) < maxViolations {
		in.violations = append(in.violations, PackageViolation{Path: p, Code: code, Line: line})
	}
}

func (in *inspector) addDetail(p, code, detail string) {
	if len(in.violations) < maxViolations {
		in.violations = append(in.violations, PackageViolation{Path: p, Code: code, Detail: detail})
	}
}

func (in *inspector) reject(p, code string) error {
	in.add(p, code, 0)
	return &PackageRejection{Violations: in.violations}
}

// InspectPackage reads a tar.gz and either returns its canonical bundle or a
// *PackageRejection. Every size is bounded while reading, never trusted from a
// header: a gzip or a sparse bomb stops at the limit.
func InspectPackage(archive []byte) (*PackageBundle, error) {
	in := &inspector{}
	if len(archive) > MaxPackageArchiveBytes {
		return nil, in.reject("", ViolationTooLarge)
	}
	gz, err := gzip.NewReader(bytes.NewReader(archive))
	if err != nil {
		return nil, in.reject("", ViolationBadArchive)
	}
	// Room for the tar headers and padding on top of the content.
	stream := &io.LimitedReader{R: gz, N: MaxPackageBytes + MaxPackageEntries*1536 + 1}
	tr := tar.NewReader(stream)

	entries := map[string]*packageEntry{}
	// Lowercased: two names that differ only in case are one file on macOS.
	seen := map[string]bool{}
	total, count := 0, 0
	for {
		h, err := tr.Next()
		if stream.N <= 0 {
			return nil, in.reject("", ViolationTooLarge)
		}
		if errors.Is(err, io.EOF) {
			break
		}
		if err != nil {
			return nil, in.reject("", ViolationBadArchive)
		}
		if h.Typeflag == tar.TypeXGlobalHeader {
			continue
		}
		count++
		if count > MaxPackageEntries {
			return nil, in.reject("", ViolationTooManyFiles)
		}
		name := strings.TrimPrefix(h.Name, "./")
		if h.Typeflag == tar.TypeDir {
			name = strings.TrimSuffix(name, "/")
			if name == "" || name == "." {
				continue
			}
		}
		if !safePackagePath(name) {
			in.add(name, ViolationUnsafePath, 0)
			continue
		}
		if forbiddenDir(name, h.Typeflag == tar.TypeDir) {
			in.add(name, ViolationForbiddenDir, 0)
			continue
		}
		if h.Typeflag == tar.TypeDir {
			continue
		}
		low := strings.ToLower(name)
		if seen[low] {
			in.add(name, ViolationDuplicatePath, 0)
			continue
		}
		seen[low] = true

		e := &packageEntry{PackageFile: PackageFile{Path: name, Mode: PackageModeFile}}
		switch h.Typeflag {
		case tar.TypeReg:
			content, err := io.ReadAll(io.LimitReader(tr, MaxPackageFileBytes+1))
			if stream.N <= 0 {
				return nil, in.reject(name, ViolationTooLarge)
			}
			if err != nil {
				return nil, in.reject(name, ViolationBadArchive)
			}
			if len(content) > MaxPackageFileBytes {
				return nil, in.reject(name, ViolationFileTooLarge)
			}
			total += len(content)
			if total > MaxPackageBytes {
				return nil, in.reject(name, ViolationTooLarge)
			}
			if h.Mode&0o111 != 0 {
				e.Mode = PackageModeExecutable
			}
			e.content = content
		case tar.TypeSymlink:
			e.Mode, e.Target, e.content = PackageModeLink, h.Linkname, []byte(h.Linkname)
		default:
			in.add(name, ViolationUnsupportedEntry, 0)
			continue
		}
		e.Size = len(e.content)
		sum := sha256.Sum256(e.content)
		e.Sha256 = hex.EncodeToString(sum[:])
		entries[name] = e
	}

	dirs := map[string]bool{}
	for name := range entries {
		for d := path.Dir(name); d != "."; d = path.Dir(d) {
			dirs[d] = true
		}
	}
	names := make([]string, 0, len(entries))
	for name := range entries {
		names = append(names, name)
	}
	sort.Strings(names)
	var manifest *packageManifest
	var excluded []string
	if len(entries) > 0 {
		if manifest = readManifest(entries, in); manifest != nil {
			excluded = manifest.Exclude
		}
		checkRequirements(entries, in)
	}
	budget := maxSecretNames
	for _, name := range names {
		e := entries[name]
		// Never published, so there is nothing to look at.
		if ExcludedFromPackage(name, excluded) {
			in.add(name, ViolationExcludedFile, 0)
			continue
		}
		// A file that is also a directory, or anything under a link: what
		// lands on disk would depend on the order of extraction.
		if dirs[name] {
			in.add(name, ViolationDuplicatePath, 0)
		}
		if e.Mode == PackageModeLink {
			if code := checkLink(name, e.Target, entries, dirs); code != "" {
				in.add(name, code, 0)
			}
			continue
		}
		if code := forbiddenFileName(name); code != "" {
			in.add(name, code, 0)
			continue
		}
		code, line := scanForSecrets(name, e.content, &budget)
		if code != "" {
			in.add(name, code, line)
		}
		if code == ViolationTooManySecretNames {
			break
		}
	}
	if len(entries) == 0 && len(in.violations) == 0 {
		return nil, in.reject("", ViolationEmpty)
	}
	if len(in.violations) > 0 {
		return nil, &PackageRejection{Violations: in.violations}
	}
	bundle, err := buildBundle(names, entries)
	if err == nil {
		bundle.Playbooks = manifest.list()
	}
	return bundle, err
}

// An absolute path has an empty first segment.
func safePackagePath(name string) bool {
	if name == "" || len(name) > maxPackagePath || !utf8.ValidString(name) ||
		strings.ContainsRune(name, '\\') ||
		strings.IndexFunc(name, unicode.IsControl) >= 0 {
		return false
	}
	for _, seg := range strings.Split(name, "/") {
		if seg == "" || seg == "." || seg == ".." || len(seg) > 255 {
			return false
		}
	}
	return true
}

func forbiddenDir(name string, isDir bool) bool {
	segs := strings.Split(strings.ToLower(name), "/")
	for i, s := range segs {
		// A `.git` file is a worktree pointer: it goes too.
		if s == ".git" || (s == ".venv" && (isDir || i < len(segs)-1)) {
			return true
		}
	}
	return false
}

func forbiddenFileName(name string) string {
	base := strings.ToLower(path.Base(name))
	switch base {
	case ".env.example", ".env.sample", ".env.template":
		return ""
	}
	if strings.HasPrefix(base, ".env.") || strings.HasSuffix(base, ".env") {
		return ViolationEnvFile
	}
	switch base {
	case "id_rsa", "id_dsa", "id_ecdsa", "id_ed25519", "id_ecdsa_sk", "id_ed25519_sk":
		return ViolationPrivateKey
	case ".netrc", ".pgpass", ".vault_pass", ".vault-pass", "vault_pass", "vault-pass",
		".vault_password", "vault_password", ".vault_pass.txt", "vault_pass.txt":
		return ViolationCredentialsFile
	}
	switch path.Ext(base) {
	case ".p12", ".pfx", ".jks", ".keystore", ".ppk":
		return ViolationPrivateKey
	}
	return ""
}

// checkLink accepts only a link that resolves, without crossing another link,
// to a file or directory of the package that does not contain the link itself.
// No chains, so no sequence of links can add up to an escape or a loop.
func checkLink(name, target string, entries map[string]*packageEntry, dirs map[string]bool) string {
	if target == "" || strings.HasPrefix(target, "/") || strings.ContainsRune(target, '\\') ||
		!utf8.ValidString(target) || strings.IndexFunc(target, unicode.IsControl) >= 0 {
		return ViolationSymlinkEscapes
	}
	var cur []string
	if d := path.Dir(name); d != "." {
		cur = strings.Split(d, "/")
	}
	for _, seg := range strings.Split(strings.TrimSuffix(target, "/"), "/") {
		switch seg {
		case "", ".":
		case "..":
			if len(cur) == 0 {
				return ViolationSymlinkEscapes
			}
			cur = cur[:len(cur)-1]
		default:
			cur = append(cur, seg)
			if e := entries[strings.Join(cur, "/")]; e != nil && e.Mode == PackageModeLink {
				return ViolationSymlinkTarget
			}
		}
	}
	dest := strings.Join(cur, "/")
	if dest == "" || strings.HasPrefix(name, dest+"/") || (entries[dest] == nil && !dirs[dest]) {
		return ViolationSymlinkTarget
	}
	return ""
}

// PackageHash: SHA-256 over one line per entry, sorted by the bytes of the
// path: `<mode> <sha256 of the content> <path>\n`.
func PackageHash(files []PackageFile) string {
	sorted := append([]PackageFile(nil), files...)
	sort.Slice(sorted, func(i, j int) bool { return sorted[i].Path < sorted[j].Path })
	h := sha256.New()
	for _, f := range sorted {
		h.Write([]byte(f.Mode + " " + f.Sha256 + " " + f.Path + "\n"))
	}
	return hex.EncodeToString(h.Sum(nil))
}

func buildBundle(names []string, entries map[string]*packageEntry) (*PackageBundle, error) {
	var buf bytes.Buffer
	gz := gzip.NewWriter(&buf)
	tw := tar.NewWriter(gz)
	out := &PackageBundle{}
	for _, name := range names {
		e := entries[name]
		h := &tar.Header{Name: name, Mode: 0o644, ModTime: time.Unix(0, 0), Format: tar.FormatPAX}
		switch e.Mode {
		case PackageModeLink:
			h.Typeflag, h.Linkname, h.Mode = tar.TypeSymlink, e.Target, 0o777
		default:
			h.Typeflag, h.Size = tar.TypeReg, int64(len(e.content))
			if e.Mode == PackageModeExecutable {
				h.Mode = 0o755
			}
			out.Size += len(e.content)
		}
		if err := tw.WriteHeader(h); err != nil {
			return nil, err
		}
		if h.Typeflag == tar.TypeReg {
			if _, err := tw.Write(e.content); err != nil {
				return nil, err
			}
		}
		out.Files = append(out.Files, e.PackageFile)
	}
	if err := tw.Close(); err != nil {
		return nil, err
	}
	if err := gz.Close(); err != nil {
		return nil, err
	}
	out.Archive = buf.Bytes()
	out.Hash = PackageHash(out.Files)
	return out, nil
}

// ─── What changed ─────────────────────────────────────────────────────────────

const (
	ChangeAdded    = "added"
	ChangeModified = "modified"
	ChangeRemoved  = "removed"
)

type PackageChange struct {
	Path   string `json:"path"`
	Change string `json:"change"`
}

// DiffPackageFiles lists what `next` changes against `prev`, sorted by path. A
// change of mode alone is a modification.
func DiffPackageFiles(prev, next []PackageFile) []PackageChange {
	before := map[string]PackageFile{}
	for _, f := range prev {
		before[f.Path] = f
	}
	out := []PackageChange{}
	for _, f := range next {
		old, ok := before[f.Path]
		switch {
		case !ok:
			out = append(out, PackageChange{Path: f.Path, Change: ChangeAdded})
		case old.Sha256 != f.Sha256 || old.Mode != f.Mode:
			out = append(out, PackageChange{Path: f.Path, Change: ChangeModified})
		}
		delete(before, f.Path)
	}
	for p := range before {
		out = append(out, PackageChange{Path: p, Change: ChangeRemoved})
	}
	sort.Slice(out, func(i, j int) bool { return out[i].Path < out[j].Path })
	return out
}
