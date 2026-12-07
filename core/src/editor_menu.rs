//! Los tres menús que se abren escribiendo dentro del editor: `[[` enlaza una
//! página, `#` cita una tarjeta y `/` inserta un bloque.
//!
//! Vienen de `app/src/components/markdown/page-menu.ts`, `card-menu.ts` y
//! `slash-menu.ts` (tiptap). Aquí el texto es el markdown tal cual, así que
//! lo que decide la web con el árbol del documento se decide con el texto y
//! el cursor: cuándo se abre cada uno, qué ofrece y qué le deja escrito al
//! elegir. Lo que se guarda es lo mismo que guarda la web: un enlace de
//! markdown corriente (`[Nereus](/tasks?doc=…&page=…)`), no una sintaxis
//! propia.
//!
//! Dos diferencias con la web, a propósito: `[[` y `#` se buscan con la
//! búsqueda del servidor (la web usa el tablero abierto para `#`, que la
//! nativa no tiene), y como el hallazgo de una tarea no trae su número, la
//! cita lleva el título y no `#número título`.
//!
//! **Las posiciones son bytes de UTF-8**, como en `compose.rs`.

use crate::search::SearchResults;
use crate::task::{compose, ComposeAction, ComposeEdit};

/// Cuántas filas ofrece cada menú, como la web.
pub const MENU_LIMIT: usize = 20;

/// Un título más largo que esto no es una búsqueda sino un párrafo.
const MAX_QUERY_CHARS: usize = 80;

/// Qué menús admite una caja. En un chat no se ofrecen bloques.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MenuKinds {
    pub slash: bool,
    pub page: bool,
    pub card: bool,
}

impl MenuKinds {
    pub const ALL: MenuKinds = MenuKinds { slash: true, page: true, card: true };
    pub const LINKS: MenuKinds = MenuKinds { slash: false, page: true, card: true };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuKind {
    Page,
    Card,
    Slash,
}

/// El menú que se está escribiendo: de dónde a dónde va lo que se cambia al
/// elegir (el disparador y lo buscado) y qué se busca.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuTrigger {
    pub kind: MenuKind,
    pub start: usize,
    pub end: usize,
    pub query: String,
}

fn floor(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Dentro de un bloque de código no se abre nada: ahí se escribe código.
fn in_fence(text: &str, at: usize) -> bool {
    text[..at].lines().filter(|line| line.trim_start().starts_with("```")).count() % 2 == 1
}

fn trigger_page(line: &str, base: usize, cursor: usize) -> Option<MenuTrigger> {
    let open = line.rfind("[[")?;
    let query = &line[open + 2..];
    // Los títulos llevan espacios («[[Owner View»), pero un `]` cierra.
    if query.contains(']') || query.chars().count() > MAX_QUERY_CHARS {
        return None;
    }
    Some(MenuTrigger { kind: MenuKind::Page, start: base + open, end: cursor, query: query.to_string() })
}

fn trigger_card(line: &str, base: usize, cursor: usize) -> Option<MenuTrigger> {
    let open = line.rfind('#')?;
    let query = &line[open + 1..];
    // Al principio de línea `#` es un encabezado, y quitárselo rompe el
    // atajo que todo el mundo sabe. Una cita se escribe a media frase.
    let before = line[..open].chars().next_back()?;
    if !before.is_whitespace() || query.contains(char::is_whitespace) || query.chars().count() > MAX_QUERY_CHARS {
        return None;
    }
    Some(MenuTrigger { kind: MenuKind::Card, start: base + open, end: cursor, query: query.to_string() })
}

fn trigger_slash(line: &str, base: usize, cursor: usize) -> Option<MenuTrigger> {
    let open = line.rfind('/')?;
    let query = &line[open + 1..];
    // Una ruta (`/usr/bin`) no es un comando: sólo tras un espacio o al
    // principio, y sin otra barra dentro.
    let after_space = line[..open].chars().next_back().is_none_or(char::is_whitespace);
    if !after_space || query.contains(char::is_whitespace) || query.contains('/') || query.chars().count() > MAX_QUERY_CHARS {
        return None;
    }
    Some(MenuTrigger { kind: MenuKind::Slash, start: base + open, end: cursor, query: query.to_string() })
}

/// El menú que se abre con lo escrito hasta el cursor, si alguno. Si cuadran
/// dos (`[[a #b`), gana el que empezó después, que es el que se está
/// escribiendo.
pub fn menu_trigger(text: &str, cursor: usize, kinds: MenuKinds) -> Option<MenuTrigger> {
    let cursor = floor(text, cursor);
    if in_fence(text, cursor) {
        return None;
    }
    let base = text[..cursor].rfind('\n').map_or(0, |newline| newline + 1);
    let line = &text[base..cursor];
    [
        kinds.page.then(|| trigger_page(line, base, cursor)).flatten(),
        kinds.card.then(|| trigger_card(line, base, cursor)).flatten(),
        kinds.slash.then(|| trigger_slash(line, base, cursor)).flatten(),
    ]
    .into_iter()
    .flatten()
    .max_by_key(|trigger| trigger.start)
}

// ---- Bloques (`/`) ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlashCommand {
    Page,
    Heading1,
    Heading2,
    Heading3,
    Bullets,
    Numbers,
    Checklist,
    Quote,
    CodeBlock,
    Diagram,
    Table,
    Collapsible,
}

