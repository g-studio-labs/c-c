//! Los puntos de una página compartida: lo que un enlace deja aprobar, elegir
//! o contestar (command-and-control-577, D1).
//!
//! Se marcan en el markdown con `[[<id>]]` o `[[<id> <tipo>]]`. Este parser es
//! **el mismo** que `ParsePoints` de Go (`backend/internal/core/domain/
//! doc_points.go`): el servidor registra los puntos con el suyo y quien
//! redacta (la app, el MCP) necesita ver los mismos para avisar de un
//! marcador que no va a valer. Lo que los ata es `tests/fixtures/
//! doc_points.json`, que escribe Go con sus casos y lee `the_rust_parser_
//! agrees_with_go`. Las palabras del tipo van en castellano a propósito.
//!
//! No hay `regex` en el core: el marcador se busca a mano, con las mismas
//! reglas que la expresión de Go (ver `find_markers`).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const KIND_APPROVE: &str = "aprobar";
pub const KIND_CHOOSE: &str = "elegir";
pub const KIND_DATA: &str = "dato";

pub const WARN_DUPLICATE: &str = "duplicate";
pub const WARN_SECOND_IN_BLOCK: &str = "second-in-block";
pub const WARN_BAD_KIND: &str = "bad-kind";
pub const WARN_BAD_OPTIONS: &str = "bad-options";

const MAX_POINT_TEXT_CHARS: usize = 1000;

/// Un punto de la página tal como el parser lo encuentra. `text` es el de su
/// bloque **sin el marcador**, y `hash` sale sólo de él.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct DocPoint {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub options: Vec<String>,
    pub text: String,
    pub hash: String,
    /// `row`, `item`, `heading` o `paragraph`.
    pub block: String,
}

/// Algo del marcador que el parser no adivina: el punto no se registra.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct PointWarning {
    pub id: String,
    pub kind: String,
}

impl PointWarning {
    /// La frase para quien redacta, por qué ese marcador no vale.
    pub fn reason(&self) -> String {
        let id = &self.id;
        match self.kind.as_str() {
            WARN_DUPLICATE => format!("[[{id}]] is already used by another point of this page"),
            WARN_SECOND_IN_BLOCK => format!("[[{id}]] is a second marker in the same row, item or paragraph: only the first one counts"),
            WARN_BAD_KIND => format!("[[{id}]] has an unknown kind: use aprobar, dato or elegir:A,B"),
            WARN_BAD_OPTIONS => format!("[[{id}]] needs 2 to 8 different options of letters, digits and hyphens"),
            other => format!("[[{id}]]: {other}"),
        }
    }
}

/// Un marcador encontrado en una línea, con su posición en bytes.
#[derive(Debug, Clone)]
struct Marker {
    start: usize,
    end: usize,
    id: String,
    kind: String,
    options: Vec<String>,
    warn: Option<&'static str>,
}

/// sha256 del texto con los espacios colapsados, en hexadecimal.
pub fn point_hash(text: &str) -> String {
    let sum = Sha256::digest(collapse_spaces(text).as_bytes());
    sum.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn collapse_spaces(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// El `\s` de Go (RE2): sólo ASCII.
fn is_re_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0c | b'\r')
}

/// Reemplaza por espacios (mismo largo en bytes) lo que va entre dos comillas
/// invertidas: un marcador dentro de un código en línea es texto.
fn mask_inline_code(line: &str) -> Vec<u8> {
    let mut bytes = line.as_bytes().to_vec();
    let mut at = 0;
    while let Some(open) = bytes[at..].iter().position(|&b| b == b'`').map(|p| p + at) {
        let Some(close) = bytes[open + 1..].iter().position(|&b| b == b'`').map(|p| p + open + 1) else { break };
        bytes[open..=close].fill(b' ');
        at = close + 1;
    }
    bytes
}

