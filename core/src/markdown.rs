//! El markdown de cac ya partido en bloques, para quien pinta con sus propios
//! componentes (Compose, SwiftUI) y no tiene un pintor de markdown.
//!
//! Se lee como en la web (`MarkdownEditor.tsx`: `breaks` y `linkify`): un
//! salto de línea es un salto de línea y una dirección suelta es un enlace.
//!
//! La lista es plana a propósito: lo anidado (listas y citas) va como
//! profundidad en cada bloque, que se pinta igual y cruza UniFFI sin tipos
//! recursivos.

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::prose::prose_for_painting;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum MarkdownKind {
    #[default]
    Paragraph,
    Heading,
    Code,
    Table,
    Image,
    Rule,
}

/// Un trozo de texto con un mismo estilo.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct MarkdownSpan {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    /// A dónde lleva; una mención es `cac:user/<uuid>`.
    pub link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct MarkdownCell {
    pub spans: Vec<MarkdownSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct MarkdownRow {
    pub cells: Vec<MarkdownCell>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct MarkdownBlock {
    pub kind: MarkdownKind,
    /// Del título, de 1 a 6; 0 en lo demás. Un `###` llega como 6 y en
    /// mayúsculas: es la etiqueta de sección de `prose.rs`.
    pub level: u8,
    /// Cuántas citas lo envuelven.
    pub quote: u8,
    /// Cuántas listas lo envuelven; 0 fuera de una.
    pub depth: u8,
    /// «•» o «3.», sólo en el primer bloque de cada elemento de una lista.
    pub marker: Option<String>,
    /// En un elemento de checklist, si está marcado.
    pub checked: Option<bool>,
    pub spans: Vec<MarkdownSpan>,
    /// El texto de un bloque de código.
    pub code: String,
    /// El lenguaje que dice su valla; vacío si no lo dice.
    pub language: String,
    /// La primera fila es la de cabecera.
    pub rows: Vec<MarkdownRow>,
    /// La dirección de una imagen.
    pub url: String,
    /// Su texto alternativo.
    pub alt: String,
}

#[derive(Default)]
struct Builder {
    blocks: Vec<MarkdownBlock>,
    spans: Vec<MarkdownSpan>,
    /// Bloque de texto en curso: lo que se volcará al cerrar.
    heading: u8,
    quote: u8,
    /// Una entrada por lista abierta: el número que toca, o `None` sin orden.
    lists: Vec<Option<u64>>,
    marker: Option<String>,
    checked: Option<bool>,
    bold: u8,
    italic: u8,
    strike: u8,
    link: Vec<String>,
    code: Option<(String, String)>,
    image: Option<(String, String)>,
    rows: Vec<MarkdownRow>,
    cells: Vec<MarkdownCell>,
    in_table: bool,
}

impl Builder {
    fn block(&mut self, kind: MarkdownKind) -> MarkdownBlock {
        MarkdownBlock {
            kind,
            quote: self.quote,
            depth: self.lists.len().min(u8::MAX as usize) as u8,
            marker: self.marker.take(),
            checked: self.checked.take(),
            ..MarkdownBlock::default()
        }
    }

    /// Cierra el párrafo o título que se estuviera juntando.
    fn flush(&mut self) {
        let mut spans = std::mem::take(&mut self.spans);
        let level = std::mem::take(&mut self.heading);
        // Los saltos de los bordes no se ven: quedan al partir por una imagen.
        while spans.first().is_some_and(|span| span.text.trim().is_empty()) {
            spans.remove(0);
        }
        while spans.last().is_some_and(|span| span.text.trim().is_empty()) {
            spans.pop();
        }
        if spans.is_empty() {
            return;
        }
        let kind = if level > 0 { MarkdownKind::Heading } else { MarkdownKind::Paragraph };
        let block = MarkdownBlock { level, spans, ..self.block(kind) };
        self.blocks.push(block);
    }

    fn push(&mut self, text: &str, code: bool) {
        if text.is_empty() {
            return;
        }
        let span = MarkdownSpan {
            text: text.to_string(),
            bold: self.bold > 0,
            italic: self.italic > 0,
            strike: self.strike > 0,
            code,
            link: self.link.last().cloned(),
        };
        // pulldown-cmark parte el texto en trozos sin que cambie el estilo, y
        // una dirección suelta puede caer entre dos.
        match self.spans.last_mut() {
            Some(last) if same_style(last, &span) => last.text.push_str(&span.text),
            _ => self.spans.push(span),
        }
    }

    fn text(&mut self, text: &str) {
        if let Some((_, code)) = self.code.as_mut() {
            code.push_str(text);
        } else if let Some((_, alt)) = self.image.as_mut() {
            alt.push_str(text);
        } else {
            self.push(text, false);
        }
    }
}

fn same_style(a: &MarkdownSpan, b: &MarkdownSpan) -> bool {
    a.bold == b.bold && a.italic == b.italic && a.strike == b.strike && a.code == b.code && a.link == b.link
}

/// Parte las direcciones sueltas de un trozo en trozos con enlace.
fn linkified(spans: Vec<MarkdownSpan>) -> Vec<MarkdownSpan> {
    let mut out = Vec::new();
    for span in spans {
        if span.code || span.link.is_some() {
            out.push(span);
            continue;
        }
        let mut rest = span.text.as_str();
        while let Some(at) = ["http://", "https://"].iter().filter_map(|scheme| rest.find(scheme)).min() {
            let tail = &rest[at..];
            let end = tail.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '»' | '«')).unwrap_or(tail.len());
            let url = trim_url(&tail[..end]);
            if at > 0 {
                out.push(MarkdownSpan { text: rest[..at].to_string(), ..span.clone() });
            }
            if url.ends_with("://") {
                out.push(MarkdownSpan { text: url.to_string(), ..span.clone() });
            } else {
                out.push(MarkdownSpan { text: url.to_string(), link: Some(url.to_string()), ..span.clone() });
            }
            rest = &tail[url.len()..];
        }
        if !rest.is_empty() {
            out.push(MarkdownSpan { text: rest.to_string(), ..span.clone() });
        }
    }
    out
}