struct Entry {
    command: SlashCommand,
    title: &'static str,
    hint: &'static str,
    keywords: &'static [&'static str],
}

/// En el orden de `COMMANDS` en `slash-menu.ts`. «Page» sólo se ofrece donde
/// hay de qué colgar una subpágina (las notas).
const COMMANDS: [Entry; 12] = [
    Entry { command: SlashCommand::Page, title: "common:editor.slash.page", hint: "/notes", keywords: &["page", "pagina", "subpage", "subpagina"] },
    Entry { command: SlashCommand::Heading1, title: "common:editor.slash.heading1", hint: "#", keywords: &["title", "h1"] },
    Entry { command: SlashCommand::Heading2, title: "common:editor.slash.heading2", hint: "##", keywords: &["h2"] },
    Entry { command: SlashCommand::Heading3, title: "common:editor.slash.heading3", hint: "###", keywords: &["h3"] },
    Entry { command: SlashCommand::Bullets, title: "common:editor.bulletList", hint: "-", keywords: &["ul", "unordered"] },
    Entry { command: SlashCommand::Numbers, title: "common:editor.numberedList", hint: "1.", keywords: &["ol", "ordered"] },
    Entry { command: SlashCommand::Checklist, title: "common:editor.checklist", hint: "- [ ]", keywords: &["todo", "task"] },
    Entry { command: SlashCommand::Quote, title: "common:editor.quote", hint: ">", keywords: &["blockquote", "cite"] },
    Entry { command: SlashCommand::CodeBlock, title: "common:editor.slash.codeBlock", hint: "```", keywords: &["fence", "snippet"] },
    Entry { command: SlashCommand::Diagram, title: "common:editor.slash.diagram", hint: "```mermaid", keywords: &["mermaid", "diagrama", "flowchart", "chart", "graph"] },
    Entry { command: SlashCommand::Table, title: "common:editor.table", hint: "3×3", keywords: &["grid", "rows", "columns"] },
    Entry { command: SlashCommand::Collapsible, title: "common:editor.collapsible", hint: "<details>", keywords: &["toggle", "fold", "expand", "accordion"] },
];

/// Sin acentos ni mayúsculas: «diagrama» encuentra «Diagrama».
fn plain(text: &str) -> String {
    text.chars()
        .map(|letter| match letter {
            'á' | 'à' | 'ä' | 'â' | 'Á' => 'a',
            'é' | 'è' | 'ë' | 'ê' | 'É' => 'e',
            'í' | 'ì' | 'ï' | 'î' | 'Í' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'Ó' => 'o',
            'ú' | 'ù' | 'ü' | 'û' | 'Ú' => 'u',
            'ñ' | 'Ñ' => 'n',
            other => other,
        })
        .collect::<String>()
        .to_lowercase()
}

