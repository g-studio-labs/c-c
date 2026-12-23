package domain

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"runtime"
	"slices"
	"strconv"
	"strings"
	"testing"
	"time"
)

type tarFile struct {
	name, body, link string
	mode             int64
	typ              byte
	format           tar.Format
}

const (
	testManifest     = "version: 2\nvenv: .venv\nplaybooks:\n  - { id: site, name: Site, file: site.yml, risk: read }\n"
	testRequirements = "ansible-core==2.20.10\n"
)

// complete adds the files every package must carry, unless the case brings its
// own. An empty upload stays empty.
func complete(files []tarFile) []tarFile {
	if len(files) == 0 {
		return nil
	}
	for _, base := range []tarFile{
		{name: "site.yml", body: "- hosts: all\n"},
		{name: PackageManifestFile, body: testManifest},
		{name: PackagePythonDeps, body: testRequirements},
	} {
		if !slices.ContainsFunc(files, func(f tarFile) bool { return strings.TrimPrefix(f.name, "./") == base.name }) {
			files = append(files, base)
		}
	}
	return files
}

func tarGz(t *testing.T, files ...tarFile) []byte {
	t.Helper()
	return rawTarGz(t, complete(files)...)
}

func rawTarGz(t *testing.T, files ...tarFile) []byte {
	t.Helper()
	var buf bytes.Buffer
	gz := gzip.NewWriter(&buf)
	tw := tar.NewWriter(gz)
	for _, f := range files {
		h := &tar.Header{Name: f.name, Mode: f.mode, Typeflag: f.typ, Linkname: f.link, Format: tar.FormatPAX}
		if f.format != 0 {
			h.Format = f.format
		}
		if h.Typeflag == 0 {
			h.Typeflag = tar.TypeReg
			if f.link != "" {
				h.Typeflag = tar.TypeSymlink
			}
		}
		if h.Mode == 0 {
			h.Mode = 0o644
		}
		if h.Typeflag == tar.TypeReg {
			h.Size = int64(len(f.body))
		}
		if err := tw.WriteHeader(h); err != nil {
			t.Fatal(err)
		}
		if h.Typeflag == tar.TypeReg {
			if _, err := tw.Write([]byte(f.body)); err != nil {
				t.Fatal(err)
			}
		}
	}
	if err := errors.Join(tw.Close(), gz.Close()); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes()
}

func violations(t *testing.T, archive []byte) []PackageViolation {
	t.Helper()
	b, err := InspectPackage(archive)
	if err == nil {
		t.Fatalf("accepted with %d files", len(b.Files))
	}
	var r *PackageRejection
	if !errors.As(err, &r) || !errors.Is(err, ErrPackageRejected) {
		t.Fatalf("not a rejection: %v", err)
	}
	return r.Violations
}

func rejectedAs(t *testing.T, label, file, code string, files ...tarFile) {
	t.Helper()
	got := violations(t, tarGz(t, files...))
	if !slices.ContainsFunc(got, func(v PackageViolation) bool { return v.Path == file && v.Code == code }) {
		// JSON, so a path that is not UTF-8 does not reach the output raw.
		out, _ := json.Marshal(got)
		t.Errorf("%s: want %s on %q, got %s", label, code, file, out)
	}
}

// The vector cac-mcp checks its own hash against (docs/integrations/provisioning.md).
func TestPackageHashVector(t *testing.T) {
	sum := func(s string) string {
		h := sha256.Sum256([]byte(s))
		return hex.EncodeToString(h[:])
	}
	files := []PackageFile{
		{Path: "site.yml", Mode: PackageModeFile, Sha256: sum("- hosts: all\n")},
		{Path: "bin/run", Mode: PackageModeExecutable, Sha256: sum("#!/bin/sh\n")},
		{Path: "latest.yml", Mode: PackageModeLink, Sha256: sum("site.yml")},
	}
	const want = "b4f61434bf0aad9dc374a8937258e6a344470505e446e3d541ac1a5170fef2d8"
	if got := PackageHash(files); got != want {
		t.Errorf("hash = %s", got)
	}
	// And it is what a published package carries.
	b, err := InspectPackage(tarGz(t,
		tarFile{name: "bin/run", body: "#!/bin/sh\n", mode: 0o700},
		tarFile{name: "latest.yml", link: "site.yml"},
	))
	if err != nil {
		t.Fatal(err)
	}
	if b.Hash != PackageHash(b.Files) || len(b.Files) != 5 || b.Files[0].Mode != PackageModeExecutable {
		t.Errorf("bundle: %s %+v", b.Hash, b.Files)
	}
}

