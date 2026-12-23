package domain

import (
	"encoding/json"
	"errors"
	"os"
	"testing"
)

// Los casos viven en un fichero porque el cliente corre los mismos
// (`mcp/src/ansible_vars.rs`): es lo que impide que las dos reglas se separen.
func TestServerVarsAcceptedAndRefused(t *testing.T) {
	raw, err := os.ReadFile("testdata/server_vars.json")
	if err != nil {
		t.Fatal(err)
	}
	var cases []struct {
		Vars map[string]any `json:"vars"`
		Want *string        `json:"want"`
	}
	if err := json.Unmarshal(raw, &cases); err != nil {
		t.Fatal(err)
	}
	if len(cases) < 130 {
		t.Fatalf("only %d cases were read", len(cases))
	}
	for _, c := range cases {
		got, want := "", ""
		if err := ValidateConfigVars(c.Vars, nil); err != nil {
			got = err.Error()
		}
		if c.Want != nil {
			want = *c.Want
		}
		if got != want {
			t.Errorf("%#v: got %q, want %q", c.Vars, got, want)
		}
	}
}

// Quien guarda tiene que saber cuál quitar, y siempre la misma con varias.
func TestARefusedVarIsNamed(t *testing.T) {
	vars := map[string]any{"ansible_ssh_common_args": "-v", "zz": "{{ x }}", "base_domain": "x.dev"}
	for range 20 {
		var named *VarError
		err := ValidateConfigVars(vars, nil)
		if !errors.As(err, &named) || named.Var != "ansible_ssh_common_args" {
			t.Fatalf("got %#v", err)
		}
		if err.Error() != "ansible-var-not-allowed" {
			t.Fatalf("the code on the wire changed: %q", err.Error())
		}
	}
}
