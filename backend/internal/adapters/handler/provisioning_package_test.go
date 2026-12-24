package handler

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"encoding/json"
	"errors"
	"log"
	"net/http"
	"net/http/httptest"
	"sort"
	"strings"
	"sync"
	"testing"

	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

func playbooksTarGz(t *testing.T, files map[string]string) []byte {
	t.Helper()
	all := map[string]string{
		domain.PackageManifestFile: "version: 2\nplaybooks:\n  - { id: site, name: Site, file: site.yml, risk: read }\n",
		domain.PackagePythonDeps:   "ansible-core==2.20.10\n",
	}
	for n, body := range files {
		all[n] = body
	}
	files = all
	names := make([]string, 0, len(files))
	for n := range files {
		names = append(names, n)
	}
	sort.Strings(names)
	var buf bytes.Buffer
	gz := gzip.NewWriter(&buf)
	tw := tar.NewWriter(gz)
	for _, n := range names {
		if err := tw.WriteHeader(&tar.Header{Name: n, Mode: 0o644, Size: int64(len(files[n])), Typeflag: tar.TypeReg}); err != nil {
			t.Fatal(err)
		}
		if _, err := tw.Write([]byte(files[n])); err != nil {
			t.Fatal(err)
		}
	}
	if err := errors.Join(tw.Close(), gz.Close()); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes()
}

// packages: the package, config and run handlers over one throwaway database.
type packages struct {
	t      *testing.T
	db     *gorm.DB
	pkgs   *ProvisioningPackageHandler
	config *ServerConfigHandler
	runs   *protocol
}

func newPackages(t *testing.T) (*packages, func()) {
	t.Helper()
	db, cleanup := provisioningDB(t)
	servers := service.NewServerService(repository.NewServerRepository(db))
	repo := repository.NewProvisioningPackageRepository(db)
	cfg := service.NewServerConfigService(repository.NewServerConfigRepository(db), repository.NewServerRepository(db)).WithPackages(repo)
	runs := NewProvisioningHandler(servers, service.NewProvisioningService(repository.NewProvisioningRepository(db)).WithConfigs(cfg))
	config := NewServerConfigHandler(servers, cfg)
	return &packages{t: t, db: db,
		pkgs:   NewProvisioningPackageHandler(service.NewProvisioningPackageService(repo)),
		config: config,
		runs:   &protocol{t: t, db: db, cfg: config, prov: runs},
	}, cleanup
}

func (p *packages) call(h http.HandlerFunc, orgID, pkgID, seq, body string, c *domain.ClaimsJWT) *httptest.ResponseRecorder {
	r := serverReq(http.MethodPost, orgID, "", body, c)
	chiContext(r).URLParams.Add("pkgId", pkgID)
	chiContext(r).URLParams.Add("seq", seq)
	rec := httptest.NewRecorder()
	h(rec, r)
	return rec
}

func (p *packages) create(name string) string {
	p.t.Helper()
	rec := p.call(p.pkgs.Create, "org-1", "", "", `{"name":"`+name+`"}`, person())
	if rec.Code != http.StatusCreated {
		p.t.Fatalf("create → %d %s", rec.Code, rec.Body)
	}
	return decode[domain.ProvisioningPackage](p.t, rec).ID
}

func publishBody(t *testing.T, files map[string]string, extra map[string]any) string {
	t.Helper()
	m := map[string]any{"archive": playbooksTarGz(t, files)}
	for k, v := range extra {
		m[k] = v
	}
	out, err := json.Marshal(m)
	if err != nil {
		t.Fatal(err)
	}
	return string(out)
}

func (p *packages) publish(pkgID string, files map[string]string, c *domain.ClaimsJWT) domain.PublishedVersion {
	p.t.Helper()
	rec := p.call(p.pkgs.Publish, "org-1", pkgID, "", publishBody(p.t, files, nil), c)
	if rec.Code != http.StatusCreated && rec.Code != http.StatusOK {
		p.t.Fatalf("publish → %d %s", rec.Code, rec.Body)
	}
	out := decode[domain.PublishedVersion](p.t, rec)
	if out.Created != (rec.Code == http.StatusCreated) {
		p.t.Fatalf("created=%v with %d", out.Created, rec.Code)
	}
	return out
}