// Only the content, the paths and the executable bit make a version: the same
// folder packed twice, in another order, with directories and `./`, is one.
func TestPackageIsRebuiltCanonically(t *testing.T) {
	a, err := InspectPackage(tarGz(t,
		tarFile{name: "roles/web/tasks/main.yml", body: "- ping:\n"},
		tarFile{name: "site.yml", body: "- hosts: all\n"},
	))
	if err != nil {
		t.Fatal(err)
	}
	b, err := InspectPackage(tarGz(t,
		tarFile{name: "./", typ: tar.TypeDir},
		tarFile{name: "./site.yml", body: "- hosts: all\n", mode: 0o600},
		tarFile{name: "./roles/", typ: tar.TypeDir},
		tarFile{name: "./roles/web/tasks/main.yml", body: "- ping:\n"},
	))
	if err != nil {
		t.Fatal(err)
	}
	if a.Hash != b.Hash || !bytes.Equal(a.Archive, b.Archive) {
		t.Errorf("same folder, different result: %s / %s", a.Hash, b.Hash)
	}
	if a.Size != len("- ping:\n")+len("- hosts: all\n")+len(testManifest)+len(testRequirements) {
		t.Errorf("size = %d", a.Size)
	}
	again, err := InspectPackage(a.Archive)
	if err != nil || again.Hash != a.Hash {
		t.Fatalf("the stored archive does not give the same hash: %v", err)
	}
	for name, other := range map[string][]tarFile{
		"content": {{name: "roles/web/tasks/main.yml", body: "- ping: {}\n"}, {name: "site.yml", body: "- hosts: all\n"}},
		"path":    {{name: "roles/api/tasks/main.yml", body: "- ping:\n"}, {name: "site.yml", body: "- hosts: all\n"}},
		"exec":    {{name: "roles/web/tasks/main.yml", body: "- ping:\n"}, {name: "site.yml", body: "- hosts: all\n", mode: 0o755}},
	} {
		c, err := InspectPackage(tarGz(t, other...))
		if err != nil || c.Hash == a.Hash {
			t.Errorf("changing the %s must change the hash (%v)", name, err)
		}
	}
}

func TestPackageRejectsWhatMustNotBeStored(t *testing.T) {
	ok := tarFile{name: "site.yml", body: "- hosts: all\n"}
	for _, c := range []struct{ path, code, body string }{
		{".env", ViolationEnvFile, "A=1\n"},
		{"roles/x/files/.env.production", ViolationEnvFile, "A=1\n"},
		{"prod.env", ViolationEnvFile, "A=1\n"},
		{"files/id_ed25519", ViolationPrivateKey, "x\n"},
		{"files/cert.p12", ViolationPrivateKey, "x\n"},
		{".vault_pass", ViolationCredentialsFile, "x\n"},
		{"files/deploy.txt", ViolationPrivateKey, "a\n-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n"},
		{"files/kube.yml", ViolationPrivateKey, "client-key-data: " + strings.Repeat("QUJD", 12) + "\n"},
		{".git/config", ViolationForbiddenDir, "[core]\n"},
		{"sub/.GIT/HEAD", ViolationForbiddenDir, "ref\n"},
		{".git", ViolationForbiddenDir, "gitdir: /x\n"},
		{".venv/bin/python", ViolationForbiddenDir, "x\n"},
		{"/etc/passwd", ViolationUnsafePath, "x\n"},
		{"../outside.yml", ViolationUnsafePath, "x\n"},
		{"roles/../../outside.yml", ViolationUnsafePath, "x\n"},
		{`roles\x.yml`, ViolationUnsafePath, "x\n"},
		{"a\nb.yml", ViolationUnsafePath, "x\n"},
	} {
		rejectedAs(t, c.path, c.path, c.code, ok, tarFile{name: c.path, body: c.body})
	}
	rejectedAs(t, "hard link", "h", ViolationUnsupportedEntry, ok, tarFile{name: "h", typ: tar.TypeLink, link: "site.yml"})
	rejectedAs(t, "fifo", "f", ViolationUnsupportedEntry, ok, tarFile{name: "f", typ: tar.TypeFifo})
	rejectedAs(t, "same name twice", "site.yml", ViolationDuplicatePath, ok, ok)
	rejectedAs(t, "case only", "Site.yml", ViolationDuplicatePath, ok, tarFile{name: "Site.yml", body: "x\n"})
	rejectedAs(t, "file and directory", "roles", ViolationDuplicatePath, ok,
		tarFile{name: "roles", body: "x\n"}, tarFile{name: "roles/a.yml", body: "x\n"})

	if _, err := InspectPackage(tarGz(t, ok,
		tarFile{name: ".env.example", body: "TOKEN=\n"},
		tarFile{name: ".gitignore", body: ".venv\n"},
		tarFile{name: "files/id_ed25519.pub", body: "ssh-ed25519 AAAA someone\n"},
		tarFile{name: "group_vars/vault.yml", body: "$ANSIBLE_VAULT;1.1;AES256\n6162\n"},
	)); err != nil {
		t.Errorf("harmless files rejected: %v", violations(t, tarGz(t, ok)))
	}
}

func TestPackageSymlinks(t *testing.T) {
	ok := tarFile{name: "roles/a/tasks/main.yml", body: "- ping:\n"}
	b, err := InspectPackage(tarGz(t, ok,
		tarFile{name: "roles/b", link: "a"},
		tarFile{name: "roles/c/main.yml", link: "../a/tasks/main.yml"},
	))
	if err != nil {
		t.Fatalf("a link inside the package: %v", err)
	}
	tr := untar(t, b.Archive)
	if tr["roles/b"] != "link:a" {
		t.Errorf("the link is not stored as a link: %v", tr)
	}
	for _, c := range []struct{ label, name, target, code string }{
		{"absolute", "l", "/etc/passwd", ViolationSymlinkEscapes},
		{"above the root", "l", "../x", ViolationSymlinkEscapes},
		{"climbs out after going in", "roles/l", "a/../../../x", ViolationSymlinkEscapes},
		{"dangling", "l", "nothing.yml", ViolationSymlinkTarget},
		{"the root", "roles/l", "..", ViolationSymlinkTarget},
		{"its own parent", "roles/a/l", ".", ViolationSymlinkTarget},
		{"an ancestor", "roles/a/tasks/l", "..", ViolationSymlinkTarget},
	} {
		rejectedAs(t, c.label, c.name, c.code, ok, tarFile{name: c.name, link: c.target})
	}
	rejectedAs(t, "a chain", "second", ViolationSymlinkTarget, ok,
		tarFile{name: "first", link: "roles"}, tarFile{name: "second", link: "first"})
	rejectedAs(t, "through a link", "second", ViolationSymlinkTarget, ok,
		tarFile{name: "first", link: "roles"}, tarFile{name: "second", link: "first/a"})
	rejectedAs(t, "a file under a link", "first", ViolationDuplicatePath, ok,
		tarFile{name: "first", link: "roles"}, tarFile{name: "first/x.yml", body: "x\n"})
}

