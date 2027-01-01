//! Lo que se lee en la fila de un canal o de un directo: la última línea en
//! limpio, su hora, si el otro la leyó y si anda por aquí.
//!
//! Vino de `app/src/lib/comms-preview.ts`, `lib/quote.ts`,
//! `components/chat/ReadTicks.tsx` y `lib/desde.ts` (`activo`). Son reglas
//! puras: ninguna pregunta al servidor.

use chrono::{DateTime, Datelike, Duration, TimeZone, Timelike, Utc};

use crate::texts::{text, Locale};

/// Cuánto hace, como mucho, que alguien dio señales para decir que anda por
/// aquí: la `VENTANA_MIN` de `lib/desde.ts`.
///
/// No es «en línea ahora»: la marca se escribe como mucho cada cinco minutos.
const PRESENCE_WINDOW_MINUTES: i64 = 10;

/// Si `ch` es de palabra para una expresión regular de JavaScript (`\w`):
/// letra o cifra ASCII, o `_`. Una «á» no lo es, y así se queda: es la regla
/// con la que la app de siempre limpia el énfasis.
fn is_word(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

/// Quita las vallas de código, y de la que abre, el lenguaje: lo que va
/// detrás hasta el final de su línea. Lo de dentro se queda.
///
/// Code opened and closed on one line has no language: what follows the marks
/// is the code, and dropping up to the end of the line would take the message.
fn without_fences(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    let mut opens = true;
    while let Some(at) = rest.find("```") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 3..];
        rest = match after.find('\n') {
            Some(end) if opens && !after[..end].contains('`') => &after[end + 1..],
            _ => after,
        };
        opens = !opens;
    }
    out.push_str(rest);
    out
}

/// `[texto](url)` → `texto`, e `![nombre](url)` → `🖼 nombre`.
fn without_links(body: &str) -> String {
    let chars: Vec<char> = body.chars().collect();
    let mut out = String::with_capacity(body.len());
    let mut at = 0;
    while at < chars.len() {
        let image = chars[at] == '!' && chars.get(at + 1) == Some(&'[');
        let open = if image { at + 1 } else { at };
        if chars[open] == '[' {
            // `[` … `]` pegado a `(` … `)`, sin otro `]` ni otro `)` en medio.
            let close = (open + 1..chars.len()).find(|index| chars[*index] == ']');
            let end = close
                .filter(|close| chars.get(close + 1) == Some(&'('))
                .and_then(|close| (close + 2..chars.len()).find(|index| chars[*index] == ')'));
            if let (Some(close), Some(end)) = (close.filter(|close| image || *close > open + 1), end) {
                let label: String = chars[open + 1..close].iter().collect();
                if image {
                    out.push('🖼');
                    if !label.is_empty() {
                        out.push(' ');
                    }
                }
                out.push_str(&label);
                at = end + 1;
                continue;
            }
        }
        out.push(chars[at]);
        at += 1;
    }
    out
}

/// Lo que marca el principio de una línea: un encabezado, una cita, una
/// viñeta o un número con punto, tras hasta tres espacios y con uno detrás.
fn without_line_marker(line: &str) -> &str {
    let indent = line.chars().take(3).take_while(|ch| ch.is_whitespace()).count();
    let rest = &line[line.char_indices().nth(indent).map_or(line.len(), |(at, _)| at)..];
    let hashes = rest.chars().take_while(|ch| *ch == '#').count();
    let digits = rest.chars().take_while(|ch| ch.is_ascii_digit()).count();
    let marker = if (1..=6).contains(&hashes) {
        hashes
    } else if rest.starts_with(['>', '-', '*', '+']) {
        1
    } else if digits > 0 && rest[digits..].starts_with('.') {
        digits + 1
    } else {
        return line;
    };
    let after = &rest[marker..];
    // Sin espacio detrás no es un marcador: `#42`, `-5`, `*énfasis*`.
    if !after.is_empty() && !after.starts_with(char::is_whitespace) {
        return line;
    }
    after.trim_start()
}