var (
	v1Files = map[string]string{"site.yml": "- hosts: all\n", "old.yml": "- hosts: all\n"}
	v2Files = map[string]string{"site.yml": "- hosts: web\n", "new.yml": "- hosts: all\n"}
)

func TestPublishedVersionsAreImmutableAndDownloadable(t *testing.T) {
	p, cleanup := newPackages(t)
	defer cleanup()
	id := p.create("infra")

	rec := p.call(p.pkgs.Publish, "org-1", id, "", publishBody(t, v1Files,
		map[string]any{"repo": "git@github.com:org/infra.git", "commit": "0a1b2c3d", "note": "first"}), person())
	if rec.Code != http.StatusCreated {
		t.Fatalf("publish → %d %s", rec.Code, rec.Body)
	}
	first := decode[domain.PublishedVersion](t, rec)
	if first.Seq != 1 || len(first.Hash) != 64 || first.FileCount != 4 || first.Repo != "git@github.com:org/infra.git" ||
		first.Commit != "0a1b2c3d" || first.Source != "app" || first.CreatedByName != "Ana López" || len(first.Changes) != 4 ||
		len(first.Playbooks) != 1 || first.Playbooks[0].ID != "site" || first.Playbooks[0].Risk != "read" {
		t.Fatalf("version 1: %+v", first)
	}

	again := p.publish(id, v1Files, person())
	if again.Created || again.Seq != 1 || again.Hash != first.Hash || again.Commit != "0a1b2c3d" {
		t.Errorf("the same content is the same version: %+v", again)
	}

	second := p.publish(id, v2Files, agent())
	want := []domain.PackageChange{{Path: "new.yml", Change: "added"}, {Path: "old.yml", Change: "removed"}, {Path: "site.yml", Change: "modified"}}
	if second.Seq != 2 || second.Source != "mcp" || len(second.Changes) != 3 {
		t.Fatalf("version 2: %+v", second)
	}
	for i, c := range want {
		if second.Changes[i] != c {
			t.Errorf("change %d = %+v, want %+v", i, second.Changes[i], c)
		}
	}
	// Going back to old content returns that version; nothing is rewritten.
	if back := p.publish(id, v1Files, person()); back.Created || back.Seq != 1 {
		t.Errorf("back to v1: %+v", back)
	}

	rec = p.call(p.pkgs.Download, "org-1", id, "1", "", claims("u-vera", "org-1", domain.OrgRoleViewer))
	if rec.Code != http.StatusOK || rec.Header().Get("X-Package-Hash") != first.Hash {
		t.Fatalf("download → %d %v", rec.Code, rec.Header())
	}
	got, err := domain.InspectPackage(rec.Body.Bytes())
	if err != nil || got.Hash != first.Hash {
		t.Errorf("what is downloaded is not what was published: %v", err)
	}

	rec = p.call(p.pkgs.Get, "org-1", id, "", "", person())
	detail := decode[domain.PackageDetail](t, rec)
	if len(detail.Versions) != 2 || detail.Versions[0].Seq != 2 || detail.Versions[0].Files != nil {
		t.Errorf("detail: %s", rec.Body)
	}
	rec = p.call(p.pkgs.List, "org-1", "", "", "", person())
	list := decode[[]domain.PackageResponse](t, rec)
	if len(list) != 1 || list[0].Current == nil || list[0].Current.Seq != 2 || len(list[0].Current.Playbooks) != 1 {
		t.Errorf("list: %s", rec.Body)
	}
	rec = p.call(p.pkgs.Version, "org-1", id, "2", "", person())
	if v := decode[domain.PackageVersionResponse](t, rec); len(v.Files) != 4 || strings.Contains(rec.Body.String(), "archive") {
		t.Errorf("version: %s", rec.Body)
	}
	if rec := p.call(p.pkgs.Version, "org-1", id, "9", "", person()); rec.Code != http.StatusNotFound {
		t.Errorf("a version that is not there → %d", rec.Code)
	}
	expect(t, p.call(p.pkgs.Create, "org-1", "", "", `{"name":"infra"}`, person()), http.StatusConflict, "provisioning-package-name-taken", "same name")
}