func untar(t *testing.T, archive []byte) map[string]string {
	t.Helper()
	gz, err := gzip.NewReader(bytes.NewReader(archive))
	if err != nil {
		t.Fatal(err)
	}
	tr, out := tar.NewReader(gz), map[string]string{}
	for {
		h, err := tr.Next()
		if errors.Is(err, io.EOF) {
			return out
		}
		if err != nil {
			t.Fatal(err)
		}
		body, _ := io.ReadAll(tr)
		if h.Typeflag == tar.TypeSymlink {
			out[h.Name] = "link:" + h.Linkname
		} else {
			out[h.Name] = string(body)
		}
	}
}

// Every limit holds on the decompressed bytes: a small upload that expands a
// lot stops at the cap.
func TestPackageLimits(t *testing.T) {
	big := strings.Repeat("a", MaxPackageFileBytes+1)
	rejectedAs(t, "one file", "big.txt", ViolationFileTooLarge, tarFile{name: "big.txt", body: big})

	var many []tarFile
	for i := range MaxPackageBytes/MaxPackageFileBytes + 1 {
		many = append(many, tarFile{name: "f" + string(rune('a'+i)), body: strings.Repeat("a", MaxPackageFileBytes)})
	}
	bomb := tarGz(t, many...)
	if len(bomb) > 100<<10 {
		t.Fatalf("the bomb is not small: %d", len(bomb))
	}
	if got := violations(t, bomb); got[0].Code != ViolationTooLarge {
		t.Errorf("total size: %+v", got)
	}

	// Zeros after the end of a tar are never read; inside an entry we skip they are.
	skipped := tarGz(t, tarFile{name: ".git/pack", body: strings.Repeat("a", MaxPackageBytes+MaxPackageEntries*1536+1024)})
	if got := violations(t, skipped); got[len(got)-1].Code != ViolationTooLarge {
		t.Errorf("a skipped entry must count too: %+v", got)
	}

	var files []tarFile
	for i := range MaxPackageEntries + 1 {
		files = append(files, tarFile{name: "d" + strconv.Itoa(i), typ: tar.TypeDir})
	}
	if got := violations(t, tarGz(t, files...)); got[0].Code != ViolationTooManyFiles {
		t.Errorf("entries: %+v", got)
	}

	if got := violations(t, make([]byte, MaxPackageArchiveBytes+1)); got[0].Code != ViolationTooLarge {
		t.Errorf("upload size: %+v", got)
	}
	if got := violations(t, []byte("PK\x03\x04 a zip")); got[0].Code != ViolationBadArchive {
		t.Errorf("not a tar.gz: %+v", got)
	}
	if got := violations(t, tarGz(t)); got[0].Code != ViolationEmpty {
		t.Errorf("empty: %+v", got)
	}
}