/// Un comando que ofrecer: su nombre (clave del catálogo, que lo pone en el
/// idioma de quien lee) y la marca de markdown que deja.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlashRow {
    pub command: SlashCommand,
    pub title_key: &'static str,
    pub hint: &'static str,
}

/// Los comandos que casan con lo escrito. El nombre se compara en el idioma
/// de quien lee (`title_of`), y las palabras clave empiezan por lo escrito.
pub fn slash_rows(query: &str, subpage: bool, title_of: impl Fn(&str) -> String) -> Vec<SlashRow> {
    let query = plain(query.trim());
    COMMANDS
        .iter()
        .filter(|entry| subpage || entry.command != SlashCommand::Page)
        .filter(|entry| query.is_empty() || plain(&title_of(entry.title)).contains(&query) || entry.keywords.iter().any(|word| word.starts_with(&query)))
        .map(|entry| SlashRow { command: entry.command, title_key: entry.title, hint: entry.hint })
        .collect()
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |newline| newline + 1)
}

fn edit(text: String, at: usize) -> ComposeEdit {
    ComposeEdit { text, start: at as u32, end: at as u32 }
}

/// Un encabezado de ese nivel en la línea del cursor: cambia el que hubiera
/// (no se apilan), y si ya era de ese nivel, lo quita, como el de tiptap.
fn heading(text: &str, cursor: usize, level: usize) -> ComposeEdit {
    let from = line_start(text, cursor);
    let rest = &text[from..];
    let hashes = rest.bytes().take_while(|byte| *byte == b'#').count();
    let marked = (1..=6).contains(&hashes) && rest[hashes..].starts_with(' ');
    let (old, content_at) = if marked { (hashes, from + hashes + 1) } else { (0, from) };
    let mark = if old == level { String::new() } else { format!("{} ", "#".repeat(level)) };
    let out = format!("{}{mark}{}", &text[..from], &text[content_at..]);
    edit(out, cursor - (content_at - from) + mark.len())
}

/// Un bloque entero en su propia línea, con el cursor donde se escribe.
fn block(text: &str, cursor: usize, body: &str, caret: usize) -> ComposeEdit {
    let from = line_start(text, cursor);
    let blank_line = text[from..cursor].trim().is_empty();
    let lead = if blank_line { "" } else { "\n" };
    let out = format!("{}{lead}{body}{}", &text[..cursor], &text[cursor..]);
    edit(out, cursor + lead.len() + caret)
}

/// Lo que deja un comando: se quita `/lo escrito` y se aplica el bloque. Las
/// listas, la cita y la tabla son las del botón de la barra (`compose`).
pub fn slash_apply(text: &str, trigger: &MenuTrigger, command: SlashCommand) -> ComposeEdit {
    let end = floor(text, trigger.end).max(trigger.start);
    let cleared = format!("{}{}", &text[..trigger.start], &text[end..]);
    let cursor = trigger.start;
    let bar = |action| compose(&cleared, cursor, cursor, action);
    match command {
        // La subpágina nace después (hay que crearla en el servidor): aquí
        // sólo se quita lo tecleado; el enlace entra con `own_paragraph`.
        SlashCommand::Page => edit(cleared, cursor),
        SlashCommand::Heading1 => heading(&cleared, cursor, 1),
        SlashCommand::Heading2 => heading(&cleared, cursor, 2),
        SlashCommand::Heading3 => heading(&cleared, cursor, 3),
        SlashCommand::Bullets => bar(ComposeAction::BulletList),
        SlashCommand::Numbers => bar(ComposeAction::OrderedList),
        SlashCommand::Checklist => bar(ComposeAction::TaskList),
        SlashCommand::Quote => bar(ComposeAction::Quote),
        SlashCommand::Table => bar(ComposeAction::Table),
        SlashCommand::CodeBlock => block(&cleared, cursor, "```\n\n```\n", 4),
        SlashCommand::Diagram => block(&cleared, cursor, "```mermaid\nflowchart TD\n  A --> B\n```\n", 11),
        // Con la forma que guarda la web (`details.ts`): las líneas en blanco
        // son lo que hace que el cuerpo se lea como markdown.
        SlashCommand::Collapsible => block(&cleared, cursor, "<details>\n<summary></summary>\n\n\n\n</details>\n", 19),
    }
}

