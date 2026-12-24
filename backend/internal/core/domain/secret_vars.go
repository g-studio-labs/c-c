package domain

import (
	"maps"
	"regexp"
	"slices"
	"strings"
)

var nameSeparators = strings.NewReplacer("-", "", "_", "", ".", "")

var plainName = regexp.MustCompile(`^[A-Za-z_][A-Za-z0-9_]{0,63}$`)

func foldName(name string) string { return nameSeparators.Replace(strings.ToLower(name)) }

// SecretNames son los nombres que un manifiesto declara secretos, el de la
// variable y el de su `from`, ya sin mayúsculas ni separadores.
type SecretNames map[string]bool

func (s SecretNames) Add(names ...string) {
	for _, name := range names {
		if name != "" {
			s[foldName(name)] = true
		}
	}
}

// ExposedSecrets es la única que decide qué trae con su valor algo declarado
// secreto, a cualquier profundidad. La app y la nativa repiten la regla con los
// mismos casos (testdata/secret_vars.json).
func ExposedSecrets(vars map[string]any, secret SecretNames) []string {
	var found []string
	var walk func(top string, value any)
	visit := func(top, key string, value any) {
		if secret[foldName(key)] && value != nil && value != "" {
			name := top
			if key == top || plainName.MatchString(key) {
				name = key
			}
			if !slices.Contains(found, name) {
				found = append(found, name)
			}
			return
		}
		walk(top, value)
	}
	walk = func(top string, value any) {
		switch v := value.(type) {
		case map[string]any:
			for _, key := range slices.Sorted(maps.Keys(v)) {
				visit(top, key, v[key])
			}
		case []any:
			for _, item := range v {
				walk(top, item)
			}
		}
	}
	for _, key := range slices.Sorted(maps.Keys(vars)) {
		visit(key, key, vars[key])
	}
	return found
}

// CheckSecretVars: lo que el paquete fijado declara secreto no se guarda con su
// valor; va como referencia `op://`.
func CheckSecretVars(vars map[string]any, secret SecretNames) error {
	if found := ExposedSecrets(vars, secret); len(found) > 0 {
		return &VarError{ErrSecretInVars, found[0]}
	}
	return nil
}