func TestPackagePlaintextSecrets(t *testing.T) {
	// Built by parts so this file holds no token-shaped literal.
	gh := "ghp_" + strings.Repeat("A1", 20)
	for _, c := range []struct{ name, line string }{
		{"vars.yml", "db_password: hunter22"},
		{"vars.yml", `  - admin_token: "abcd1234"`},
		{"vars.yml", "users: [{ name: a, password: hunter22 }]"},
		{"vars.yml", "become_password: correct horse battery"},
		{"vars.json", `{"api_key": "abcd1234"}`},
		{"vars.yml", "# admin_password: hunter22"},
		{"hosts.ini", "web ansible_ssh_pass=hunter22 ansible_user=x"},
		{"run.sh", "export DB_PASSWORD=hunter22"},
		{"x.py", `password = "hunter22"`},
		{"x.yml", "url: postgres://app:hunter22@db.internal/app"},
		{"x.py", "h = '" + gh + "'"},
		{"notes.md", "password: hunter22"},
		{"x.yml", "cmd: run -e POSTGRES_PASSWORD=hunter22 image"},
		{"v.yml", `db_password: "{{ x | default('hunter22') }}"`},
		{"v.yml", `token: "{{ lookup('env', 'T') | d(\"hunter22\") }}"`},
		{"v.yml", "cmd: login --user app --password hunter22"},
		{"v.yml", "argv: [run, '--token hunter22']"},
		{"run.sh", "kubeadm join --discovery-token abcdef.0123456789abcdef --x"},
		{"notes.md", "login --password hunter22"},
		{"v.yml", "header: 'Authorization: Bearer abcdef0123456789'"},
		{"x.py", `headers = {"Authorization": "Bearer abcdef0123456789"}`},
		{"v.yml", "secret: hunter22"},
		{"v.yml", "client_secret: abc-def-123"},
		{"v.yml", "existing_secret: Hunter22!"},
	} {
		budget := maxSecretNames
		code, line := scanForSecrets(c.name, []byte("---\n"+c.line+"\n"), &budget)
		if code != ViolationPlaintextSecret || line != 2 {
			t.Errorf("%s %q → %q line %d", c.name, c.line, code, line)
		}
	}
	for _, c := range []struct{ name, line string }{
		{"v.yml", `db_password: "{{ lookup('env', 'DB_PASSWORD') }}"`},
		{"v.yml", "db_password: op://vault/item/field"},
		{"v.yml", "db_password: !vault |"},
		{"v.yml", "db_password: ''"},
		{"v.yml", "- { name: db_url, secret: true, from: DATABASE_URL }"},
		{"v.yml", `'{"data":{"API_KEY":null,"OTHER":null}}'`},
		{"v.yml", "update_password: on_create"},
		{"v.yml", "password_file: /etc/app/password"},
		{"v.yml", "token: /etc/app/token"},
		{"v.yml", "githubConfigSecret: arc-github"},
		{"v.yml", "password: <your password>"},
		{"v.yml", "name: Set the admin password: it is asked for"},
		{"v.yml", "# password: see the vault"},
		{"v.yml", `- "'shared-token=0' in publish.stdout_lines"`},
		{"v.yml", "- select('search', '.token=(?!missing$)')"},
		{"run.sh", `TOKEN=$(cat /run/token)`},
		{"run.sh", `[ -z "${READ_TOKEN:-}" ] || check`},
		{"x.py", `secret = self.tmp.name + "/secret.txt"`},
		{"x.py", `token = env.get("CAC_TOKEN", "")`},
		{"x.py", `if password == "hunter22":`},
		{"run.sh", `: "${DB_PASSWORD:?required}"`},
		{"v.yml", "password: lookup('env', 'DB_PASSWORD')"},
		{"v.yml", "secret: mi-secret"},
		{"v.yml", "existing_secret: grafana-admin"},
		{"v.yml", "existingSecret: grafana"},
		{"v.yml", "imagePullSecret: ghcr-login"},
		{"v.yml", "pull_secret: regcred"},
		{"v.yml", `  - "'token=present' not in item.stdout_lines or ok"`},
		{"v.yml", `when: "'password=unset' in out.stdout"`},
		{"v.yml", `password: "{{ x | default(omit) }}"`},
		{"v.yml", `password: "{{ x | default('') }}"`},
		{"v.yml", "cmd: login --password \"$PW\" --token {{ t }}"},
		{"v.yml", "cmd: login --password-stdin --token --verbose"},
		{"notes.md", "Pass --token when the runner asks for it."},
		{"v.yml", "# The --password flag is read from stdin."},
		{"v.yml", "header: 'Authorization: Bearer {{ token }}'"},
		{"run.sh", `curl -H "Authorization: Bearer $TOKEN"`},
		{"v.yml", `password: "app-{{ env }}"`},
		{"x", "#!/usr/bin/env python3\ntoken = make_token()"},
		{"notes.md", "password: the one in the vault"},
		{"x.yml", "url: postgres://app:{{ pw }}@db.internal/app"},
	} {
		budget := maxSecretNames
		if code, _ := scanForSecrets(c.name, []byte(c.line+"\n"), &budget); code != "" {
			t.Errorf("%s %q was rejected (%s)", c.name, c.line, code)
		}
	}
}

// Neither the error nor its JSON carries what was found.
func TestPackageRejectionNeverQuotesTheSecret(t *testing.T) {
	_, err := InspectPackage(tarGz(t,
		tarFile{name: "vars.yml", body: "db_password: zq-canary-9931\n"},
		tarFile{name: "k", body: "-----BEGIN PRIVATE KEY-----\nzq-canary-9931\n"},
	))
	var r *PackageRejection
	if !errors.As(err, &r) || len(r.Violations) != 2 {
		t.Fatalf("want both files: %v", err)
	}
	out, _ := json.Marshal(r)
	if strings.Contains(string(out)+err.Error(), "canary") {
		t.Errorf("the secret travels back: %s", out)
	}
}

func TestDiffPackageFiles(t *testing.T) {
	f := func(path, sum, mode string) PackageFile { return PackageFile{Path: path, Sha256: sum, Mode: mode} }
	got := DiffPackageFiles(
		[]PackageFile{f("gone", "1", "644"), f("same", "2", "644"), f("edited", "3", "644"), f("chmod", "4", "644")},
		[]PackageFile{f("same", "2", "644"), f("edited", "9", "644"), f("chmod", "4", "755"), f("new", "5", "644")},
	)
	want := []PackageChange{{"chmod", ChangeModified}, {"edited", ChangeModified}, {"gone", ChangeRemoved}, {"new", ChangeAdded}}
	if !slices.Equal(got, want) {
		t.Errorf("%+v", got)
	}
}