// ---- Subpágina (`/page`) ----

/// El enlace a una nota recién creada, tal como lo deja la web
/// (`/notes/<id>`).
pub fn subpage_link(id: &str, title: &str) -> MenuLink {
    MenuLink { title: title.to_string(), place: String::new(), href: format!("/notes/{id}") }
}

/// Pone el enlace **solo en su párrafo**, que es lo que se pinta como bloque
/// de página: si la línea de `at` está vacía, la ocupa; si tiene texto, va en
/// una propia debajo. `at` se mira de nuevo al llegar la respuesta, porque el
/// texto pudo cambiar mientras se creaba la página.
pub fn own_paragraph(text: &str, at: usize, link: &MenuLink) -> ComposeEdit {
    let at = floor(text, at);
    let from = line_start(text, at);
    let to = text[at..].find('\n').map_or(text.len(), |newline| at + newline);
    let blank = text[from..to].trim().is_empty();
    let (head_end, tail_start) = if blank { (from, to) } else { (to, to) };
    let (head, tail) = (&text[..head_end], &text[tail_start..]);
    let mut put = link_markdown(link).trim_end().to_string();
    // Un párrafo aparte necesita una línea en blanco antes y después.
    let before = if head.is_empty() || head.ends_with("\n\n") { "" } else if head.ends_with('\n') { "\n" } else { "\n\n" };
    let after = if tail.trim().is_empty() || tail.starts_with("\n\n") { "" } else if tail.starts_with('\n') { "\n" } else { "\n\n" };
    put = format!("{before}{put}{after}");
    let out = format!("{head}{put}{tail}");
    edit(out, head.len() + put.len())
}

// ---- Enlaces (`[[` y `#`) ----

/// Algo que enlazar: lo que se enseña y a dónde lleva.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuLink {
    pub title: String,
    /// Dónde vive, para distinguir dos «Arquitectura» de dos nodos.
    pub place: String,
    pub href: String,
}

/// Las páginas de documentación de una búsqueda y después las notas, como las
/// ofrece `[[`: el título de una portada va con el nombre de su pestaña.
pub fn page_links(results: &SearchResults, tab_name: impl Fn(&str) -> Option<String>) -> Vec<MenuLink> {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for hit in results.docs.iter().chain(&results.notes) {
        if hit.link.is_empty() || seen.contains(&hit.link) {
            continue;
        }
        seen.push(hit.link.clone());
        let tab = hit.tab.as_deref().and_then(&tab_name);
        let (title, place) = match tab {
            Some(tab) => (format!("{} · {tab}", hit.title), String::new()),
            None => (hit.title.clone(), hit.place.clone().unwrap_or_default()),
        };
        out.push(MenuLink { title, place, href: hit.link.clone() });
        if out.len() == MENU_LIMIT {
            break;
        }
    }
    out
}

/// Las tareas de una búsqueda, como las ofrece `#`.
pub fn card_links(results: &SearchResults) -> Vec<MenuLink> {
    results
        .tasks
        .iter()
        .filter(|hit| !hit.link.is_empty())
        .take(MENU_LIMIT)
        .map(|hit| MenuLink { title: hit.title.clone(), place: hit.place.clone().unwrap_or_default(), href: hit.link.clone() })
        .collect()
}