/// Los marcadores de una línea. Calca la expresión de Go
/// `\\?\[\\?\[([^\[\]\\\s]+)(?:\s+([^\[\]\\]*))?\\?\]\\?\]`: un `\` opcional
/// delante de cada corchete (el editor web escapa `[[…]]` así), el id (todo lo
/// que no sea corchete, `\` ni espacio), y tras espacios el tipo. Un id que no
/// cumple `^[0-9A-Za-z][0-9A-Za-z.-]{0,19}$` no es un marcador: se queda como
/// texto, sin aviso.
fn find_markers(line: &str) -> Vec<Marker> {
    let masked = mask_inline_code(line);
    let at = |i: usize| masked.get(i).copied();
    let mut out = Vec::new();
    let mut i = 0;
    while i < masked.len() {
        let mut p = i;
        if at(p) == Some(b'\\') {
            p += 1;
        }
        if at(p) != Some(b'[') {
            i += 1;
            continue;
        }
        p += 1;
        if at(p) == Some(b'\\') {
            p += 1;
        }
        if at(p) != Some(b'[') {
            i += 1;
            continue;
        }
        p += 1;
        let id_start = p;
        while at(p).is_some_and(|b| !matches!(b, b'[' | b']' | b'\\') && !is_re_space(b)) {
            p += 1;
        }
        if p == id_start {
            i += 1;
            continue;
        }
        let id_end = p;
        let mut rest = (id_end, id_end);
        if at(p).is_some_and(is_re_space) {
            while at(p).is_some_and(is_re_space) {
                p += 1;
            }
            let rest_start = p;
            while at(p).is_some_and(|b| !matches!(b, b'[' | b']' | b'\\')) {
                p += 1;
            }
            rest = (rest_start, p);
        }
        if at(p) == Some(b'\\') {
            p += 1;
        }
        if at(p) != Some(b']') {
            i += 1;
            continue;
        }
        p += 1;
        if at(p) == Some(b'\\') {
            p += 1;
        }
        if at(p) != Some(b']') {
            i += 1;
            continue;
        }
        p += 1;
        // Un marcador (con o sin id válido) consume su tramo, como en Go.
        let start = i;
        i = p;
        let id = String::from_utf8_lossy(&masked[id_start..id_end]).into_owned();
        if !valid_id(&id) {
            continue;
        }
        let rest = String::from_utf8_lossy(&masked[rest.0..rest.1]).trim().to_string();
        let (kind, options, warn) = parse_kind(&rest);
        out.push(Marker { start, end: p, id, kind, options, warn });
    }
    out
}

fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    let first = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    first && id.chars().count() <= 20 && chars.all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