func TestPackageOriginCarriesNoCredentials(t *testing.T) {
	for _, repo := range []string{"", "git@github.com:org/infra.git", "https://github.com/org/infra", "ssh://git@host/x.git"} {
		if err := ValidatePackageOrigin(repo, "0a1b2c3"); err != nil {
			t.Errorf("%q: %v", repo, err)
		}
	}
	for _, c := range [][2]string{
		{"https://user:pw@host/x", ""}, {"user:pw@host/x", ""}, {"https://tokentoken@host/x", ""}, {"ssh://git:pw@host/x", ""},
		{"host/" + "ghp_" + strings.Repeat("A1", 20), ""}, {"", "main"}, {"", "0a1b"},
	} {
		if err := ValidatePackageOrigin(c[0], c[1]); err == nil {
			t.Errorf("accepted %v", c)
		}
	}
}

// One huge line full of names that look secret is read once, not once per name.
// Crafted files must not keep the server busy nor eat its memory: up to 8 MiB
// of them end fast and allocate little, and say why. The small size goes first
// so a detector without its limit fails before it gets large.
// Under the race detector sync.Pool drops items at random, so regexp allocates its buffers again and TotalAlloc measures
// nothing: CI runs this test a second time without it. It also makes the scan several times slower, so the clock there only
// catches a scan that never ends; the 10 s are held by the run without it.
func TestPackageScanIsBoundedOnAHugeUpload(t *testing.T) {
	units := map[string]string{
		"assignments":       "password=a ",
		"open templates":    "token=a{{ x ",
		"repeated lines":    "token=a{{ x \n",
		"inline map":        "{token: a{{ x, ",
		"unbroken":          "token=",
		"template literals": "password={{ '' }} ",
		"flags":             "--token $x ",
		"urls":              "a://u:$p@h ",
	}
	limit := 10 * time.Second
	if raceDetector {
		limit = 90 * time.Second
	}
	for _, size := range []int{400 << 10, MaxPackageFileBytes - 1} {
		for label, unit := range units {
			body := strings.Repeat(unit, size/len(unit))
			var files []tarFile
			for i := range 4 {
				files = append(files, tarFile{name: strconv.Itoa(i) + ".ini", body: body})
			}
			upload := tarGz(t, files...)
			var before, after runtime.MemStats
			runtime.ReadMemStats(&before)
			start := time.Now()
			_, err := InspectPackage(upload)
			took := time.Since(start)
			runtime.ReadMemStats(&after)
			if mb := (after.TotalAlloc - before.TotalAlloc) >> 20; took > limit || !raceDetector && mb > 200 {
				t.Fatalf("%s, %d bytes: %v and %d MiB allocated", label, size, took, mb)
			}
			// Flags and URLs that carry references are not names to count.
			if label == "flags" || label == "urls" {
				continue
			}
			var r *PackageRejection
			if !errors.As(err, &r) || r.Violations[0].Code != ViolationTooManySecretNames && r.Violations[0].Code != ViolationPlaintextSecret {
				t.Fatalf("%s, %d bytes: %v", label, size, err)
			}
		}
	}
}

// The limit is for the whole upload, and a real folder is far below it.
func TestPackageSecretNamesAreCounted(t *testing.T) {
	half := strings.Repeat("token: {{ t }}\n", maxSecretNames/2)
	if _, err := InspectPackage(tarGz(t, tarFile{name: "a.yml", body: half}, tarFile{name: "b.yml", body: half})); err != nil {
		t.Errorf("exactly the limit: %v", err)
	}
	got := violations(t, tarGz(t, tarFile{name: "a.yml", body: half}, tarFile{name: "b.yml", body: half + "token: {{ t }}\n"}))
	if len(got) != 1 || got[0].Path != "b.yml" || got[0].Code != ViolationTooManySecretNames {
		t.Errorf("one over: %+v", got)
	}
}

// A variable named like a secret carries no literal default, marked or not.
func TestPackageManifestSecretNamedVarsHaveNoDefault(t *testing.T) {
	publish := func(variable string) error {
		body := "version: 2\nplaybooks:\n  - id: site\n    name: Site\n    file: site.yml\n    risk: read\n    vars:\n      - " + variable + "\n"
		_, err := InspectPackage(tarGz(t, tarFile{name: PackageManifestFile, body: body}))
		return err
	}
	for _, v := range []string{
		"{ name: db_password, default: hunter22 }", "{ name: API_TOKEN, default: abcd1234 }",
		"{ name: redis_pass, default: 12345678 }", "{ name: client_secret, type: list, default: [hunter22] }",
		"{ name: token, default: { a: hunter22 } }",
	} {
		if publish(v) == nil {
			t.Errorf("accepted %s", v)
		}
	}
	for _, v := range []string{
		"{ name: db_password }", "{ name: db_password, default: '' }", "{ name: db_password, default: '{{ other }}' }",
		"{ name: token_ttl, default: 3600 }", "{ name: use_token, default: true }", "{ name: port, default: 5432 }",
	} {
		if err := publish(v); err != nil {
			t.Errorf("refused %s", v)
		}
	}
}