/// El texto de un enlace de markdown, sin lo que lo partiría.
fn escaped(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    for letter in title.chars() {
        match letter {
            '[' | ']' | '\\' => {
                out.push('\\');
                out.push(letter);
            }
            '\n' | '\r' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

/// Lo que se escribe al elegir: el enlace y un espacio detrás.
pub fn link_markdown(link: &MenuLink) -> String {
    format!("[{}]({}) ", escaped(&link.title), link.href)
}

/// Cambia lo que se escribía (`[[ner`, `#12`) por el enlace y un espacio
/// detrás para seguir escribiendo. Es un enlace de markdown corriente.
pub fn link_apply(text: &str, trigger: &MenuTrigger, link: &MenuLink) -> ComposeEdit {
    let end = floor(text, trigger.end).max(trigger.start);
    let put = link_markdown(link);
    let out = format!("{}{put}{}", &text[..trigger.start], &text[end..]);
    edit(out, trigger.start + put.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::SearchHit;

    fn at_end(text: &str, kinds: MenuKinds) -> Option<MenuTrigger> {
        menu_trigger(text, text.len(), kinds)
    }

    fn titles(key: &str) -> String {
        match key {
            "common:editor.slash.diagram" => "Diagrama (Mermaid)".into(),
            "common:editor.table" => "Tabla".into(),
            other => other.into(),
        }
    }

    #[test]
    fn double_brackets_open_the_page_menu_and_keep_spaces() {
        let found = at_end("mira [[Owner Vi", MenuKinds::ALL).unwrap();
        assert_eq!((found.kind, found.start, found.query.as_str()), (MenuKind::Page, 5, "Owner Vi"));
        assert!(at_end("mira [[Owner]] y", MenuKinds::ALL).is_none());
        assert!(at_end("mira [x", MenuKinds::ALL).is_none());
    }

    #[test]
    fn a_hash_cites_a_card_only_in_mid_sentence() {
        let found = at_end("ver #pag", MenuKinds::ALL).unwrap();
        assert_eq!((found.kind, found.start, found.query.as_str()), (MenuKind::Card, 4, "pag"));
        // Al principio de la línea es un encabezado.
        assert!(at_end("# titulo", MenuKinds::ALL).is_none());
        assert!(at_end("## titulo", MenuKinds::ALL).is_none());
        // Un espacio cierra la cita.
        assert!(at_end("ver #pag sigue", MenuKinds::ALL).is_none());
        // En la línea de abajo sí es el principio de línea otra vez.
        assert!(at_end("hola\n#x", MenuKinds::ALL).is_none());
    }

    #[test]
    fn a_slash_opens_blocks_but_not_paths() {
        let found = at_end("/tab", MenuKinds::ALL).unwrap();
        assert_eq!((found.kind, found.start, found.query.as_str()), (MenuKind::Slash, 0, "tab"));
        assert!(at_end("texto /ta", MenuKinds::ALL).is_some());
        assert!(at_end("abre /usr/bin", MenuKinds::ALL).is_none());
        assert!(at_end("https://x.dev", MenuKinds::ALL).is_none());
        assert!(at_end("a/b", MenuKinds::ALL).is_none());
    }

    #[test]
    fn a_box_only_opens_the_menus_it_has() {
        assert!(at_end("/tab", MenuKinds::LINKS).is_none());
        assert!(at_end("[[x", MenuKinds { slash: true, page: false, card: false }).is_none());
        assert!(at_end("a #x", MenuKinds { slash: true, page: true, card: false }).is_none());
    }

    #[test]
    fn nothing_opens_inside_a_code_block() {
        assert!(at_end("```\nuna /ruta [[x", MenuKinds::ALL).is_none());
        assert!(at_end("```\ncodigo\n```\nahora /ta", MenuKinds::ALL).is_some());
    }

    #[test]
    fn the_one_written_last_wins() {
        let found = at_end("[[uno #dos", MenuKinds::ALL).unwrap();
        assert_eq!((found.kind, found.query.as_str()), (MenuKind::Card, "dos"));
    }

    #[test]
    fn the_cursor_decides_not_the_end_of_the_text() {
        let text = "[[ab y despues";
        let found = menu_trigger(text, 4, MenuKinds::ALL).unwrap();
        assert_eq!((found.query.as_str(), found.end), ("ab", 4));
        // En mitad de una letra se lleva al principio de ella.
        assert!(menu_trigger("ñ #a", 2, MenuKinds::ALL).is_none());
    }

    #[test]
    fn slash_rows_match_the_title_in_the_reader_language_and_the_keywords() {
        let all = slash_rows("", false, titles);
        assert_eq!(all.len(), 11);
        assert!(all.iter().all(|row| row.command != SlashCommand::Page));
        assert_eq!(slash_rows("", true, titles)[0].command, SlashCommand::Page);
        assert_eq!(slash_rows("subpag", true, titles)[0].command, SlashCommand::Page);
        assert!(slash_rows("subpag", false, titles).is_empty());
        assert_eq!(all[0].command, SlashCommand::Heading1);
        let rows = slash_rows("diagr", false, titles);
        assert_eq!(rows.iter().map(|row| row.command).collect::<Vec<_>>(), [SlashCommand::Diagram]);
        // Una palabra clave y sin acentos.
        assert_eq!(slash_rows("mermaid", false, titles)[0].command, SlashCommand::Diagram);
        assert_eq!(slash_rows("TABLA", false, titles)[0].command, SlashCommand::Table);
        assert!(slash_rows("zzz", false, titles).is_empty());
    }

    fn slash(text: &str, command: SlashCommand) -> (String, usize) {
        let trigger = at_end(text, MenuKinds::ALL).unwrap();
        let done = slash_apply(text, &trigger, command);
        (done.text, done.start as usize)
    }

    #[test]
    fn a_heading_replaces_the_command_and_changes_the_level() {
        assert_eq!(slash("/h2", SlashCommand::Heading2), ("## ".to_string(), 3));
        assert_eq!(slash("antes\n/h1", SlashCommand::Heading1), ("antes\n# ".to_string(), 8));
        // Cambia el nivel que había en la línea, sin apilar.
        let (text, caret) = slash("## Titulo /h3", SlashCommand::Heading3);
        assert_eq!(text, "### Titulo ");
        assert_eq!(caret, text.len());
        // El mismo nivel lo quita.
        assert_eq!(slash("## T /h2", SlashCommand::Heading2).0, "T ");
    }

    #[test]
    fn lists_quote_and_table_are_the_toolbar_ones() {
        assert_eq!(slash("/ul", SlashCommand::Bullets).0, "- ");
        assert_eq!(slash("/ol", SlashCommand::Numbers).0, "1. ");
        assert_eq!(slash("/todo", SlashCommand::Checklist).0, "- [ ] ");
        assert_eq!(slash("/cite", SlashCommand::Quote).0, "> ");
        let (table, _) = slash("/grid", SlashCommand::Table);
        assert!(table.contains("| --- |") || table.contains("---"), "{table:?}");
    }

    #[test]
    fn code_diagram_and_collapsible_leave_the_cursor_where_you_type() {
        let (text, caret) = slash("/fence", SlashCommand::CodeBlock);
        assert_eq!(text, "```\n\n```\n");
        assert_eq!(&text[..caret], "```\n");
        let (text, caret) = slash("/mermaid", SlashCommand::Diagram);
        assert!(text.starts_with("```mermaid\nflowchart TD\n  A --> B\n```"));
        assert_eq!(&text[..caret], "```mermaid\n");
        let (text, caret) = slash("/fold", SlashCommand::Collapsible);
        assert_eq!(&text[..caret], "<details>\n<summary>");
        assert!(text.ends_with("</details>\n"));
        // Tras texto, el bloque va en su línea.
        assert_eq!(slash("hola /fence", SlashCommand::CodeBlock).0, "hola \n```\n\n```\n");
    }

    #[test]
    fn what_is_after_the_cursor_is_kept() {
        let text = "/ul y sigue";
        let trigger = menu_trigger(text, 3, MenuKinds::ALL).unwrap();
        let done = slash_apply(text, &trigger, SlashCommand::Bullets);
        assert_eq!(done.text, " - y sigue");
    }

    fn hit(title: &str, link: &str) -> SearchHit {
        SearchHit { title: title.into(), link: link.into(), ..SearchHit::default() }
    }

    #[test]
    fn a_link_replaces_what_was_typed_and_leaves_a_space() {
        let text = "ver [[ner y mas";
        let trigger = menu_trigger(text, 9, MenuKinds::ALL).unwrap();
        let link = MenuLink { title: "Nereus".into(), place: String::new(), href: "/tasks?doc=list:n1&page=p1".into() };
        let done = link_apply(text, &trigger, &link);
        assert_eq!(done.text, "ver [Nereus](/tasks?doc=list:n1&page=p1)  y mas");
        assert_eq!(&done.text[..done.start as usize], "ver [Nereus](/tasks?doc=list:n1&page=p1) ");
    }

    #[test]
    fn a_title_with_brackets_does_not_break_the_link() {
        let trigger = at_end("#x", MenuKinds::LINKS);
        assert!(trigger.is_none(), "al principio es un encabezado");
        let trigger = at_end("a #x", MenuKinds::LINKS).unwrap();
        let link = MenuLink { title: "Plan [v2]\nfinal".into(), place: String::new(), href: "/tasks?task=1".into() };
        assert_eq!(link_apply("a #x", &trigger, &link).text, "a [Plan \\[v2\\] final](/tasks?task=1) ");
    }

    #[test]
    fn pages_come_from_the_docs_group_with_their_tab_and_without_repeats() {
        let overview = SearchHit { tab: Some("overview".into()), ..hit("Proyecto", "/tasks?doc=list:n1&tab=overview") };
        let page = SearchHit { place: Some("Nodo › Madre".into()), ..hit("Arquitectura", "/tasks?doc=list:n1&page=p1") };
        let results = SearchResults { docs: vec![overview, page.clone(), page, hit("", "")], tasks: vec![hit("T", "/tasks?task=1")], ..SearchResults::default() };
        let links = page_links(&results, |tab| (tab == "overview").then(|| "Resumen".to_string()));
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].title, "Proyecto · Resumen");
        assert_eq!((links[1].title.as_str(), links[1].place.as_str()), ("Arquitectura", "Nodo › Madre"));
    }

    /// `[[` también ofrece notas, detrás de las páginas de documentación.
    ///
    /// Roturas que atrapa: no recorrer `notes`; ponerlas antes que los docs.
    #[test]
    fn notes_follow_the_doc_pages_in_the_link_menu() {
        let results = SearchResults { docs: vec![hit("Doc", "/tasks?doc=list:n1&page=p1")], notes: vec![hit("Mi nota", "/notes/n9")], ..SearchResults::default() };
        let links = page_links(&results, |_| None);
        assert_eq!(links.iter().map(|link| (link.title.as_str(), link.href.as_str())).collect::<Vec<_>>(), [("Doc", "/tasks?doc=list:n1&page=p1"), ("Mi nota", "/notes/n9")]);
    }

    #[test]
    fn cards_come_from_the_tasks_group_and_stop_at_the_limit() {
        let tasks: Vec<SearchHit> = (0..30).map(|n| hit(&format!("T{n}"), &format!("/tasks?task={n}"))).collect();
        let results = SearchResults { tasks, docs: vec![hit("D", "/tasks?doc=list:n")], ..SearchResults::default() };
        let cards = card_links(&results);
        assert_eq!(cards.len(), MENU_LIMIT);
        assert_eq!(cards[0].href, "/tasks?task=0");
    }
    #[test]
    fn the_page_command_only_clears_what_was_typed() {
        let text = "hola\n/pag";
        let trigger = at_end(text, MenuKinds::ALL).unwrap();
        let done = slash_apply(text, &trigger, SlashCommand::Page);
        assert_eq!((done.text.as_str(), done.start), ("hola\n", 5));
    }

    #[test]
    fn a_subpage_link_takes_a_blank_line_or_goes_on_its_own_below() {
        let link = subpage_link("n1", "Sin título");
        // En una línea vacía la ocupa.
        let done = own_paragraph("Intro\n\n\n", 7, &link);
        assert_eq!(done.text, "Intro\n\n[Sin título](/notes/n1)\n");
        // Con texto, va debajo y en su párrafo.
        let done = own_paragraph("Intro\nmás", 2, &link);
        assert_eq!(done.text, "Intro\n\n[Sin título](/notes/n1)\n\nmás");
        // Al final del texto no deja líneas de más.
        let done = own_paragraph("Intro", 5, &link);
        assert_eq!(done.text, "Intro\n\n[Sin título](/notes/n1)");
        assert_eq!(done.start as usize, done.text.len());
        // Un texto que cambió: el índice se acota y no revienta.
        let done = own_paragraph("a", 99, &link);
        assert_eq!(done.text, "a\n\n[Sin título](/notes/n1)");
    }
}
