package domain

import (
	"archive/tar"
	"errors"
	"io/fs"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

// This repository's own playbooks must stay publishable: a rule that refuses
// them, or a playbook that breaks a rule, shows up here.
func TestPackageOfThisRepositorysPlaybooks(t *testing.T) {
	root := filepath.Join("..", "..", "..", "..", "infra", "ansible")
	list, err := exec.Command("git", "-C", root, "ls-files", "-z").Output()
	if err != nil {
		t.Fatalf("listing the folder: %v", err)
	}
	manifest, err := os.ReadFile(filepath.Join(root, PackageManifestFile))
	if err != nil {
		t.Fatal(err)
	}
	var m packageManifest
	if err := decodeOneDocument(manifest, &m); err != nil {
		t.Fatal(err)
	}
	// What the packer does: tracked files, minus what the manifest excludes.
	var files []tarFile
	excluded := 0
	for _, name := range strings.Split(strings.TrimRight(string(list), "\x00"), "\x00") {
		if ExcludedFromPackage(name, m.Exclude) {
			excluded++
			continue
		}
		full := filepath.Join(root, name)
		info, err := os.Lstat(full)
		if err != nil {
			t.Fatal(err)
		}
		f := tarFile{name: name, mode: int64(info.Mode().Perm())}
		if info.Mode()&fs.ModeSymlink != 0 {
			if f.link, err = os.Readlink(full); err != nil {
				t.Fatal(err)
			}
		} else {
			body, err := os.ReadFile(full)
			if err != nil {
				t.Fatal(err)
			}
			f.body, f.typ = string(body), tar.TypeReg
		}
		files = append(files, f)
	}
	bundle, err := InspectPackage(rawTarGz(t, files...))
	if err != nil {
		var r *PackageRejection
		errors.As(err, &r)
		t.Fatalf("infra/ansible is not publishable: %v %+v", err, r.Violations)
	}
	if excluded != 3 || len(bundle.Playbooks) < 20 {
		t.Errorf("%d excluded, %d playbooks", excluded, len(bundle.Playbooks))
	}
	// And it is still a net: the same folder with a password in it is refused.
	with := append(files, tarFile{name: "group_vars/all.yml", body: "db_password: Vq8-trial-pass\n"})
	got := violations(t, rawTarGz(t, with...))
	if len(got) != 1 || got[0].Path != "group_vars/all.yml" || got[0].Code != ViolationPlaintextSecret {
		t.Errorf("%+v", got)
	}
}