func TestPackageManifestIsRequiredAndValidated(t *testing.T) {
	got := violations(t, rawTarGz(t, tarFile{name: "README.md", body: "hi\n"}))
	if !slices.ContainsFunc(got, func(v PackageViolation) bool {
		return v.Path == PackageManifestFile && v.Code == ViolationManifestMissing
	}) {
		t.Errorf("without a manifest: %+v", got)
	}
	rejectedAs(t, "nested", PackageManifestFile, ViolationManifestMissing,
		tarFile{name: PackageManifestFile, link: "site.yml"})

	ok := "version: 2\nvenv: .venv\nplaybooks:\n" +
		"  - id: base\n    name: Base\n    file: ./site.yml\n    risk: change\n    verify: check\n    rollback: manual\n    become_password_from: OPS_PASSWORD\n" +
		"    vars:\n      - { name: port, required: true }\n      - { name: tok, from: MY_TOKEN, secret: true }\n      - { name: keys, type: list, default: [a] }\n" +
		"  - { id: check, name: Check, file: site.yml, risk: read, hosts: all, description: d }\n"
	b, err := InspectPackage(tarGz(t, tarFile{name: PackageManifestFile, body: ok}))
	if err != nil {
		t.Fatalf("a good manifest: %v %+v", err, violations(t, tarGz(t, tarFile{name: PackageManifestFile, body: ok})))
	}
	want := []PackagePlaybook{
		{ID: "base", Name: "Base", File: "site.yml", Risk: "change", Verify: "check", Rollback: "manual"},
		{ID: "check", Name: "Check", File: "site.yml", Risk: "read", Hosts: "all", Description: "d"},
	}
	if !slices.Equal(b.Playbooks, want) {
		t.Errorf("playbooks: %+v", b.Playbooks)
	}

	for label, edit := range map[string][2]string{
		"version 1":              {"version: 2", "version: 1"},
		"another venv":           {"venv: .venv", "venv: bin"},
		"no playbooks":           {ok, "version: 2\nplaybooks: []\n"},
		"not yaml":               {ok, "version: [\n"},
		"two documents":          {ok, ok + "---\na: 1\n"},
		"bad id":                 {"id: base", "id: Base!"},
		"repeated id":            {ok, ok + "  - { id: check, name: Again, file: site.yml, risk: read }\n"},
		"no name":                {"name: Base", "name: ''"},
		"file not there":         {"file: ./site.yml", "file: other.yml"},
		"file outside":           {"file: ./site.yml", "file: ../site.yml"},
		"unknown risk":           {ok, ok + "  - { id: other, name: Other, file: site.yml, risk: maybe }\n"},
		"reference":              {"become_password_from: OPS_PASSWORD", "become_password_ref: op://v/i/f"},
		"become not a name":      {"become_password_from: OPS_PASSWORD", "becomePasswordFrom: ops"},
		"bad var":                {"name: port", "name: 'a b'"},
		"from not a name":        {"from: MY_TOKEN", "from: op://v/i/f"},
		"secret with default":    {"secret: true }", "secret: true, default: x }"},
		"unknown type":           {"type: list", "type: map"},
		"list with a text":       {"default: [a]", "default: a"},
		"verify changes":         {"verify: check", "verify: base"},
		"no rollback":            {"    rollback: manual\n", ""},
		"unknown rollback":       {"rollback: manual", "rollback: nothing"},
		"bad exclude":            {"venv: .venv\n", "venv: .venv\nexclude: ['../x']\n"},
		"bracket in exclude":     {"venv: .venv\n", "venv: .venv\nexclude: ['a[0]']\n"},
		"double star in exclude": {"venv: .venv\n", "venv: .venv\nexclude: ['a/**']\n"},
		"too many exclude":       {"venv: .venv\n", "venv: .venv\nexclude: [" + strings.Repeat("a,", maxExcludePatterns+1) + "]\n"},
	} {
		body := strings.Replace(ok, edit[0], edit[1], 1)
		if body == ok {
			t.Fatalf("%s: the edit changed nothing", label)
		}
		got := violations(t, tarGz(t, tarFile{name: PackageManifestFile, body: body}))
		if got[0].Code != ViolationBadManifest || got[0].Path != PackageManifestFile || got[0].Detail == "" {
			t.Errorf("%s: %+v", label, got)
		}
	}
}

func TestPackageDependenciesArePinned(t *testing.T) {
	good := []tarFile{
		{name: PackagePythonDeps, body: "# tools\n\nansible_core==2.20.10\npasslib==1.7.4  # hashes\npkg[extra]==1.0rc1\n"},
		{name: PackageCollectionDeps, body: "collections:\n  - name: community.general\n    version: \"13.5.0\"\nroles:\n  - { name: x, version: v1.2.3 }\n"},
	}
	if _, err := InspectPackage(tarGz(t, good...)); err != nil {
		t.Errorf("pinned: %+v", violations(t, tarGz(t, good...)))
	}
	for label, c := range map[string]struct{ file, body, code string }{
		"range":          {PackagePythonDeps, "ansible-core>=2.20\n", ViolationRequirementUnpinned},
		"bare":           {PackagePythonDeps, "ansible-core==2.20.10\npasslib\n", ViolationRequirementUnpinned},
		"index":          {PackagePythonDeps, "--index-url https://elsewhere.invalid\nansible-core==2.20.10\n", ViolationRequirementUnpinned},
		"url":            {PackagePythonDeps, "ansible-core==2.20.10\nx @ https://elsewhere.invalid/x.tgz\n", ViolationRequirementUnpinned},
		"wildcard":       {PackagePythonDeps, "ansible-core==2.*\n", ViolationRequirementUnpinned},
		"no core":        {PackagePythonDeps, "passlib==1.7.4\n", ViolationRequirementsMissing},
		"col no version": {PackageCollectionDeps, "collections:\n  - name: community.general\n", ViolationRequirementUnpinned},
		"col range":      {PackageCollectionDeps, "collections:\n  - { name: a.b, version: \">=1.0.0\" }\n", ViolationRequirementUnpinned},
		"col string":     {PackageCollectionDeps, "collections:\n  - community.general\n", ViolationRequirementUnpinned},
		"role list":      {PackageCollectionDeps, "- src: https://elsewhere.invalid/r.git\n", ViolationRequirementUnpinned},
		"other key":      {PackageCollectionDeps, "include: other.yml\n", ViolationRequirementUnpinned},
	} {
		rejectedAs(t, label, c.file, c.code, tarFile{name: c.file, body: c.body})
	}
	got := violations(t, rawTarGz(t, tarFile{name: "site.yml", body: "x\n"}, tarFile{name: PackageManifestFile, body: testManifest}))
	if len(got) != 1 || got[0].Path != PackagePythonDeps || got[0].Code != ViolationRequirementsMissing {
		t.Errorf("without requirements.txt: %+v", got)
	}
}