fn valid_option(option: &str) -> bool {
    let len = option.chars().count();
    (1..=20).contains(&len) && option.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn parse_kind(rest: &str) -> (String, Vec<String>, Option<&'static str>) {
    if rest.is_empty() || rest == KIND_APPROVE {
        return (KIND_APPROVE.into(), vec![], None);
    }
    if rest == KIND_DATA {
        return (KIND_DATA.into(), vec![], None);
    }
    if let Some(list) = rest.strip_prefix("elegir:") {
        let options: Vec<&str> = list.split(',').collect();
        let mut seen = std::collections::HashSet::new();
        if !(2..=8).contains(&options.len()) || options.iter().any(|o| !valid_option(o) || !seen.insert(*o)) {
            return (String::new(), vec![], Some(WARN_BAD_OPTIONS));
        }
        return (KIND_CHOOSE.into(), options.into_iter().map(String::from).collect(), None);
    }
    (String::new(), vec![], Some(WARN_BAD_KIND))
}

fn remove_markers(line: &str, markers: &[Marker]) -> String {
    let mut out = String::with_capacity(line.len());
    let mut pos = 0;
    for marker in markers {
        out.push_str(&line[pos..marker.start]);
        pos = marker.end;
    }
    out.push_str(&line[pos..]);
    out
}

fn strip_markers(text: &str) -> String {
    remove_markers(text, &find_markers(text))
}

fn clip(text: &str) -> String {
    let collapsed = collapse_spaces(text);
    if collapsed.chars().count() > MAX_POINT_TEXT_CHARS {
        collapsed.chars().take(MAX_POINT_TEXT_CHARS).collect::<String>().trim().to_string()
    } else {
        collapsed
    }
}

fn is_table_row(line: &str) -> bool {
    line.trim().starts_with('|')
}

fn is_table_separator(line: &str) -> bool {
    let trimmed = line.trim().trim_matches('|');
    trimmed.trim_start_matches(['-', ':', '|', ' ']).is_empty() && trimmed.contains('-')
}

fn starts_indented(line: &str) -> bool {
    line.starts_with(' ') || line.starts_with('\t')
}

/// Cuánto mide el comienzo de un elemento de lista (`- `, `1. `, `2) `), si la
/// línea lo tiene: `^\s*(?:[-*+]|\d{1,9}[.)])\s+`.
fn list_item_prefix(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut p = 0;
    while bytes.get(p).copied().is_some_and(is_re_space) {
        p += 1;
    }
    match bytes.get(p).copied() {
        Some(b'-' | b'*' | b'+') => p += 1,
        Some(b'0'..=b'9') => {
            let digits = bytes[p..].iter().take_while(|b| b.is_ascii_digit()).count();
            if digits > 9 || !matches!(bytes.get(p + digits).copied(), Some(b'.' | b')')) {
                return None;
            }
            p += digits + 1;
        }
        _ => return None,
    }
    let spaces = bytes[p..].iter().take_while(|&&b| is_re_space(b)).count();
    (spaces > 0).then_some(p + spaces)
}

fn is_list_item(line: &str) -> bool {
    list_item_prefix(line).is_some()
}

/// El texto y el nivel de un título ATX; nivel 0 si no lo es.
fn markdown_heading(line: &str) -> (String, usize) {
    let level = line.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&level) || !line[level..].starts_with(' ') {
        return (String::new(), 0);
    }
    (line[level..].trim().trim_end_matches('#').trim().to_string(), level)
}

/// Cada línea con si es de un bloque de código (las vallas incluidas) y su
/// título, como `scanMarkdownLines` de Go.
fn scan_lines(body: &str) -> Vec<(&str, bool, usize)> {
    let mut fence = "";
    body.split('\n')
        .map(|line| {
            let trimmed = line.trim_start_matches([' ', '\t']);
            let marker = if trimmed.starts_with("```") {
                "```"
            } else if trimmed.starts_with("~~~") {
                "~~~"
            } else {
                ""
            };
            if fence.is_empty() && !marker.is_empty() {
                fence = marker;
            } else if !fence.is_empty() && marker == fence {
                fence = "";
            }
            let in_code = !fence.is_empty() || !marker.is_empty();
            let level = if in_code { 0 } else { markdown_heading(line).1 };
            (line, in_code, level)
        })
        .collect()
}

fn row_text(line: &str, markers: &[Marker]) -> String {
    let clean = remove_markers(line, markers).replace("\\|", "\0");
    let cells: Vec<String> = clean.split('|').map(|cell| collapse_spaces(&cell.replace('\0', "|"))).filter(|cell| !cell.is_empty()).collect();
    cells.join(" | ")
}

#[derive(Default)]
struct Collected {
    points: Vec<DocPoint>,
    warnings: Vec<PointWarning>,
    seen: std::collections::HashSet<String>,
}

impl Collected {
    /// Los marcadores de un bloque: el primero vale; un segundo del mismo
    /// bloque se avisa y se ignora.
    fn register(&mut self, block: &str, lines: std::ops::Range<usize>, markers: &[Vec<Marker>], text: impl FnOnce() -> String) {
        let mut taken = false;
        let mut text = Some(text);
        for line in lines {
            for marker in &markers[line] {
                if let Some(warn) = marker.warn {
                    self.warnings.push(PointWarning { id: marker.id.clone(), kind: warn.into() });
                } else if taken {
                    self.warnings.push(PointWarning { id: marker.id.clone(), kind: WARN_SECOND_IN_BLOCK.into() });
                } else if self.seen.contains(&marker.id) {
                    self.warnings.push(PointWarning { id: marker.id.clone(), kind: WARN_DUPLICATE.into() });
                    taken = true;
                } else {
                    self.seen.insert(marker.id.clone());
                    taken = true;
                    let text = (text.take().expect("a block registers once"))();
                    self.points.push(DocPoint { id: marker.id.clone(), kind: marker.kind.clone(), options: marker.options.clone(), hash: point_hash(&text), text, block: block.into() });
                }
            }
        }
    }
}