/// `*así*` y `_así_` → `así`, sin tocar los guiones bajos de un nombre
/// (`snake_case_name`): el que abre va tras algo que no es de palabra, y el
/// que cierra, antes.
fn without_single_emphasis(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mark = |ch: char| ch == '*' || ch == '_';
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        let opens = mark(chars[at])
            && (at == 0 || !is_word(chars[at - 1]))
            && chars.get(at + 1).is_some_and(|next| !next.is_whitespace());
        if opens {
            let close = (at + 2..chars.len()).find(|index| mark(chars[*index]));
            if let Some(close) = close.filter(|close| chars.get(close + 1).is_none_or(|after| !is_word(*after))) {
                out.extend(&chars[at + 1..close]);
                at = close + 1;
                continue;
            }
        }
        out.push(chars[at]);
        at += 1;
    }
    out
}

/// Las entidades que escribe el editor (`<` se guarda `&lt;`), deshechas de
/// una pasada: `&amp;lt;` es `&lt;`, no `<`.
fn without_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let known = after.find(';').filter(|end| *end <= 8).and_then(|end| {
            let name = &after[..end];
            let shown = match name {
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "#39" | "apos" => Some('\''),
                "nbsp" => Some(' '),
                "amp" => Some('&'),
                _ => name.strip_prefix('#').and_then(|code| code.parse::<u32>().ok()).and_then(char::from_u32),
            };
            shown.map(|shown| (shown, end))
        });
        match known {
            Some((shown, end)) => {
                out.push(shown);
                rest = &after[end + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Lo que dice un mensaje, en una línea y sin markdown (`quoteText`).
///
/// Es para reconocer de qué se habla, no para leerlo entero: un `**` o un
/// `[texto](url)` crudos en una línea de 13 px son ruido. Una imagen queda
/// como su nombre.
pub fn quote_text(body: &str) -> String {
    let body = without_links(&without_fences(body));
    let lines: Vec<&str> = body.lines().map(without_line_marker).collect();
    let mut plain = lines.join("\n");
    for mark in ["**", "__", "~~", "`"] {
        plain = plain.replace(mark, "");
    }
    let plain = without_single_emphasis(&plain);
    let one_line = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    without_entities(&one_line)
}

/// Each text that is not markup holds its place, while the markup is taken out,
/// with a character of its own: an address that goes away with one inside
/// must not hand its text to the next. They are the private characters of
/// plane 16; the icon fonts people paste from use the ones before.
const LITERALS: std::ops::RangeInclusive<char> = '\u{100000}'..='\u{10FFFD}';

fn placeholder(index: usize) -> Option<char> {
    u32::try_from(index).ok().and_then(|index| char::from_u32(*LITERALS.start() as u32 + index)).filter(|ch| LITERALS.contains(ch))
}

/// Code and escaped marks, out of the way of what reads marks: each becomes
/// its [`placeholder`]. Code cut off before its end runs to the end.
fn without_literals(body: &str, cut: bool) -> (String, Vec<String>) {
    let chars: Vec<char> = body.chars().filter(|ch| !LITERALS.contains(ch)).collect();
    let run = |at: usize| chars[at..].iter().take_while(|ch| **ch == '`').count();
    let mut out = String::with_capacity(body.len());
    let mut kept = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let Some(place) = placeholder(kept.len()) else {
            out.extend(&chars[at..]);
            break;
        };
        if chars[at] == '\\' && chars.get(at + 1).is_some_and(|next| "*_~`[]".contains(*next)) {
            kept.push(chars[at + 1].to_string());
            out.push(place);
            at += 2;
            continue;
        }
        if chars[at] != '`' {
            out.push(chars[at]);
            at += 1;
            continue;
        }
        let marks = run(at);
        let start = at + marks;
        let mut end = start;
        while end < chars.len() && run(end) != marks {
            end += run(end).max(1);
        }
        let closed = end < chars.len();
        if !closed && marks < 3 && !cut {
            out.extend(&chars[at..start]);
            at = start;
            continue;
        }
        let code: String = chars[start..end].iter().collect();
        // On one line there is no telling the language from the code: it stays.
        let opens_line = at == 0 || chars[at - 1] == '\n';
        let code = match code.split_once('\n') {
            Some((language, rest)) if marks >= 3 && opens_line && !language.trim().contains(|ch: char| ch.is_whitespace() || ch == '`') => rest.to_string(),
            _ => code,
        };
        kept.push(code);
        out.push(place);
        at = if closed { end + marks } else { end };
    }
    (out, kept)
}

/// `**this**`, `*this*` and `~~this~~` without their marks, and nothing else: a
/// `*.log`, a `2 * 3` or a `src/**` are not emphasis. Cut off before its end, a
/// double mark goes too.
fn without_pairs(chars: &[char], cut: bool) -> String {
    let run = |at: usize| chars[at..].iter().take_while(|ch| **ch == chars[at]).count();
    // An emoji, as any other sign that is not ASCII, does not belong to a path or a name.
    let starts_after = |ch: char| ch.is_whitespace() || "([\"':*~".contains(ch) || !(ch.is_ascii() || ch.is_alphanumeric());
    let opens = |at: usize, marks: usize| {
        (if chars[at] == '*' { marks <= 3 } else { marks == 2 })
            && (at == 0 || starts_after(chars[at - 1]))
            && chars.get(at + marks).is_some_and(|next| !next.is_whitespace() && !"./\\,)".contains(*next))
    };
    let closes = |at: usize, marks: usize| {
        let after = chars.get(at + marks);
        let extension = after == Some(&'.') && chars.get(at + marks + 1).is_some_and(|ch| ch.is_alphanumeric());
        !chars[at - 1].is_whitespace()
            && !"/\\".contains(chars[at - 1])
            && !extension
            && after.is_none_or(|ch| !ch.is_alphanumeric() && !"/_".contains(*ch))
    };
    // Where the pair opened at `at` ends, its closing marks included. One that
    // closes another opened inside is not it.
    let pair_end = |at: usize, marks: usize| {
        let mut inside = Vec::new();
        let mut next = at + marks;
        while next < chars.len() {
            if chars[next] != chars[at] {
                next += 1;
                continue;
            }
            let length = run(next);
            if closes(next, length) {
                match inside.iter().rposition(|open| *open == length) {
                    Some(open) => inside.truncate(open),
                    None if length >= marks => return Some(next + length),
                    None => {}
                }
            } else if opens(next, length) {
                inside.push(length);
            }
            next += length;
        }
        None
    };
    let mut out = String::with_capacity(chars.len());
    let mut at = 0;
    while at < chars.len() {
        if chars[at] != '*' && chars[at] != '~' {
            out.push(chars[at]);
            at += 1;
            continue;
        }
        let marks = run(at);
        let start = at + marks;
        let end = opens(at, marks).then(|| pair_end(at, marks));
        at = match end {
            Some(Some(end)) => {
                out.push_str(&without_pairs(&chars[start..end - marks], false));
                end
            }
            Some(None) if cut && marks >= 2 => start,
            _ => {
                out.extend(&chars[at..start]);
                start
            }
        };
    }
    out
}

/// What a notice says, in one line. Unlike [`quote_text`], which is there to
/// recognize a message one has at hand, this may be all that is read of it: it
/// takes out the marks it is sure of and never a word, a name or a number. The
/// server flattens the message and may cut it («…») halfway through a mark.
pub fn notice_text(body: &str) -> String {
    let cut = body.trim_end().ends_with('…');
    let (marked, kept) = without_literals(body, cut);
    let numbered = |line: &str| line.trim_start().starts_with(|ch: char| ch.is_ascii_digit());
    let marked = without_links(&marked);
    let lines: Vec<&str> = marked.lines().map(|line| if numbered(line) { line } else { without_line_marker(line) }).collect();
    let plain = without_pairs(&lines.join("\n").chars().collect::<Vec<_>>(), cut);
    let mut whole = String::with_capacity(body.len());
    for ch in plain.chars() {
        match (ch as u32).checked_sub(*LITERALS.start() as u32).and_then(|index| kept.get(index as usize)) {
            Some(literal) => whole.push_str(literal),
            None => whole.push(ch),
        }
    }
    without_entities(&whole.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// La llamada que nombra el texto (`(cac:call/<id>)`): es el resumen que cac
/// deja en el canal al colgar (`callIdInBody`).
pub fn call_id_in(body: &str) -> Option<String> {
    const OPEN: &str = "(cac:call/";
    body.match_indices(OPEN).find_map(|(at, _)| {
        let rest = &body[at + OPEN.len()..];
        let id: String = rest.chars().take(36).collect();
        let whole = id.chars().count() == 36 && id.chars().all(|ch| ch.is_ascii_hexdigit() || ch == '-') && rest[id.len()..].starts_with(')');
        whole.then_some(id)
    })
}

/// Si el texto lleva la ficha de una llamada.
pub fn mentions_a_call(body: &str) -> bool {
    call_id_in(body).is_some()
}

/// La última línea de una conversación, tal como llega.
#[derive(Debug, Clone, Copy)]
pub struct LastLine<'a> {
    pub body: &'a str,
    /// La puso cac, no una persona.
    pub system: bool,
    pub author_name: &'a str,
    /// La escribió quien mira.
    pub mine: bool,
}

/// Lo que sale debajo del nombre de un canal o un directo (`previewLine`).
///
/// En un canal va el nombre («Bea: …»), porque hablan varios; en un directo
/// no, que ya se sabe quién es. Lo propio es «Tú: …». **Una línea del sistema
/// no la firma nadie**, ni siquiera «Tú»: la columna guarda a quien la
/// provocó, y «Tú: Grabación lista» diría que lo escribiste tú. El resumen
/// de una llamada se dice con palabras en vez de enseñar su markdown.
pub fn preview_line(last: LastLine, with_author: bool, locale: Locale) -> String {
    if last.system {
        return if mentions_a_call(last.body) { text(locale, "chat:callEnded") } else { quote_text(last.body) };
    }
    let said = quote_text(last.body);
    if last.mine {
        return format!("{}: {said}", text(locale, "chat:you"));
    }
    if with_author && !last.author_name.is_empty() {
        return format!("{}: {said}", last.author_name);
    }
    said
}

/// Un instante del servidor (`2026-10-15T10:00:00Z`).
pub(crate) fn instant(iso: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(iso).ok().map(|at| at.with_timezone(&Utc))
}

/// La hora de la fila (`listTime`): la del mensaje si es de hoy, «Ayer», el
/// día de la semana si es de esta semana, y la fecha si es de antes.
///
/// Con el día **de quien mira** (`now` va en su zona), no el de Greenwich:
/// un mensaje de las 23:59 de ayer es de ayer aunque en UTC ya fuera hoy.
/// Algo que no es una fecha no dice nada.
pub fn list_time<Viewer: TimeZone>(iso: &str, now: &DateTime<Viewer>, locale: Locale) -> String {
    let Some(at) = instant(iso) else { return String::new() };
    let at = at.with_timezone(&now.timezone());
    let days = (now.date_naive() - at.date_naive()).num_days();
    if days <= 0 {
        // Dos cifras en la hora y en el minuto, como `horaCorta`.
        return match locale {
            Locale::Es => format!("{:02}:{:02}", at.hour(), at.minute()),
            Locale::En => {
                let (pm, hour) = at.hour12();
                format!("{hour:02}:{:02} {}", at.minute(), if pm { "PM" } else { "AM" })
            }
        };
    }
    if days == 1 {
        return text(locale, "chat:yesterday");
    }
    if days < 7 {
        return crate::mywork::weekday_name(locale, at.weekday().num_days_from_monday(), true);
    }
    crate::dates::short_date(locale, at.date_naive())
}

/// Si esa persona anda por aquí: dio señales hace menos de diez minutos
/// (`activo`). Sin marca, no.
/// Lo que dice el punto de presencia al pasar por encima: «activo hace 3 h», o
/// que no hay actividad (`PresenceDot.tsx`).
pub fn presence_title(last_seen_at: Option<&str>, now: DateTime<Utc>, locale: crate::Locale) -> String {
    match last_seen_at.filter(|at| instant(at).is_some()) {
        Some(at) => crate::text_with(locale, "common:presence.lastSeen", &[("when", &crate::inbox::time_ago(at, &now, locale))]),
        None => crate::text(locale, "common:presence.noActivity"),
    }
}

pub fn seen_recently(last_seen_at: Option<&str>, now: DateTime<Utc>) -> bool {
    last_seen_at.and_then(instant).is_some_and(|seen| now - seen < Duration::minutes(PRESENCE_WINDOW_MINUTES))
}

/// Si un mensaje escrito a `at` ya lo leyó quien leyó hasta `read_up_to`
/// (`wasRead`): leído es lo escrito antes de esa marca, o justo en ella.
pub fn was_read(at: Option<&str>, read_up_to: Option<&str>) -> bool {
    match (at.and_then(instant), read_up_to.and_then(instant)) {
        (Some(at), Some(read_up_to)) => at <= read_up_to,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    /// El texto de una cita: lo que dice, en una línea y sin el marcado. Los
    /// casos son los de `app/src/lib/quote.test.ts`.
    ///
    /// Roturas que atrapa: dejar el `[texto](url)` crudo; perder el texto de
    /// un enlace; dejar los `**`; no juntar las líneas; una imagen sin su
    /// nombre; comerse los guiones bajos de `snake_case_name`; dejar las
    /// vallas de un bloque de código o el lenguaje que llevan.
    #[test]
    fn a_message_is_said_in_one_clean_line() {
        assert_eq!(quote_text("**ojo**: mira [el PR](https://github.com/x/y/pull/1)\n\n- uno\n- dos"), "ojo: mira el PR uno dos");
        assert_eq!(quote_text("## Lanzamiento\n![captura.png](cacmedia://x/1)"), "Lanzamiento 🖼 captura.png");
        assert_eq!(quote_text("![](cacmedia://x/1) mira"), "🖼 mira");
        assert_eq!(quote_text("revisa DB_HOST y snake_case_name"), "revisa DB_HOST y snake_case_name");
        assert_eq!(quote_text("la columna user_id_ se queda"), "la columna user_id_ se queda");
        assert_eq!(quote_text("es *muy* importante y _urgente_."), "es muy importante y urgente.");
        assert_eq!(quote_text("```rust\nlet x = 1;\n```\ny ya"), "let x = 1; y ya");
        assert_eq!(quote_text("> cita\n1. primero\n2. segundo"), "cita primero segundo");
        assert_eq!(quote_text("issue #42 y -5 grados, a [medias](sin cerrar"), "issue #42 y -5 grados, a [medias](sin cerrar");
        assert_eq!(quote_text("~~no~~ `sí`"), "no sí");
    }

    /// Breaks it catches: code on one line taking the rest of the message along.
    #[test]
    fn a_quote_keeps_code_written_on_one_line() {
        assert_eq!(quote_text("mira ```cargo test``` que falla"), "mira cargo test que falla");
        assert_eq!(quote_text("```cargo test``` falla\ny ya"), "cargo test falla y ya");
        assert_eq!(quote_text("```\nuno\n``` y dos\ny tres"), "uno y dos y tres");
    }

    /// Breaks it catches: a notice that loses words, names or numbers of the
    /// message, or that shows its marks.
    #[test]
    fn a_notice_says_the_whole_message_without_its_marks() {
        for (body, said) in [
            ("Bea: mira ```cargo test``` que falla en la caja", "Bea: mira cargo test que falla en la caja"),
            ("Bea: ```cargo test```", "Bea: cargo test"),
            ("Bea: ```rust let x = 1; ``` y ya", "Bea: rust let x = 1; y ya"),
            ("```rust\nlet x = 1;\n```\ny ya", "let x = 1; y ya"),
            ("Bea: mira ```cargo test --workspace…", "Bea: mira cargo test --workspace…"),
            ("Bea: usa `cargo te…", "Bea: usa cargo te…"),
            ("Bea: un ` suelto", "Bea: un ` suelto"),
            ("Bea: `a**b** [x](y)` y ``con ` dentro``", "Bea: a**b** [x](y) y con ` dentro"),
            ("Bea: rm *.log y *.tmp", "Bea: rm *.log y *.tmp"),
            ("Bea: rm \\*.log y \\*.tmp en snake\\_case", "Bea: rm *.log y *.tmp en snake_case"),
            ("Bea: copia src/**/*.rs, *cola*.txt y 2 * 3 * 4", "Bea: copia src/**/*.rs, *cola*.txt y 2 * 3 * 4"),
            ("Bea: borra (*.log,*) y *a y src/*", "Bea: borra (*.log,*) y *a y src/*"),
            ("Bea: 5*3 y 2*", "Bea: 5*3 y 2*"),
            ("Bea: def __init__(self, **opts) y _id_", "Bea: def __init__(self, **opts) y _id_"),
            ("1. primero\n2. segundo", "1. primero 2. segundo"),
            ("## Hoy\n> cita\n- uno", "Hoy cita uno"),
            ("**Falta uno** de [hoy](https://x.test), *ojo*.", "Falta uno de hoy, ojo."),
            ("**a *b* c**, **a *b*** y *a **b** c* ~~no~~", "a b c, a b y a b c no"),
            ("Bea: **esto sigue y sig…", "Bea: esto sigue y sig…"),
            ("a [](https://x.test) b &lt;3", "a [](https://x.test) b <3"),
        ] {
            assert_eq!(notice_text(body), said, "{body}");
        }
    }

    /// Breakage it catches: an address that goes away with an escape inside
    /// handing its text to the next code, which moved all that came after one
    /// place and lost the last; more literals than there are places; what a
    /// private character of an icon font says.
    #[test]
    fn what_goes_away_with_an_address_moves_nothing_else() {
        for (body, said) in [
            (r"mira [guía](https://x.test/a\_b) y corre `cargo test` en `core`", "mira guía y corre cargo test en core"),
            (r"![foto](https://x.test/a\_b.png) usa \*ya\* `cargo`", "🖼 foto usa *ya* cargo"),
            ("mira [guía](https://x.test/`a`) y `core`", "mira guía y core"),
            ("\u{F0000} `a` \u{E0A0}", "\u{F0000} a \u{E0A0}"),
            // Against an emoji they are marks; inside a word or a path, not.
            ("✅**Listo** y 🎉*ya*", "✅Listo y 🎉ya"),
            ("2**3**4 y src/**/x**", "2**3**4 y src/**/x**"),
            ("```q0q`\notra\n```", "q0q` otra"),
        ] {
            assert_eq!(notice_text(body), said, "{body}");
        }
        let many = "`a` ".repeat(70_000);
        let said = notice_text(&many);
        assert_eq!(said.matches('a').count(), 70_000);
    }

    /// Rotura que atrapa: no deshacer las entidades («&lt;3» en la lista de
    /// directos), o deshacer `&amp;` primero, que convertiría «&amp;lt;» en
    /// «<» en vez de en «&lt;».
    #[test]
    fn what_the_editor_escapes_is_read_as_what_it_is() {
        assert_eq!(quote_text("&lt;3 &amp; &quot;ok&quot; &#39;ya&#39;"), "<3 & \"ok\" 'ya'");
        assert_eq!(quote_text("escribe &amp;lt; tal cual"), "escribe &lt; tal cual");
        assert_eq!(quote_text("a &#241; b & c &desconocida; d"), "a ñ b & c &desconocida; d");
    }

    fn line<'a>(body: &'a str, system: bool, author_name: &'a str, mine: bool) -> LastLine<'a> {
        LastLine { body, system, author_name, mine }
    }

    /// La línea de debajo del nombre. Los casos son los de
    /// `app/src/lib/comms-preview.test.ts`.
    ///
    /// Roturas que atrapa: firmar en un directo; no decir «Tú» en lo propio;
    /// enseñar el markdown; **«Tú:» (o el nombre de quien la provocó) delante
    /// de una línea del sistema**; el resumen de una llamada con su enlace
    /// crudo; una ficha de llamada reconocida en un texto que no la lleva.
    #[test]
    fn the_line_under_a_name_says_who_said_it_unless_nobody_did() {
        assert_eq!(preview_line(line("**ojo** con [esto](https://x.y)", false, "Bea", false), true, Locale::Es), "Bea: ojo con esto");
        assert_eq!(preview_line(line("voy", false, "Ana", true), true, Locale::Es), "Tú: voy");
        assert_eq!(preview_line(line("voy", false, "Ana", true), true, Locale::En), "You: voy");
        assert_eq!(preview_line(line("¿vienes?", false, "Bea", false), false, Locale::Es), "¿vienes?");
        assert_eq!(preview_line(line("hola", false, "", false), true, Locale::Es), "hola");

        let call = "Call ended · 3 min — [details](cac:call/0f3c1a2b-4d5e-6f70-8192-a3b4c5d6e7f8).";
        assert_eq!(preview_line(line(call, true, "Ana", false), true, Locale::Es), "Llamada terminada");
        assert_eq!(preview_line(line("La grabación está lista", true, "Ana", false), true, Locale::Es), "La grabación está lista");
        // Aunque quien mira sea quien la provocó: no la escribió.
        assert_eq!(preview_line(line("La grabación está lista", true, "Ana", true), true, Locale::Es), "La grabación está lista");
        assert!(!mentions_a_call("mira (cac:call/no-es-un-id) y (cac:task/0f3c1a2b-4d5e-6f70-8192-a3b4c5d6e7f8)"));
        assert_eq!(preview_line(line("mira (cac:call/corto)", true, "", false), true, Locale::Es), "mira (cac:call/corto)");
    }

    /// De una frase con una llamada sale su id, y sólo el de una llamada.
    ///
    /// Roturas que atrapa: devolver el id de una tarea (`cac:task/`); uno
    /// cortado o con letras que no son de un id; el primer paréntesis en
    /// vez del que es una llamada.
    #[test]
    fn the_call_in_a_sentence_is_found_by_its_id() {
        let id = "0f3c1a2b-4d5e-6f70-8192-a3b4c5d6e7f8";
        assert_eq!(call_id_in(&format!("Call ended — [details](cac:call/{id}).")).as_deref(), Some(id));
        assert_eq!(call_id_in(&format!("(cac:call/corto) y (cac:call/{id})")).as_deref(), Some(id));
        assert_eq!(call_id_in(&format!("(cac:task/{id})")), None);
        assert_eq!(call_id_in(&format!("(cac:call/{id}x")), None);
        assert_eq!(call_id_in("(cac:call/zzzzzzzz-4d5e-6f70-8192-a3b4c5d6e7f8)"), None);
    }

    /// La hora de la fila, con el día de quien mira.
    ///
    /// Roturas que atrapa: contar los días en UTC (a un lado y a otro de
    /// Greenwich: un mensaje de ayer a las 23:59 saldría con su hora, o uno
    /// de hoy como «Ayer»); «Ayer» para lo de hace dos días; el día de la
    /// semana para lo de hace siete; la hora en el formato del otro idioma;
    /// algo escrito donde no hay fecha.
    #[test]
    fn the_time_of_a_row_is_counted_in_the_viewers_day() {
        // Las 10:00 de un jueves, 15 de octubre, para quien mira.
        for hours in [-6, 0, 13] {
            let zone = FixedOffset::east_opt(hours * 3600).unwrap();
            let now = zone.with_ymd_and_hms(2026, 10, 15, 10, 0, 0).unwrap();
            let at = |day: u32, hour: u32, minute: u32| zone.with_ymd_and_hms(2026, 10, day, hour, minute, 0).unwrap().with_timezone(&Utc).to_rfc3339();

            assert_eq!(list_time(&at(15, 0, 5), &now, Locale::Es), "00:05", "UTC{hours:+}");
            assert_eq!(list_time(&at(15, 21, 7), &now, Locale::En), "09:07 PM", "UTC{hours:+}");
            assert_eq!(list_time(&at(15, 0, 5), &now, Locale::En), "12:05 AM", "UTC{hours:+}");
            assert_eq!(list_time(&at(14, 23, 59), &now, Locale::Es), "Ayer", "UTC{hours:+}");
            assert_eq!(list_time(&at(14, 0, 1), &now, Locale::En), "Yesterday", "UTC{hours:+}");
            assert_eq!(list_time(&at(13, 12, 0), &now, Locale::Es), "mar", "UTC{hours:+}");
            assert_eq!(list_time(&at(12, 9, 0), &now, Locale::En), "Mon", "UTC{hours:+}");
            assert_eq!(list_time(&at(9, 9, 0), &now, Locale::Es), "vie", "UTC{hours:+}");
            assert_eq!(list_time(&at(8, 9, 0), &now, Locale::Es), "8/10/26", "UTC{hours:+}");
            assert_eq!(list_time(&at(1, 9, 0), &now, Locale::En), "10/1/26", "UTC{hours:+}");
            assert_eq!(list_time("no es fecha", &now, Locale::En), "");
        }
    }

    /// Roturas que atrapa: dar por leído lo escrito después de la marca del
    /// otro (la comparación al revés); leído sin marca; «anda por aquí» para
    /// quien se fue hace un cuarto de hora, o para quien nunca entró.
    #[test]
    fn read_is_what_was_written_before_the_others_mark_and_present_is_ten_minutes() {
        assert!(was_read(Some("2026-10-15T10:00:00Z"), Some("2026-10-15T10:00:05Z")));
        assert!(was_read(Some("2026-10-15T10:00:05Z"), Some("2026-10-15T10:00:05Z")));
        assert!(!was_read(Some("2026-10-15T10:00:10Z"), Some("2026-10-15T10:00:05Z")));
        assert!(!was_read(Some("2026-10-15T10:00:00Z"), None));
        assert!(!was_read(None, Some("2026-10-15T10:00:05Z")));

        let now = Utc.with_ymd_and_hms(2026, 10, 15, 10, 0, 0).unwrap();
        assert!(seen_recently(Some("2026-10-15T09:51:00Z"), now));
        assert!(!seen_recently(Some("2026-10-15T09:50:00Z"), now));
        assert!(!seen_recently(Some("2026-10-15T09:45:00Z"), now));
        assert!(!seen_recently(None, now));
        assert!(!seen_recently(Some("nunca"), now));
    }
}

#[cfg(test)]
mod presence_title_tests {
    use super::*;

    /// El punto dice cuánto hace, y sin marca dice que no hay actividad.
    ///
    /// Roturas que atrapa: cambiar el hueco `{{when}}` por texto cosido, o
    /// dar «activo hace nunca» a quien no tiene marca.
    #[test]
    fn the_dot_says_how_long_ago_and_nothing_without_a_mark() {
        let now = DateTime::parse_from_rfc3339("2026-12-07T12:00:00Z").unwrap().with_timezone(&Utc);
        let three_hours = presence_title(Some("2026-12-07T09:00:00Z"), now, crate::Locale::Es);
        assert_eq!(three_hours, "activo hace 3 horas");
        let none = presence_title(None, now, crate::Locale::Es);
        assert_eq!(none, "sin actividad reciente");
        assert_eq!(presence_title(Some("not a date"), now, crate::Locale::Es), none);
    }
}
