package domain

import (
	"errors"
	"maps"
	"math"
	"regexp"
	"slices"
	"strconv"
	"strings"
)

// Las variables de una config llegan al inventario de Ansible de quien la
// corre. De las `ansible_*` sólo pasan las que cac necesita; ésas y las que
// los playbooks ponen en un comando tienen la forma de su valor, y ningún
// texto puede ser una plantilla. La app de
// escritorio y el MCP repiten lo mismo antes de correr
// (`mcp/src/ansible_vars.rs`): si cambia uno, cambia el otro.
// https://docs.ansible.com/ansible/latest/inventory_guide/intro_inventory.html#connecting-to-hosts-behavioral-inventory-parameters

var (
	ErrAnsibleVarNotAllowed = errors.New("ansible-var-not-allowed")
	ErrBadAnsibleValue      = errors.New("bad-ansible-value")
	ErrTemplateInVars       = errors.New("template-in-vars")
)

// VarError dice qué variable hay que quitar o corregir. Su texto sigue siendo
// el código, que es lo que viaja en la respuesta.
type VarError struct {
	Code error
	Var  string
}

func (e *VarError) Error() string { return e.Code.Error() }
func (e *VarError) Unwrap() error { return e.Code }

var (
	hostValue = regexp.MustCompile(`^[A-Za-z0-9._:][A-Za-z0-9._:-]{0,254}$`)
	userValue = regexp.MustCompile(`^[A-Za-z0-9_.][A-Za-z0-9_.-]{0,63}$`)
	// Un Python por su ruta, o el descubrimiento de Ansible.
	// https://docs.ansible.com/ansible/latest/reference_appendices/interpreter_discovery.html
	interpreterValue = regexp.MustCompile(`^(auto|auto_silent|auto_legacy|auto_legacy_silent|(/[A-Za-z0-9_.+-]+)*/python[0-9.]*)$`)
)

// Un nombre de dominio, sin puerto ni ruta.
var domainValue = regexp.MustCompile(`^[A-Za-z0-9_][A-Za-z0-9_.-]*$`)

// Las variables con forma obligada. Una `ansible_*` que no esté aquí no pasa.
var varShapes = map[string]func(any) bool{
	"public_ip":   matches(hostValue),
	"base_domain": func(v any) bool { s, ok := v.(string); return ok && len(s) <= 253 && domainValue.MatchString(s) },
	"ops_user":    matches(userValue),
	"ssh_port":    isPort,

	"ansible_host":               matches(hostValue),
	"ansible_port":               isPort,
	"ansible_user":               matches(userValue),
	"ansible_become":             isFlag,
	"ansible_become_user":        matches(userValue),
	"ansible_become_method":      func(v any) bool { return v == "sudo" || v == "su" },
	"ansible_python_interpreter": matches(interpreterValue),
}

func matches(re *regexp.Regexp) func(any) bool {
	return func(v any) bool {
		s, ok := v.(string)
		return ok && re.MatchString(s)
	}
}

func isPort(v any) bool {
	var n float64
	switch x := v.(type) {
	case int:
		n = float64(x)
	case float64:
		n = x
	case string:
		i, err := strconv.Atoi(x)
		if err != nil {
			return false
		}
		n = float64(i)
	default:
		return false
	}
	return n == math.Trunc(n) && n >= 1 && n <= 65535
}

func isFlag(v any) bool {
	switch v {
	case true, false, "true", "false", "yes", "no":
		return true
	}
	return false
}

// hasTemplate: algún texto o clave, a cualquier profundidad, lleva marcas de
// Jinja. `#jinja2:` cambia las marcas en la propia cadena.
// https://docs.ansible.com/ansible/latest/collections/ansible/builtin/template_module.html
func hasTemplate(v any) bool {
	switch x := v.(type) {
	case string:
		for _, mark := range []string{"{{", "{%", "{#", "#jinja2:"} {
			if strings.Contains(x, mark) {
				return true
			}
		}
	case []any:
		return slices.ContainsFunc(x, hasTemplate)
	case map[string]any:
		for k, e := range x {
			if hasTemplate(k) || hasTemplate(e) {
				return true
			}
		}
	}
	return false
}

func checkVar(name string, value any) error {
	if hasTemplate(value) {
		return &VarError{ErrTemplateInVars, name}
	}
	valid, ok := varShapes[name]
	if !ok {
		if strings.HasPrefix(strings.ToLower(name), "ansible_") {
			return &VarError{ErrAnsibleVarNotAllowed, name}
		}
		return nil
	}
	if !valid(value) {
		return &VarError{ErrBadAnsibleValue, name}
	}
	return nil
}

// CheckSecretVars: una variable secreta del paquete fijado no se guarda con su
// valor; va como referencia `op://`.
func CheckSecretVars(vars map[string]any, secret map[string]bool) error {
	for _, name := range slices.Sorted(maps.Keys(vars)) {
		if secret[name] && vars[name] != nil && vars[name] != "" {
			return &VarError{ErrSecretInVars, name}
		}
	}
	return nil
}