/// Los puntos de un cuerpo, en el orden en que aparecen, y lo que no pudo
/// aceptar. El bloque de un punto es su fila de tabla, su elemento de lista
/// (con las líneas que continúan), su título (con la sección hasta el
/// siguiente de su nivel o superior) o su párrafo.
pub fn parse_points(body: &str) -> (Vec<DocPoint>, Vec<PointWarning>) {
    let scanned = scan_lines(body);
    let lines: Vec<&str> = scanned.iter().map(|l| l.0).collect();
    let code: Vec<bool> = scanned.iter().map(|l| l.1).collect();
    let level: Vec<usize> = scanned.iter().map(|l| l.2).collect();
    let markers: Vec<Vec<Marker>> = lines.iter().map(|line| find_markers(line)).collect();
    let n = lines.len();
    let mut found = Collected::default();

    let mut i = 0;
    while i < n {
        if code[i] || lines[i].trim().is_empty() {
            i += 1;
        } else if level[i] > 0 {
            let (start, heading_level) = (i, level[i]);
            let mut end = start + 1;
            while end < n && (code[end] || level[end] == 0 || level[end] > heading_level) {
                end += 1;
            }
            found.register("heading", start..start + 1, &markers, || {
                let mut parts = vec![strip_markers(&markdown_heading(lines[start]).0)];
                parts.extend((start + 1..end).filter(|&j| !code[j]).map(|j| strip_markers(lines[j])));
                clip(&parts.join(" "))
            });
            i += 1;
        } else if is_table_row(lines[i]) {
            if !is_table_separator(lines[i]) {
                let row = i;
                found.register("row", row..row + 1, &markers, || clip(&row_text(lines[row], &markers[row])));
            }
            i += 1;
        } else if is_list_item(lines[i]) {
            let start = i;
            let mut end = i + 1;
            while end < n && !code[end] && !lines[end].trim().is_empty() && starts_indented(lines[end]) && !is_table_row(lines[end]) && !is_list_item(lines[end]) {
                end += 1;
            }
            found.register("item", start..end, &markers, || {
                let first = remove_markers(lines[start], &markers[start]);
                let first = first[list_item_prefix(&first).unwrap_or(0)..].to_string();
                let mut parts = vec![first];
                parts.extend((start + 1..end).map(|j| remove_markers(lines[j], &markers[j])));
                clip(&parts.join(" "))
            });
            i = end;
        } else {
            let start = i;
            let mut end = i + 1;
            while end < n && !code[end] && !lines[end].trim().is_empty() && level[end] == 0 && !is_table_row(lines[end]) && !is_list_item(lines[end]) {
                end += 1;
            }
            found.register("paragraph", start..end, &markers, || {
                let parts: Vec<String> = (start..end).map(|j| remove_markers(lines[j], &markers[j])).collect();
                clip(&parts.join(" "))
            });
            i = end;
        }
    }
    (found.points, found.warnings)
}

/// La ficha de texto con que se enseña un marcador en una página: el pintor de
/// markdown de la app nativa no sabe de `[[…]]`, y un `[[1.1 aprobar]]` crudo
/// en una tabla es ruido. En negrita para que se vea.
pub fn point_chip(id: &str) -> String {
    format!("**⟦{id}⟧**")
}