func TestPublishRejectsSayingWhichFileAndNothingIsStored(t *testing.T) {
	p, cleanup := newPackages(t)
	defer cleanup()
	id := p.create("infra")

	rec := p.call(p.pkgs.Publish, "org-1", id, "", publishBody(t, map[string]string{
		"site.yml": "- hosts: all\n", "vars.yml": "a: 1\ndb_password: zq-canary-9931\n", ".env": "X=zq-canary-9931\n",
	}, nil), person())
	expect(t, rec, http.StatusBadRequest, "package-rejected", "secrets")
	got := decode[domain.PackageRejection](t, rec)
	want := []domain.PackageViolation{{Path: ".env", Code: "env-file"}, {Path: "vars.yml", Code: "plaintext-secret", Line: 2}}
	if len(got.Violations) != 2 || got.Violations[0] != want[0] || got.Violations[1] != want[1] {
		t.Errorf("violations: %+v", got.Violations)
	}
	if strings.Contains(rec.Body.String(), "canary") {
		t.Errorf("the value travels back: %s", rec.Body)
	}
	expect(t, p.call(p.pkgs.Publish, "org-1", id, "", publishBody(t, v1Files,
		map[string]any{"repo": "https://x:y@host/infra"}), person()), http.StatusBadRequest, "bad-package-origin", "credentials in the URL")
	huge := `{"archive":"` + strings.Repeat("A", int(maxPublishBody)) + `"}`
	expect(t, p.call(p.pkgs.Publish, "org-1", id, "", huge, person()), http.StatusRequestEntityTooLarge, "package-too-large", "a huge body")
	expect(t, p.call(p.pkgs.Publish, "org-1", id, "", `{"archive":"not base64!"}`, person()), http.StatusBadRequest, "invalid-body", "bad base64")

	var n int64
	p.db.Model(&domain.ProvisioningPackageVersion{}).Count(&n)
	if n != 0 {
		t.Errorf("%d versions stored after only rejections", n)
	}
}

func TestPackagesBelongToTheirOrganization(t *testing.T) {
	p, cleanup := newPackages(t)
	defer cleanup()
	id := p.create("infra")
	p.publish(id, v1Files, person())
	other := claims("u-ajena", "org-2", domain.OrgRoleAdmin)

	for name, h := range map[string]http.HandlerFunc{"get": p.pkgs.Get, "version": p.pkgs.Version, "download": p.pkgs.Download, "publish": p.pkgs.Publish} {
		body := ""
		if name == "publish" {
			body = publishBody(t, v2Files, nil)
		}
		// Under their own organization, with our package id.
		if rec := p.call(h, "org-2", id, "1", body, other); rec.Code != http.StatusNotFound || rec.Header().Get("Content-Type") == "application/gzip" {
			t.Errorf("%s from org-2 → %d %s", name, rec.Code, rec.Header().Get("Content-Type"))
		}
		// Under ours, not being a member.
		if rec := p.call(h, "org-1", id, "1", body, other); rec.Code != http.StatusNotFound {
			t.Errorf("%s on org-1 by an outsider → %d", name, rec.Code)
		}
	}
	rec := p.call(p.pkgs.List, "org-2", "", "", "", other)
	if list := decode[[]domain.PackageResponse](t, rec); len(list) != 0 {
		t.Errorf("org-2 sees %s", rec.Body)
	}
	if rec := p.call(p.pkgs.List, "org-1", "", "", "", other); rec.Code != http.StatusNotFound {
		t.Errorf("list by an outsider → %d", rec.Code)
	}

	member := claims("u-ana", "org-1", domain.OrgRoleMember)
	if rec := p.call(p.pkgs.Create, "org-1", "", "", `{"name":"otro"}`, member); rec.Code != http.StatusForbidden {
		t.Errorf("a member creating → %d", rec.Code)
	}
	if rec := p.call(p.pkgs.Publish, "org-1", id, "", publishBody(t, v2Files, nil), member); rec.Code != http.StatusForbidden {
		t.Errorf("a member publishing → %d", rec.Code)
	}

	// A server cannot point at another organization's package either.
	p.db.Exec(`INSERT INTO servers (id, org_id, name, host, ssh_port, ssh_user, type, agent_port, status, created_at, updated_at)
		VALUES ('srv-ajeno','org-2','x','10.0.0.9',22,'root','docker-swarm',9090,'pending',now(),now())`)
	rec = saveConfig(p.config, "srv-ajeno", `{"packageId":"`+id+`"}`, other)
	expect(t, rec, http.StatusNotFound, "provisioning-package-not-found", "config on another org's package")
}