/// Sin la puntuación que cierra la frase: «mira https://x.test/a.» no lleva el
/// punto, y «(https://x.test)» no lleva el paréntesis.
fn trim_url(mut url: &str) -> &str {
    loop {
        let Some(last) = url.chars().last() else { return url };
        let closes_nothing = |open: char, close: char| last == close && url.matches(close).count() > url.matches(open).count();
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | '\'') || closes_nothing('(', ')') || closes_nothing('[', ']') {
            url = &url[..url.len() - last.len_utf8()];
        } else {
            return url;
        }
    }
}

/// El markdown, en bloques y en su orden.
pub fn markdown_blocks(markdown: &str) -> Vec<MarkdownBlock> {
    let source = prose_for_painting(markdown);
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut b = Builder::default();
    for event in Parser::new_ext(&source, options) {
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => {}
                Tag::Heading { level, .. } => {
                    b.flush();
                    b.heading = heading_number(level);
                }
                Tag::BlockQuote(_) => {
                    b.flush();
                    b.quote = b.quote.saturating_add(1);
                }
                Tag::CodeBlock(kind) => {
                    b.flush();
                    let language = match kind {
                        pulldown_cmark::CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or("").to_string(),
                        pulldown_cmark::CodeBlockKind::Indented => String::new(),
                    };
                    b.code = Some((language, String::new()));
                }
                Tag::List(start) => {
                    b.flush();
                    b.lists.push(start);
                }
                Tag::Item => {
                    b.flush();
                    b.marker = Some(match b.lists.last_mut() {
                        Some(Some(next)) => {
                            let marker = format!("{next}.");
                            *next += 1;
                            marker
                        }
                        _ => "•".to_string(),
                    });
                }
                Tag::Emphasis => b.italic += 1,
                Tag::Strong => b.bold += 1,
                Tag::Strikethrough => b.strike += 1,
                Tag::Link { dest_url, .. } => b.link.push(dest_url.to_string()),
                Tag::Image { dest_url, .. } => {
                    // En una celda no cabe un bloque aparte: queda como enlace.
                    if !b.in_table {
                        b.flush();
                    }
                    b.image = Some((dest_url.to_string(), String::new()));
                }
                Tag::Table(_) => {
                    b.flush();
                    b.in_table = true;
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph | TagEnd::Heading(_) => b.flush(),
                TagEnd::BlockQuote(_) => {
                    b.flush();
                    b.quote = b.quote.saturating_sub(1);
                }
                TagEnd::CodeBlock => {
                    if let Some((language, code)) = b.code.take() {
                        let code = code.strip_suffix('\n').unwrap_or(&code).to_string();
                        let block = MarkdownBlock { code, language, ..b.block(MarkdownKind::Code) };
                        b.blocks.push(block);
                    }
                }
                TagEnd::List(_) => {
                    b.flush();
                    b.lists.pop();
                }
                TagEnd::Item => {
                    b.flush();
                    // Un elemento vacío no deja su marca para el siguiente.
                    b.marker = None;
                    b.checked = None;
                }
                TagEnd::Emphasis => b.italic = b.italic.saturating_sub(1),
                TagEnd::Strong => b.bold = b.bold.saturating_sub(1),
                TagEnd::Strikethrough => b.strike = b.strike.saturating_sub(1),
                TagEnd::Link => {
                    b.link.pop();
                }
                TagEnd::Image => {
                    if let Some((url, alt)) = b.image.take() {
                        if b.in_table {
                            b.link.push(url.clone());
                            b.push(if alt.is_empty() { &url } else { &alt }, false);
                            b.link.pop();
                        } else {
                            let block = MarkdownBlock { url, alt, ..b.block(MarkdownKind::Image) };
                            b.blocks.push(block);
                        }
                    }
                }
                TagEnd::TableCell => {
                    let spans = linkified(std::mem::take(&mut b.spans));
                    b.cells.push(MarkdownCell { spans });
                }
                TagEnd::TableHead | TagEnd::TableRow => {
                    let cells = std::mem::take(&mut b.cells);
                    b.rows.push(MarkdownRow { cells });
                }
                TagEnd::Table => {
                    b.in_table = false;
                    let rows = std::mem::take(&mut b.rows);
                    let block = MarkdownBlock { rows, ..b.block(MarkdownKind::Table) };
                    b.blocks.push(block);
                }
                _ => {}
            },
            Event::Text(text) => b.text(&text),
            Event::Code(text) => {
                if let Some((_, alt)) = b.image.as_mut() {
                    alt.push_str(&text);
                } else {
                    b.push(&text, true);
                }
            }
            // El HTML no se interpreta (`html: false` en la web): se lee tal cual.
            Event::Html(text) | Event::InlineHtml(text) => b.text(&text),
            Event::SoftBreak | Event::HardBreak => b.text("\n"),
            Event::Rule => {
                b.flush();
                let block = b.block(MarkdownKind::Rule);
                b.blocks.push(block);
            }
            Event::TaskListMarker(checked) => b.checked = Some(checked),
            _ => {}
        }
    }
    b.flush();
    for block in &mut b.blocks {
        block.spans = linkified(std::mem::take(&mut block.spans));
    }
    b.blocks
}