// The patterns the packer applies (docs/integrations/provisioning.md), and the
// server refusing what should have been left out.
func TestPackageExclude(t *testing.T) {
	for _, c := range []struct {
		pattern, path string
		want          bool
	}{
		{"*_test.py", "a/b/x_test.py", true},
		{"*_test.py", "x_test.py", true},
		{"a/*_test.py", "a/x_test.py", true},
		{"a/*_test.py", "a/b/x_test.py", false},
		{"a/x.py", "b/a/x.py", false},
		{"collections/", "collections/ansible_collections/a.yml", true},
		{"collections/", "roles/collections/a.yml", true},
		{"collections/", "collections", false},
		{"tests", "roles/a/tests/x.yml", true},
		{"roles/a", "roles/a/x.yml", true},
		{"roles/a", "roles/ab/x.yml", false},
		{"x?.yml", "x1.yml", true},
		{"x?.yml", "x12.yml", false},
		{"X.yml", "x.yml", false},
	} {
		if got := ExcludedFromPackage(c.path, []string{c.pattern}); got != c.want {
			t.Errorf("%q on %q = %v", c.pattern, c.path, got)
		}
	}
	manifest := "exclude: [\"*_test.py\"]\n" + testManifest
	got := violations(t, tarGz(t, tarFile{name: PackageManifestFile, body: manifest},
		tarFile{name: "files/a_test.py", body: "token = \"hunter22\"\n"}))
	if len(got) != 1 || got[0].Path != "files/a_test.py" || got[0].Code != ViolationExcludedFile {
		t.Errorf("an excluded file that arrives: %+v", got)
	}
}

func TestPackagePathAndReportLimits(t *testing.T) {
	seg := strings.Repeat("a", 199)
	fits, long := seg+"/"+strings.Repeat("b", 200), seg+"/"+strings.Repeat("b", 201)
	if _, err := InspectPackage(tarGz(t, tarFile{name: fits, body: "x\n"})); err != nil {
		t.Errorf("400 bytes: %v", err)
	}
	rejectedAs(t, "401 bytes", long, ViolationUnsafePath, tarFile{name: long, body: "x\n"})
	segment := strings.Repeat("c", 256)
	rejectedAs(t, "a 256 byte name", segment, ViolationUnsafePath, tarFile{name: segment, body: "x\n"})
	rejectedAs(t, "not UTF-8", "bad\xff.yml", ViolationUnsafePath, tarFile{name: "bad\xff.yml", body: "x\n", format: tar.FormatGNU})

	var many []tarFile
	for i := range maxViolations + 10 {
		many = append(many, tarFile{name: strconv.Itoa(i) + ".env", body: "x\n"})
	}
	if got := violations(t, tarGz(t, many...)); len(got) != maxViolations {
		t.Errorf("%d violations reported", len(got))
	}
}