func TestTwoPublicationsAtOnceGetTwoNumbers(t *testing.T) {
	p, cleanup := newPackages(t)
	defer cleanup()
	id := p.create("infra")
	const n = 8
	bodies := make([]string, n)
	for i := range bodies {
		bodies[i] = publishBody(t, map[string]string{"site.yml": strings.Repeat("#\n", i+1)}, nil)
	}
	codes := make([]int, n)
	var wg sync.WaitGroup
	for i := range n {
		wg.Go(func() { codes[i] = p.call(p.pkgs.Publish, "org-1", id, "", bodies[i], person()).Code })
	}
	wg.Wait()
	for i, code := range codes {
		if code != http.StatusCreated {
			t.Errorf("publication %d → %d", i, code)
		}
	}
}

func (p *packages) save(body string) domain.ServerConfigVersion {
	p.t.Helper()
	rec := saveConfig(p.config, "srv-1", body, person())
	if rec.Code != http.StatusCreated {
		p.t.Fatalf("save %s → %d %s", body, rec.Code, rec.Body)
	}
	return decode[domain.ServerConfigVersion](p.t, rec)
}

func (p *packages) effective() domain.EffectiveConfig {
	p.t.Helper()
	rec := httptest.NewRecorder()
	p.config.Effective(rec, serverReq(http.MethodGet, "srv-1", "", "", person()))
	return decode[domain.EffectiveConfig](p.t, rec)
}

func TestAServerConfigPinsAPackageVersion(t *testing.T) {
	p, cleanup := newPackages(t)
	defer cleanup()
	id := p.create("infra")
	first := p.publish(id, v1Files, person())
	second := p.publish(id, v2Files, person())

	if v := p.save(`{"vars":{"a":1}}`); v.PackageID != "" || p.effective().Package != nil {
		t.Fatalf("without a package the local folder stays: %+v", v)
	}
	// seq 0 = the latest at save time, and pinned from then on.
	if v := p.save(`{"packageId":"` + id + `"}`); v.PackageSeq != 2 || v.PackageHash != second.Hash {
		t.Fatalf("latest: %+v", v)
	}
	p.publish(id, map[string]string{"site.yml": "- hosts: db\n"}, person())
	if got := p.effective().Package; got == nil || got.Seq != 2 || got.Hash != second.Hash || got.Name != "infra" || got.Source != "app" {
		t.Errorf("effective: %+v", got)
	}
	if v := p.save(`{"packageId":"` + id + `","packageSeq":1}`); v.PackageHash != first.Hash {
		t.Errorf("seq 1: %+v", v)
	}
	// A client that knows nothing about packages does not drop it.
	if v := p.save(`{"vars":{"a":2}}`); v.PackageSeq != 1 || v.PackageHash != first.Hash {
		t.Errorf("kept: %+v", v)
	}
	// Copying a server copies its package.
	rec := saveConfig(p.config, "srv-2", `{"basedOnServerId":"srv-1"}`, person())
	if v := decode[domain.ServerConfigVersion](t, rec); v.PackageHash != first.Hash {
		t.Errorf("copied: %s", rec.Body)
	}
	if v := p.save(`{"packageId":""}`); v.PackageID != "" || v.PackageSeq != 0 || v.PackageHash != "" {
		t.Errorf("removed: %+v", v)
	}
	expect(t, saveConfig(p.config, "srv-1", `{"packageSeq":1}`, person()), http.StatusBadRequest, "package-id-required", "a seq alone")
	expect(t, saveConfig(p.config, "srv-1", `{"packageId":"`+id+`","packageSeq":9}`, person()), http.StatusNotFound, "provisioning-package-version-not-found", "no such version")
}

func rehearsal(hash string) domain.ProvisioningCheck {
	c := cleanDryRun()
	c.PackageHash = hash
	return c
}

func (p *packages) start(playbook, requestID string, seq int, hash string) *httptest.ResponseRecorder {
	body, _ := json.Marshal(domain.StartProvisioningRequest{Kind: "playbook", Playbook: playbook, ConfigSeq: seq, RequestID: requestID, PackageHash: hash})
	rec := httptest.NewRecorder()
	p.runs.prov.Start(rec, serverReq(http.MethodPost, "srv-1", "", string(body), agent()))
	return rec
}

const changeBody = `{"playbook":"swarm","risk":"change","verify":"status","rollback":"manual","configSeq":1}`

