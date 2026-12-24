package domain

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"encoding/json"
	"errors"
	"os"
	"slices"
	"strings"
	"testing"

	"gopkg.in/yaml.v3"
)

func archiveWithManifest(t *testing.T, manifest []byte) []byte {
	t.Helper()
	var out bytes.Buffer
	gz := gzip.NewWriter(&out)
	tw := tar.NewWriter(gz)
	if err := tw.WriteHeader(&tar.Header{Name: PackageManifestFile, Mode: 0o644, Size: int64(len(manifest)), Typeflag: tar.TypeReg}); err != nil {
		t.Fatal(err)
	}
	if _, err := tw.Write(manifest); err != nil {
		t.Fatal(err)
	}
	if err := errors.Join(tw.Close(), gz.Close()); err != nil {
		t.Fatal(err)
	}
	return out.Bytes()
}

// La tabla que también leen la app y la nativa.
func TestExposedSecretsSharedCases(t *testing.T) {
	raw, err := os.ReadFile("testdata/secret_vars.json")
	if err != nil {
		t.Fatal(err)
	}
	var table struct {
		Declared []map[string]any `json:"declared"`
		Cases    []struct {
			Vars map[string]any `json:"vars"`
			Want []string       `json:"want"`
		} `json:"cases"`
	}
	if err := json.Unmarshal(raw, &table); err != nil {
		t.Fatal(err)
	}
	manifest, err := yaml.Marshal(map[string]any{"version": 2, "playbooks": []any{map[string]any{"id": "p", "file": "p.yml", "vars": table.Declared}}})
	if err != nil {
		t.Fatal(err)
	}
	secret, err := SecretVars(archiveWithManifest(t, manifest))
	if err != nil {
		t.Fatal(err)
	}
	for _, c := range table.Cases {
		if got := ExposedSecrets(c.Vars, secret); !slices.Equal(got, c.Want) {
			t.Errorf("%v: got %v, want %v", c.Vars, got, c.Want)
		}
	}
}

// Contra el manifiesto real de cac-infra: lo normal se sigue guardando y lo
// secreto se rechaza en sus cuatro formas.
func TestTheRealManifestKeepsItsPlainVarsAndRefusesItsSecrets(t *testing.T) {
	raw, err := os.ReadFile("../../../../infra/ansible/cac.playbooks.yml")
	if err != nil {
		t.Fatal(err)
	}
	var manifest packageManifest
	if err := decodeOneDocument(raw, &manifest); err != nil {
		t.Fatal(err)
	}
	secret, err := SecretVars(archiveWithManifest(t, raw))
	if err != nil {
		t.Fatal(err)
	}
	plain, hidden := map[string]any{}, map[string]string{}
	for _, playbook := range manifest.Playbooks {
		for _, v := range playbook.Vars {
			if ok, _ := clientBool(v.Secret); ok || v.From != nil {
				from := ""
				if v.From != nil {
					from = *v.From
				}
				hidden[v.Name] = from
				continue
			}
			plain[v.Name] = "made-up"
		}
	}
	if len(plain) == 0 || len(hidden) == 0 {
		t.Fatal("the manifest gave nothing to check")
	}
	for name := range hidden {
		delete(plain, name)
	}
	if found := ExposedSecrets(plain, secret); found != nil {
		t.Errorf("plain variables refused: %v", found)
	}
	for name, from := range hidden {
		forms := []map[string]any{
			{name: "made-up"},
			{strings.ToUpper(name): "made-up"},
			{"extra": []any{map[string]any{name: "made-up"}}},
		}
		if from != "" {
			forms = append(forms, map[string]any{from: "made-up"})
		}
		for _, vars := range forms {
			if len(ExposedSecrets(vars, secret)) != 1 {
				t.Errorf("%v was not refused", vars)
			}
		}
	}
	t.Logf("%d plain, %d secret", len(plain), len(hidden))
}