fn heading_number(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(block: &MarkdownBlock) -> String {
        block.spans.iter().map(|span| span.text.as_str()).collect()
    }

    /// Roturas que atrapa: juntar dos líneas en una (la web las separa);
    /// perder el estilo, el destino de un enlace o de una mención; pintar como
    /// negrita lo que sigue a la negrita.
    #[test]
    fn a_paragraph_keeps_its_lines_and_styles() {
        let blocks = markdown_blocks("one\ntwo **bold** _soft_ ~~gone~~ `x` [there](/a) [@ana](cac:user/u1) end");
        assert_eq!(blocks.len(), 1);
        let spans = &blocks[0].spans;
        assert_eq!(said(&blocks[0]), "one\ntwo bold soft gone x there @ana end");
        let find = |text: &str| spans.iter().find(|span| span.text == text).unwrap_or_else(|| panic!("no span {text}: {spans:?}"));
        assert!(find("bold").bold && !find("bold").italic);
        assert!(find("soft").italic && !find("soft").bold);
        assert!(find("gone").strike);
        assert!(find("x").code);
        assert_eq!(find("there").link.as_deref(), Some("/a"));
        assert_eq!(find("@ana").link.as_deref(), Some("cac:user/u1"));
        let last = spans.last().unwrap();
        assert!(!last.bold && !last.italic && !last.strike && !last.code && last.link.is_none());
    }

    /// Roturas que atrapa: un enlace suelto que no se puede tocar; comerse el
    /// punto o el paréntesis de la frase dentro de la dirección; quitar el
    /// paréntesis que sí es de ella; enlazar lo que está en un `código`.
    #[test]
    fn a_bare_address_is_a_link_without_the_punctuation_around_it() {
        let blocks = markdown_blocks("see https://x.test/a_(b). (http://y.test) `https://no.test` https:// done");
        let links: Vec<(&str, &str)> = blocks[0].spans.iter().filter_map(|span| span.link.as_deref().map(|link| (span.text.as_str(), link))).collect();
        assert_eq!(links, [("https://x.test/a_(b)", "https://x.test/a_(b)"), ("http://y.test", "http://y.test")]);
        assert_eq!(said(&blocks[0]), "see https://x.test/a_(b). (http://y.test) https://no.test https:// done");
    }

    /// Roturas que atrapa: numerar desde 1 una lista que empieza en 3; poner
    /// marca al segundo párrafo de un elemento; perder la profundidad de la
    /// anidada o la casilla marcada.
    #[test]
    fn lists_carry_their_marker_depth_and_checkbox() {
        let blocks = markdown_blocks("3. three\n\n   more\n4. four\n   - [x] done\n   - [ ] open\n\nafter");
        let shape: Vec<(String, u8, Option<&str>, Option<bool>)> = blocks.iter().map(|b| (said(b), b.depth, b.marker.as_deref(), b.checked)).collect();
        assert_eq!(
            shape,
            [
                ("three".to_string(), 1, Some("3."), None),
                ("more".to_string(), 1, None, None),
                ("four".to_string(), 1, Some("4."), None),
                ("done".to_string(), 2, Some("•"), Some(true)),
                ("open".to_string(), 2, Some("•"), Some(false)),
                ("after".to_string(), 0, None, None),
            ]
        );
    }

    /// Roturas que atrapa: interpretar el markdown de dentro de un bloque de
    /// código; una tabla sin su cabecera o con las celdas corridas; una
    /// imagen dentro del párrafo, donde no se puede pintar.
    #[test]
    fn code_tables_images_and_quotes_are_their_own_blocks() {
        let blocks = markdown_blocks("## Title\n\n```sh\n# not a title\n\n```\n\n| a | b |\n|---|---|\n| 1 | **2** |\n\nbefore ![shot](/api/v1/x/raw) after\n\n> quoted\n\n---\n");
        let kinds: Vec<MarkdownKind> = blocks.iter().map(|b| b.kind).collect();
        use MarkdownKind::*;
        assert_eq!(kinds, [Heading, Code, Table, Paragraph, Image, Paragraph, Paragraph, Rule]);
        assert_eq!(blocks[0].level, 2);
        assert_eq!((blocks[1].language.as_str(), blocks[1].code.as_str()), ("sh", "# not a title\n"));
        let cells: Vec<Vec<String>> = blocks[2].rows.iter().map(|row| row.cells.iter().map(|cell| cell.spans.iter().map(|s| s.text.as_str()).collect()).collect()).collect();
        assert_eq!(cells, [["a", "b"], ["1", "2"]]);
        assert!(blocks[2].rows[1].cells[1].spans[0].bold);
        assert_eq!((said(&blocks[3]).as_str(), blocks[4].url.as_str(), blocks[4].alt.as_str(), said(&blocks[5]).as_str()), ("before ", "/api/v1/x/raw", "shot", " after"));
        assert_eq!((said(&blocks[6]).as_str(), blocks[6].quote), ("quoted", 1));
        assert_eq!(blocks[0].quote, 0);
        // Lo de después de la cita ya no está citado.
        assert_eq!((blocks[7].kind, blocks[7].quote), (MarkdownKind::Rule, 0));
    }

    /// Roturas que atrapa: el HTML que desaparece (la web lo enseña tal cual),
    /// y un texto vacío que deja un hueco.
    #[test]
    fn html_is_read_as_written_and_nothing_is_nothing() {
        assert_eq!(said(&markdown_blocks("a <b>b</b>")[0]), "a <b>b</b>");
        assert!(markdown_blocks("").is_empty());
        assert!(markdown_blocks("  \n\n").is_empty());
    }
}