func TestAGrantIsBoundToThePackageHash(t *testing.T) {
	p, cleanup := newPackages(t)
	defer cleanup()
	id := p.create("infra")
	first := p.publish(id, v1Files, person())
	second := p.publish(id, v2Files, person())
	p.save(`{"packageId":"` + id + `","packageSeq":1}`)

	rq := p.runs.ask(changeBody)
	if rq.PackageHash != first.Hash || rq.PackageSeq != 1 || rq.PackageID != id {
		t.Fatalf("the request does not say what it runs: %+v", rq)
	}
	expect(t, p.runs.check(rq.ID, rehearsal("")), http.StatusConflict, "package-mismatch", "rehearsed without the package")
	expect(t, p.runs.check(rq.ID, rehearsal(second.Hash)), http.StatusConflict, "package-mismatch", "rehearsed with another")
	if rec := p.runs.check(rq.ID, rehearsal(first.Hash)); rec.Code != http.StatusOK {
		t.Fatalf("rehearsal → %d %s", rec.Code, rec.Body)
	}
	if rec := p.runs.decide(rq.ID, `{"approve":true}`, person()); rec.Code != http.StatusOK {
		t.Fatalf("approve → %d %s", rec.Code, rec.Body)
	}
	expect(t, p.start("swarm", rq.ID, 1, ""), http.StatusConflict, "package-mismatch", "running without the package")
	expect(t, p.start("swarm", rq.ID, 1, second.Hash), http.StatusConflict, "package-mismatch", "running another")

	// The server moves to another version: the approval is no longer good.
	p.save(`{"packageId":"` + id + `","packageSeq":2}`)
	expect(t, p.start("swarm", rq.ID, 1, first.Hash), http.StatusConflict, "grant-mismatch", "after the package changed")
	p.save(`{"packageId":""}`)
	expect(t, p.start("swarm", rq.ID, 1, first.Hash), http.StatusConflict, "grant-mismatch", "after the package was removed")
	// Back to the approved content, under a newer config: the same hash.
	p.save(`{"packageId":"` + id + `","packageSeq":1}`)
	rec := p.start("swarm", rq.ID, 1, first.Hash)
	if rec.Code != http.StatusCreated {
		t.Fatalf("run → %d %s", rec.Code, rec.Body)
	}
	run := decode[domain.ProvisioningRun](t, rec)
	if run.PackageID != id || run.PackageSeq != 1 || run.PackageHash != first.Hash {
		t.Errorf("the run does not record the package: %+v", run)
	}
	// The verification reads what was just applied, even if the config moved on.
	p.runs.finish(run.ID, "succeeded", "ok=1 changed=1")
	p.save(`{"packageId":"` + id + `","packageSeq":2}`)
	expect(t, p.start("status", rq.ID, 1, second.Hash), http.StatusConflict, "package-mismatch", "verifying with another")
	if rec := p.start("status", rq.ID, 1, first.Hash); rec.Code != http.StatusCreated {
		t.Errorf("verify → %d %s", rec.Code, rec.Body)
	}
}

// An approval given to a local folder dies when a package takes its place.
func TestAGrantWithoutPackageDiesWhenOneAppears(t *testing.T) {
	p, cleanup := newPackages(t)
	defer cleanup()
	id := p.create("infra")
	p.publish(id, v1Files, person())
	p.save(`{"vars":{"a":1}}`)
	rq := p.runs.ask(changeBody)
	p.runs.check(rq.ID, rehearsal(""))
	p.runs.decide(rq.ID, `{"approve":true}`, person())
	p.save(`{"packageId":"` + id + `"}`)
	expect(t, p.start("swarm", rq.ID, 1, ""), http.StatusConflict, "grant-mismatch", "a package appeared")
}

