//! Las variables de la config de un servidor, antes de volverlas inventario.
//!
//! cac ya las rechaza al guardar
//! (`backend/internal/core/domain/server_config_vars.go`: si cambia uno, cambia
//! el otro, y los dos corren los mismos casos). Esto se repite aquí porque una
//! config guardada antes de esa regla sigue en la base.
//! <https://docs.ansible.com/ansible/latest/inventory_guide/intro_inventory.html#connecting-to-hosts-behavioral-inventory-parameters>

use serde_json::{Map, Value};

/// Las variables con forma obligada. Una `ansible_*` que no esté aquí no pasa.
fn shape(name: &str) -> Option<fn(&Value) -> bool> {
    Some(match name {
        "public_ip" => is_host,
        "base_domain" => is_domain,
        "ops_user" => is_user,
        "ssh_port" => is_port,
        "ansible_host" => is_host,
        "ansible_port" => is_port,
        "ansible_user" | "ansible_become_user" => is_user,
        "ansible_become" => is_flag,
        "ansible_become_method" => |v| matches!(v.as_str(), Some("sudo" | "su")),
        "ansible_python_interpreter" => is_interpreter,
        _ => return None,
    })
}

fn word(s: &str, max: usize, extra: &str) -> bool {
    !s.is_empty()
        && s.len() <= max
        && !s.starts_with('-')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
}

fn is_host(v: &Value) -> bool {
    v.as_str().is_some_and(|s| word(s, 255, "._:-"))
}

/// Un nombre de dominio, sin puerto ni ruta.
fn is_domain(v: &Value) -> bool {
    v.as_str().is_some_and(|s| word(s, 253, "_.-") && !s.starts_with('.'))
}

fn is_user(v: &Value) -> bool {
    v.as_str().is_some_and(|s| word(s, 64, "_.-"))
}

fn is_port(v: &Value) -> bool {
    let n = match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse::<i64>().ok().map(|i| i as f64),
        _ => None,
    };
    n.is_some_and(|n| n.fract() == 0.0 && (1.0..=65535.0).contains(&n))
}

fn is_flag(v: &Value) -> bool {
    v.is_boolean() || matches!(v.as_str(), Some("true" | "false" | "yes" | "no"))
}

/// Un Python por su ruta, o el descubrimiento de Ansible.
/// <https://docs.ansible.com/ansible/latest/reference_appendices/interpreter_discovery.html>
fn is_interpreter(v: &Value) -> bool {
    let Some(s) = v.as_str() else { return false };
    if matches!(s, "auto" | "auto_silent" | "auto_legacy" | "auto_legacy_silent") {
        return true;
    }
    let Some(path) = s.strip_prefix('/') else { return false };
    let segment = |p: &str| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || "_.+-".contains(c));
    path.split('/').all(segment)
        && path
            .rsplit('/')
            .next()
            .and_then(|last| last.strip_prefix("python"))
            .is_some_and(|version| version.chars().all(|c| c.is_ascii_digit() || c == '.'))
}

/// Algún texto o clave, a cualquier profundidad, lleva marcas de Jinja.
/// `#jinja2:` cambia las marcas en la propia cadena.
/// <https://docs.ansible.com/ansible/latest/collections/ansible/builtin/template_module.html>
fn has_template(v: &Value) -> bool {
    let marked = |s: &str| ["{{", "{%", "{#", "#jinja2:"].iter().any(|m| s.contains(m));
    match v {
        Value::String(s) => marked(s),
        Value::Array(a) => a.iter().any(has_template),
        Value::Object(o) => o.iter().any(|(k, v)| marked(k) || has_template(v)),
        _ => false,
    }
}

/// Rechaza la primera variable que no puede correr, diciendo cuál quitar.
pub(crate) fn check(vars: &Map<String, Value>) -> Result<(), String> {
    for (name, value) in vars {
        let why = if has_template(value) {
            "it contains a template; write the final value"
        } else {
            match shape(name) {
                None if name.to_ascii_lowercase().starts_with("ansible_") => "that Ansible variable isn't allowed",
                Some(valid) if !valid(value) => "its value isn't valid",
                _ => continue,
            }
        };
        return Err(format!(
            "`{name}` can't run: {why}. Remove it from the server's configuration or its template, save and try again"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_vars_are_accepted_and_refused_like_the_server_does() {
        let cases: Vec<Value> = serde_json::from_str(include_str!(
            "../../backend/internal/core/domain/testdata/server_vars.json"
        ))
        .unwrap();
        assert!(cases.len() >= 130, "only {} cases were read", cases.len());
        let mut wrong = Vec::new();
        for case in &cases {
            let got = check(case["vars"].as_object().unwrap());
            let want = case["want"].as_str();
            let reason = match want {
                None => None,
                Some("ansible-var-not-allowed") => Some("isn't allowed"),
                Some("bad-ansible-value") => Some("value isn't valid"),
                Some("template-in-vars") => Some("contains a template"),
                Some(other) => panic!("unknown code {other}"),
            };
            let ok = match (&got, reason) {
                (Ok(()), None) => true,
                (Err(e), Some(r)) => e.contains(r),
                _ => false,
            };
            if !ok {
                wrong.push(format!("{}: {got:?}, want {want:?}", case["vars"]));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_stored_config_is_refused_before_any_run_naming_the_var() {
        let host = crate::ansible::HostSpec {
            name: "s".into(),
            address: "10.0.0.7".into(),
            port: 22,
            user: "ops".into(),
            groups: vec![],
            vars: serde_json::json!({ "ansible_connection": "local" }).as_object().unwrap().clone(),
        };
        let spec = crate::ansible::RunSpec {
            project_dir: std::env::temp_dir().display().to_string(),
            venv: None,
            playbook: "site.yml".into(),
            inventory: String::new(),
            host: Some(host),
            limit: None,
            vars: vec![],
            become_password: None,
            become_password_ref: None,
            check: true,
        };
        let refused = crate::ansible::validate(&spec).unwrap_err();
        assert!(refused.contains("`ansible_connection`") && refused.contains("Remove it"), "{refused}");
    }
}