// Only YAML or JSON with `:` can carry the name of a Kubernetes Secret.
func TestPackageKubernetesNamesAreNotAWayIn(t *testing.T) {
	const uuid = "3f2a9c1e-7b44-4c1d-9e0f-5a6b7c8d9e0f"
	for _, c := range []struct{ file, line string }{
		{"a.sh", "SECRET=prod-9x8k2m-zz"},
		{"a.sh", "export SECRET='9x8k2m-zz-41'"},
		{"a.conf", "SECRET=9x8k2m-zz-41"},
		{"a.conf", "secret: 9x8k2m-zz-41"},
		{"a.py", `secret = "9x8k2m-zz-41"`},
		{"a.py", `secret: "9x8k2m-zz-41"`},
		{"hosts", "web secret=9x8k2m-zz-41"},
		{"a.yml", "secret: " + uuid},
		{"a.json", `{"secret": "` + uuid + `"}`},
		{"a.yml", "existing_secret: " + uuid},
		{"a.yml", `secret: "{{ n | default('` + uuid + `') }}"`},
		{"a.sh", "PULL_SECRET=hunter22abc"},
		{"a.yml", "cmd: SECRET=prod-9x8k2m-zz run"},
		{"a.yml", `db_password: "{{ 'hunter22' }}"`},
		{"a.yml", `db_password: "{{ x or 'hunter22' }}"`},
		{"a.yml", `db_password: "{{ \"hunter22\" }}"`},
		{"a.yml", `token: "{{- x | trim or 'hunter22' }}"`},
		{"a.yml", `password: "{{ a.token == 'b' or 'hunter22' }}"`},
		{"a.sh", `secret="{{ n | default('my-secret') }}"`},
		{"a.yml", `{secret: "{{ a | default('my-secret') }}", password: "{{ b | default('my-pass') }}"}`},
		{"a.yml", `  - "'PASSWORD=hunter22' in out.stdout"`},
		{"a.yml", `  - "'password=missing' && run"`},
	} {
		files := []tarFile{{name: c.file, body: c.line + "\n"}}
		got, err := InspectPackage(tarGz(t, files...))
		if err == nil {
			t.Errorf("accepted %s %q (%s)", c.file, c.line, got.Hash)
		}
	}
	for _, c := range []struct{ file, line string }{
		{"a.yml", "secret: mi-secret"},
		{"a.yaml", "existing_secret: grafana-admin"},
		{"a.yml.j2", "imagePullSecret: ghcr-login"},
		{"a.json", `{"secret": "mi-secret"}`},
		{"a.yml", `secret: "{{ n | default('my-secret') }}"`},
		{"a.yml", `existing_secret: "{{ n | default('grafana-admin') }}"`},
		{"a.yml", `existing_secret: "{{ n or 'grafana-admin' }}"`},
		{"a.yml", `{password: "{{ p }}", existing_secret: "{{ n | default('grafana-admin') }}"}`},
		{"a.yml", `password: "{{ x or y }}"`},
		{"a.yml", `password: "{{ lookup('env', 'DB_PASSWORD') }}"`},
		{"a.yml", "# password: ask ops or \"the owner\""},
		{"a.yml", "name: web or 'primary'"},
		{"a.yml", `  - "'token=present' not in item.stdout_lines"`},
	} {
		if _, err := InspectPackage(tarGz(t, tarFile{name: c.file, body: c.line + "\n"})); err != nil {
			t.Errorf("refused %s %q", c.file, c.line)
		}
	}
}

// The client reads YAML 1.2: what it cannot load is refused here.
func TestPackageManifestBooleansAreTheClients(t *testing.T) {
	ok := "version: 2\ninventory: ''\nplaybooks:\n  - id: site\n    name: Site\n    file: site.yml\n    risk: read\n" +
		"    become: true\n    vars:\n      - { name: a, secret: False, required: TRUE }\n"
	publish := func(body string) error {
		_, err := InspectPackage(tarGz(t, tarFile{name: PackageManifestFile, body: body}))
		return err
	}
	if err := publish(ok); err != nil {
		t.Fatalf("booleans the client reads: %v", err)
	}
	for label, edit := range map[string][2]string{
		"yes":                  {"become: true", "become: yes"},
		"quoted":               {"become: true", "become: 'true'"},
		"empty":                {"become: true", "become:"},
		"a number":             {"become: true", "become: 1"},
		"required yes":         {"required: TRUE", "required: yes"},
		"secret on":            {"secret: False", "secret: on"},
		"merge key":            {"    become: true\n", "    <<: { become: true }\n"},
		"sudo secret twice":    {"    become: true\n", "    become_password_from: A\n    becomePasswordFrom: B\n"},
		"inventory as a map":   {"inventory: ''", "inventory: { a: b }"},
		"secret and a default": {"secret: False, required: TRUE", "secret: true, default: x"},
	} {
		body := strings.Replace(ok, edit[0], edit[1], 1)
		if body == ok || publish(body) == nil {
			t.Errorf("%s: accepted", label)
		}
	}
}

// Llegar al tope en cualquier patrón rechaza: lo que no se miró no se acepta.
// Roturas que atrapa: volver a recortar en silencio las URL, las banderas, las
// plantillas o las cabeceras.
func TestPackageScanNeverAcceptsWhatItDidNotRead(t *testing.T) {
	const over = maxSecretNames + 100
	fill := func(harmless, secret string) string { return strings.Repeat(harmless, over) + secret }
	cases := map[string]struct{ name, line string }{
		"url":     {"a.yml", fill("https://u:{{p}}@h ", "https://u:Inv3nted-value@h")},
		"flag":    {"a.sh", fill("cmd --token $T ; ", "cmd --token Inv3nted-value")},
		"header":  {"a.yml", fill("Authorization: Bearer /etc/tok; ", "Authorization: Bearer Inv3nted-value")},
		"name":    {"a.ini", fill("token={{t}} ", "token=Inv3nted-value")},
		"or":      {"a.ini", "password={{ a }}" + fill("{{ 'no' }} ", "{{ x or 'Inv3nted-value' }}")},
		"default": {"a.ini", "password={{ a }}" + fill("{{ d('no') }} ", "{{ x | default('Inv3nted-value') }}")},
	}
	for label, c := range cases {
		budget := maxSecretNames
		var before, after runtime.MemStats
		runtime.ReadMemStats(&before)
		code, _ := scanForSecrets(c.name, []byte(c.line+"\n"), &budget)
		runtime.ReadMemStats(&after)
		if code != ViolationTooManySecretNames {
			t.Errorf("%s: got %q, want %q", label, code, ViolationTooManySecretNames)
		}
		if got := after.TotalAlloc - before.TotalAlloc; got > 100<<20 {
			t.Errorf("%s: allocated %d MiB", label, got>>20)
		}
	}
}