/// La línea con sus marcadores cambiados por la ficha. Sólo los que valen
/// sintácticamente: un `[[1 aprobado]]` con el tipo mal escrito se queda como
/// está, para que quien redacta lo vea. Un marcador dentro de código en línea
/// no se toca.
pub(crate) fn chip_markers(line: &str) -> String {
    let markers: Vec<Marker> = find_markers(line).into_iter().filter(|m| m.warn.is_none()).collect();
    let mut out = String::with_capacity(line.len());
    let mut pos = 0;
    for marker in &markers {
        out.push_str(&line[pos..marker.start]);
        out.push_str(&point_chip(&marker.id));
        pos = marker.end;
    }
    out.push_str(&line[pos..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// El parser de Rust da, para cada cuerpo que Go escribió en el contrato,
    /// los mismos puntos (id, tipo, opciones, texto, hash y bloque) y los
    /// mismos avisos.
    ///
    /// Roturas que atrapa: cualquier regla del parser de Go que éste no
    /// copie (el `\|` dentro de una celda, la sección de un título, el
    /// escapado `\[\[`, el código en línea, un segundo marcador por bloque,
    /// los tipos y las opciones); el hash sobre otro texto.
    #[test]
    fn the_rust_parser_agrees_with_go() {
        let path = format!("{}/tests/fixtures/doc_points.json", env!("CARGO_MANIFEST_DIR"));
        let contract: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let cases = contract["cases"].as_array().unwrap();
        assert!(cases.len() >= 11, "the contract lost cases");
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let (points, warnings) = parse_points(case["body"].as_str().unwrap());
            let want_points: Vec<DocPoint> = serde_json::from_value(case["points"].clone()).unwrap();
            let want_warnings: Vec<PointWarning> = serde_json::from_value(case["warnings"].clone()).unwrap();
            assert_eq!(points, want_points, "points of {name}");
            assert_eq!(warnings, want_warnings, "warnings of {name}");
        }
    }

    /// El hash no depende de los espacios de más, pero sí de las palabras.
    ///
    /// Rotura que atrapa: hashear el texto sin colapsar (un reflujo de la
    /// página marcaría stale una respuesta buena).
    #[test]
    fn the_hash_ignores_extra_spaces_and_nothing_else() {
        assert_eq!(point_hash("a  b\n c"), point_hash("a b c"));
        assert_ne!(point_hash("a b c"), point_hash("a b d"));
        assert_eq!(point_hash(""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    }

    /// Un marcador en una tabla, en un título y dentro de código: la ficha
    /// sustituye al primero y al segundo, el tercero se queda.
    ///
    /// Roturas que atrapa: dejar `[[1.1 aprobar]]` crudo en la tabla; tocar el
    /// marcador de un código en línea; perder el escapado del editor web
    /// (`\[\[…\]\]`); cambiar uno con el tipo mal escrito (quien redacta
    /// dejaría de verlo); comerse el texto que lo rodea.
    #[test]
    fn a_marker_is_shown_as_a_chip_and_code_is_left_alone() {
        assert_eq!(chip_markers("| [[1.1 aprobar]] | Inicio |"), "| **⟦1.1⟧** | Inicio |");
        assert_eq!(chip_markers("## Título [[2 elegir:A,B]]"), "## Título **⟦2⟧**");
        assert_eq!(chip_markers(r"- \[\[4.1 dato\]\] ¿Quién?"), "- **⟦4.1⟧** ¿Quién?");
        assert_eq!(chip_markers("Usa `[[1.2]]` así y [[1.3]]."), "Usa `[[1.2]]` así y **⟦1.3⟧**.");
        assert_eq!(chip_markers("- [[1 aprobado]] texto"), "- [[1 aprobado]] texto");
        assert_eq!(chip_markers("sin marcador"), "sin marcador");
    }

    /// Un tipo mal escrito se avisa con una frase que nombra el marcador.
    ///
    /// Rotura que atrapa: un aviso que no dice cuál marcador es.
    #[test]
    fn a_warning_says_which_marker_it_is_about() {
        let (points, warnings) = parse_points("- [[7 aprobado]] texto");
        assert!(points.is_empty());
        assert!(warnings[0].reason().contains("[[7]]"));
        assert!(warnings[0].reason().contains("aprobar"));
    }
}
