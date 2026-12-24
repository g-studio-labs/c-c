//! Every route the MCP writes to has to be on the backend's list of what a
//! personal token reaches (`patWritable`): a missing one is a 403 for every
//! agent that no test with a fake server can see (command-and-control-764).

use std::path::Path;

use regex::Regex;

/// Calls whose path is built where the scan cannot follow, by the tool that
/// makes them. A new one fails until it is written here.
const BY_HAND: &[(&str, &str, &[&str])] = &[
    ("add_note_attachment", "&format!(\"/api/v1/{owner}/{}/attachments\", urlencode(&id))", &["/api/v1/tasks/{}/attachments", "/api/v1/notes/{}/attachments"]),
    ("edit_message", "&url", &["/api/v1/task-spaces/{}/chat/{}", "/api/v1/dm/{}/messages/{}"]),
];

/// Routes that answer a token 403 today, older than this test. Do not add to it
/// without saying so: each one is a tool that only works with a person's session.
const STILL_CLOSED: &[(&str, &str)] = &[("PUT", "/api/v1/organizations/{}/basecamp/people/{}")];

struct Call {
    file: String,
    line: usize,
    method: String,
    expr: String,
    at: usize,
}

/// The arguments of the call opening at `open`, split at top-level commas.
fn arguments(src: &str, open: usize) -> Vec<String> {
    let (mut depth, mut quoted, mut escaped) = (0, false, false);
    let mut out = vec![String::new()];
    for c in src[open..].chars() {
        if quoted {
            quoted = escaped || c != '"';
            escaped = !escaped && c == '\\';
        } else {
            match c {
                '"' => quoted = true,
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                ',' if depth == 1 => {
                    out.push(String::new());
                    continue;
                }
                _ => {}
            }
            if depth == 0 {
                break;
            }
        }
        out.last_mut().unwrap().push(c);
    }
    out[0].remove(0);
    out.iter().map(|a| a.trim().to_string()).collect()
}

/// The text of a statement or block starting at `from`: up to the `;` or the
/// closing brace that ends it.
fn statement(src: &str, from: usize) -> &str {
    let mut depth = 0;
    let block = src[from..].starts_with('{');
    for (i, c) in src[from..].char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth < 0 || (block && depth == 0) {
                    return &src[from..from + i];
                }
            }
            ';' if depth == 0 => return &src[from..from + i],
            _ => {}
        }
    }
    &src[from..]
}