// A person in the app runs without a request, but not with other content than
// the config says.
func TestAPersonRunsOnlyThePinnedPackage(t *testing.T) {
	p, cleanup := newPackages(t)
	defer cleanup()
	id := p.create("infra")
	first := p.publish(id, v1Files, person())
	p.save(`{"packageId":"` + id + `"}`)
	run := func(seq int, hash string) *httptest.ResponseRecorder {
		body, _ := json.Marshal(domain.StartProvisioningRequest{Kind: "playbook", Playbook: "swarm", ConfigSeq: seq, PackageHash: hash})
		rec := httptest.NewRecorder()
		p.runs.prov.Start(rec, serverReq(http.MethodPost, "srv-1", "", string(body), person()))
		return rec
	}
	expect(t, run(1, ""), http.StatusConflict, "package-mismatch", "the local folder instead")
	expect(t, run(0, first.Hash), http.StatusConflict, "package-mismatch", "a package without a config")
	if rec := run(1, first.Hash); rec.Code != http.StatusCreated {
		t.Errorf("the pinned one → %d %s", rec.Code, rec.Body)
	}
	expect(t, run(0, ""), http.StatusConflict, "package-mismatch", "no config at all on a server with a package")
	p.save(`{"packageId":""}`)
	if rec := run(0, ""); rec.Code != http.StatusCreated {
		t.Errorf("without a package, an own inventory keeps working → %d %s", rec.Code, rec.Body)
	}
}

func cleanRead(hash string) domain.ProvisioningCheck {
	c := rehearsal(hash)
	c.Changed, c.ChangedTasks = 0, nil
	return c
}

// A clean read is pre-authorized, unless an agent published what it runs.
func TestAnAgentsPackageAlwaysWaitsForAPerson(t *testing.T) {
	p, cleanup := newPackages(t)
	defer cleanup()
	id := p.create("infra")
	mine := p.publish(id, v1Files, person())
	theirs := p.publish(id, v2Files, agent())
	const read = `{"playbook":"status","risk":"read","configSeq":`

	p.save(`{"packageId":"` + id + `","packageSeq":1}`)
	rq := p.runs.ask(read + `1}`)
	p.runs.check(rq.ID, cleanRead(mine.Hash))
	if got := p.runs.status(rq.ID); got != domain.ProvisioningRequestApproved {
		t.Errorf("a person's package, clean read → %s", got)
	}
	p.save(`{"packageId":"` + id + `","packageSeq":2}`)
	rq = p.runs.ask(read + `2}`)
	p.runs.check(rq.ID, cleanRead(theirs.Hash))
	got := p.runs.get(rq.ID)
	if got.Status != domain.ProvisioningRequestAwaiting || len(got.Flags) != 1 || got.Flags[0].Code != domain.FlagAgentPackage {
		t.Errorf("an agent's package → %s %+v", got.Status, got.Flags)
	}
}

// Linking a server that already had a config must not empty it.
func TestAPutWithOnlyThePackageKeepsTheRest(t *testing.T) {
	p, cleanup := newPackages(t)
	defer cleanup()
	tpl := createTemplate(t, p.config, swarmTemplate)
	id := p.create("infra")
	p.publish(id, v1Files, person())
	p.save(`{"templateId":"` + tpl.ID + `","vars":{"base_domain":"example.invalid"},"opRefs":{"OPS_PASSWORD":"op://v/i/f"}}`)
	rec := httptest.NewRecorder()
	r := serverReq(http.MethodPut, "org-1", "", `{"playbooks":["baseline"]}`, person())
	chiContext(r).URLParams.Add("tplId", tpl.ID)
	p.config.SaveTemplate(rec, r)
	if rec.Code != http.StatusCreated {
		t.Fatalf("template v2 → %d %s", rec.Code, rec.Body)
	}

	v := p.save(`{"packageId":"` + id + `","note":"link"}`)
	if v.TemplateID != tpl.ID || v.TemplateSeq != 1 || v.Vars["base_domain"] != "example.invalid" ||
		v.OpRefs["OPS_PASSWORD"] != "op://v/i/f" || v.PackageSeq != 1 || v.Note != "link" {
		t.Errorf("linking lost something: %+v", v)
	}
	// Anything else in the body and it is the whole config, as before.
	v = p.save(`{"packageId":"` + id + `","vars":{}}`)
	if v.TemplateID != "" || len(v.OpRefs) != 0 || len(v.Vars) != 0 {
		t.Errorf("a whole config: %+v", v)
	}
}

func TestPackageNamesAreUniqueAndNotEmpty(t *testing.T) {
	p, cleanup := newPackages(t)
	defer cleanup()
	expect(t, p.call(p.pkgs.Create, "org-1", "", "", `{"name":"   "}`, person()), http.StatusBadRequest, "bad-package-name", "spaces")
	const n = 8
	codes := make([]int, n)
	var wg sync.WaitGroup
	for i := range n {
		wg.Go(func() { codes[i] = p.call(p.pkgs.Create, "org-1", "", "", `{"name":" infra "}`, person()).Code })
	}
	wg.Wait()
	sort.Ints(codes)
	if codes[0] != http.StatusCreated || codes[1] != http.StatusConflict || codes[n-1] != http.StatusConflict {
		t.Errorf("same name at once: %v", codes)
	}
}