/// Every path `expr` can stand for where it is used.
fn paths(src: &str, expr: &str, at: usize, depth: usize) -> Vec<String> {
    if depth > 5 {
        return vec![];
    }
    let literal = Regex::new(r#""(/api/[^"]*|\{[a-z_]+\}[^"]*)""#).unwrap();
    let mut out = vec![];
    for m in literal.captures_iter(expr) {
        let text = &m[1];
        match text.strip_prefix('{').and_then(|t| t.split_once('}')) {
            Some((name, rest)) => out.extend(paths(src, name, at, depth + 1).into_iter().map(|p| p + rest)),
            None => out.push(text.to_string()),
        }
    }
    if !out.is_empty() {
        return out;
    }
    let e = expr.trim_start_matches('&').trim();
    // `format!("{}/x", base_expr, ..)`: the first placeholder is the base.
    if let Some(args) = e.strip_prefix("format!") {
        let args = arguments(args, 0);
        if let Some(rest) = args[0].strip_prefix("\"{}").and_then(|r| r.strip_suffix('"')) {
            return paths(src, &args[1], at, depth + 1).into_iter().map(|p| p + rest).collect();
        }
        return out;
    }
    if Regex::new(r"^[a-z_]+$").unwrap().is_match(e) {
        let binding = Regex::new(&format!(r"let (mut )?\(?{e}\b[^=;]*=")).unwrap();
        if let Some(m) = binding.find_iter(&src[..at]).last() {
            return paths(src, statement(src, m.end()), m.start(), depth + 1);
        }
        return out;
    }
    if let Some(name) = Regex::new(r"^(?:[a-z_]+\.)?([a-z_]+)\(").unwrap().captures(e) {
        // Every definition of that name: a method may only call the function.
        return src
            .match_indices(&format!("fn {}(", &name[1]))
            .flat_map(|(start, _)| {
                let body = start + src[start..].find('{').unwrap_or(0);
                paths(src, statement(src, body), body, depth + 1)
            })
            .collect();
    }
    out
}

fn calls(file: &str, src: &str) -> Vec<Call> {
    let call = Regex::new(r"\bapi_(post|put|patch|delete|upload|form)\(").unwrap();
    call.captures_iter(src)
        .filter_map(|m| {
            let whole = m.get(0).unwrap();
            if src[..whole.start()].ends_with("fn ") {
                return None;
            }
            let args = arguments(src, whole.end() - 1);
            let (method, path) = match &m[1] {
                "form" => (args[1].trim_matches('"').to_string(), args[2].clone()),
                "upload" => ("POST".to_string(), args[1].clone()),
                verb => (verb.to_uppercase(), args[1].clone()),
            };
            let line = src[..whole.start()].matches('\n').count() + 1;
            Some(Call { file: file.into(), line, method, expr: path, at: whole.start() })
        })
        .collect()
}

#[test]
fn every_route_the_mcp_writes_to_is_open_to_tokens() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let middleware = std::fs::read_to_string(root.join("../backend/internal/adapters/middleware/middleware.go")).unwrap();
    let entry = Regex::new(r"\{http\.Method(\w+), regexp\.MustCompile\(`([^`]+)`\)").unwrap();
    let open: Vec<(String, Regex)> = entry
        .captures_iter(&middleware)
        .map(|m| (m[1].to_uppercase(), Regex::new(&m[2]).unwrap()))
        .collect();
    assert!(open.len() > 50, "patWritable was not read");

    let placeholder = Regex::new(r"\{[^}]*\}").unwrap();
    let reaches = |method: &str, path: &str| {
        let path = path.split('?').next().unwrap();
        // Some routes only take a UUID or a number.
        ["x", "00000000-0000-0000-0000-000000000000", "1"].iter().any(|id| {
            let concrete = placeholder.replace_all(path, *id);
            open.iter().any(|(m, r)| m == method && r.is_match(&concrete))
        })
    };

    let arm = Regex::new(r#"(?m)^        (?:\| )?"([a-z_]+)"[^\n]*=>"#).unwrap();
    let (mut seen, mut lost, mut closed) = (0, vec![], vec![]);
    for file in std::fs::read_dir(root.join("src")).unwrap() {
        let file = file.unwrap().path();
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".rs") {
            continue;
        }
        let src = std::fs::read_to_string(&file).unwrap();
        for call in calls(&name, &src) {
            seen += 1;
            // The tool whose match arm the call sits in.
            let tool = arm.captures_iter(&src[..call.at]).last().map(|m| m[1].to_string()).unwrap_or_default();
            let mut found: Vec<String> = BY_HAND
                .iter()
                .filter(|(t, e, _)| *t == tool && *e == call.expr)
                .flat_map(|(_, _, p)| p.iter().map(|p| p.to_string()))
                .collect();
            if found.is_empty() {
                found = paths(&src, &call.expr, call.at, 0);
            }
            if found.is_empty() {
                lost.push(format!("{}:{} {} {}", call.file, call.line, call.method, call.expr));
            }
            for path in found {
                if !reaches(&call.method, &path) && !STILL_CLOSED.contains(&(call.method.as_str(), path.as_str())) {
                    closed.push(format!("{}:{} {} {path}", call.file, call.line, call.method));
                }
            }
        }
    }
    assert!(seen > 90, "only {seen} write calls found: did the helpers change?");
    assert!(lost.is_empty(), "paths this test cannot follow, add them to BY_HAND:\n{}", lost.join("\n"));
    assert!(closed.is_empty(), "a personal token gets 403 here (patWritable in middleware.go):\n{}", closed.join("\n"));
}