// The statement that stores a version carries the whole archive: it is not
// logged, even when it fails.
func TestPublishNeverLogsTheArchive(t *testing.T) {
	p, cleanup := newPackages(t)
	defer cleanup()
	id := p.create("infra")
	var logs bytes.Buffer
	noisy := p.db.Session(&gorm.Session{Logger: logger.New(log.New(&logs, "", 0), logger.Config{LogLevel: logger.Info})})
	svc := NewProvisioningPackageHandler(service.NewProvisioningPackageService(repository.NewProvisioningPackageRepository(noisy)))
	if err := p.db.Exec("ALTER TABLE provisioning_package_versions ADD CONSTRAINT refuse CHECK (seq < 0)").Error; err != nil {
		t.Fatal(err)
	}
	rec := p.call(svc.Publish, "org-1", id, "", publishBody(t, v1Files, nil), person())
	expect(t, rec, http.StatusInternalServerError, "package-failed", "the insert fails")
	if !strings.Contains(logs.String(), "SELECT") {
		t.Fatalf("the logger saw nothing, so this proves nothing")
	}
	if strings.Contains(logs.String(), "INSERT INTO") {
		t.Errorf("the insert reached the log")
	}
}

const secretVarsManifest = `version: 2
playbooks:
  - id: site
    name: Site
    file: site.yml
    risk: read
    vars:
      - { name: db_url, secret: true, from: DATABASE_URL }
      - { name: admin_login, secret: true }
      - { name: mail_key, from: MAIL_KEY }
      - { name: bucket, required: true }
`

// Lo que el manifiesto de la versión fijada declara secreto va como referencia:
// su valor no se guarda, venga de quien guarda, de la plantilla o de lo que ya
// había al fijar. Mutantes: no leer el manifiesto; mirar sólo `secret`; mirar
// sólo lo que llega en la petición.
func TestAPinnedPackageKeepsValuesOfItsSecretVarsOut(t *testing.T) {
	p, cleanup := newPackages(t)
	defer cleanup()
	id := p.create("infra")
	p.publish(id, map[string]string{domain.PackageManifestFile: secretVarsManifest, "site.yml": "- hosts: all\n"}, person())
	refused := func(body, name string) {
		t.Helper()
		rec := saveConfig(p.config, "srv-1", body, person())
		expect(t, rec, http.StatusBadRequest, "secret-in-vars", body)
		if !strings.Contains(rec.Body.String(), "variable "+name+" must be an op:// reference, not a value") || strings.Contains(rec.Body.String(), "made-up") {
			t.Errorf("%s: %s", body, rec.Body)
		}
	}

	p.save(`{"packageId":"` + id + `"}`)
	for _, name := range []string{"db_url", "admin_login", "mail_key"} {
		refused(`{"vars":{"`+name+`":"made-up"}}`, name)
	}
	refused(`{"vars":{"DB_URL":"made-up"}}`, "DB_URL")
	refused(`{"vars":{"database-url":"made-up"}}`, "database-url")
	refused(`{"vars":{"extra":[{"db_url":"made-up"}]}}`, "db_url")
	p.save(`{"vars":{"bucket":"made-up","db_url":""},"opRefs":{"DATABASE_URL":"op://v/i/f"}}`)

	// Lo que ya estaba guardado antes de fijar el paquete.
	p.save(`{"packageId":""}`)
	p.save(`{"vars":{"db_url":"made-up"}}`)
	refused(`{"packageId":"`+id+`"}`, "db_url")
	p.save(`{"packageId":""}`)
	p.save(`{"vars":{"extra":{"Database_URL":"made-up"}}}`)
	refused(`{"packageId":"`+id+`"}`, "Database_URL")
	// Y lo que pondría la plantilla.
	tpl := createTemplate(t, p.config, `{"name":"T","playbooks":["site"],"vars":{"mail_key":"made-up"}}`)
	refused(`{"packageId":"`+id+`","templateId":"`+tpl.ID+`"}`, "mail_key")
}
