//! Card text. It is wrapped once, at the size it has at 100 %, so zooming
//! never moves a word to another line. Three ways of painting it at a zoom:
//!
//! - `Shape`: shape every visible line again at `size × zoom`.
//! - `Glyphs`: keep the 100 % shaping and paint each glyph at its scaled
//!   position and size.
//! - `Stepped`: as `Glyphs`, with the zoom of the text snapped to a short ladder.

use gpui_kit::*;

use crate::geometry::snap_zoom;

pub const TITLE_SIZE: f32 = 15.;
pub const BODY_SIZE: f32 = 13.;
pub const PADDING: f32 = 12.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Shape,
    Glyphs,
    Stepped,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Shape, Mode::Glyphs, Mode::Stepped];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Shape => "shape",
            Mode::Glyphs => "glyphs",
            Mode::Stepped => "stepped",
        }
    }

    pub fn next(self) -> Mode {
        Mode::ALL[(Mode::ALL.iter().position(|mode| *mode == self).unwrap_or(0) + 1) % Mode::ALL.len()]
    }
}

pub struct Line {
    pub text: SharedString,
    /// Shaped once at `size`.
    pub shaped: ShapedLine,
    pub size: f32,
    pub weight: FontWeight,
    /// Top of the line inside the box, at 100 %.
    pub top: f32,
    pub height: f32,
}

pub fn run(text: &str, weight: FontWeight, color: Hsla) -> TextRun {
    let mut font = font("Inter");
    font.weight = weight;
    TextRun { len: text.len(), font, color, background_color: None, underline: None, strikethrough: None }
}

pub fn shape(text: SharedString, size: f32, weight: FontWeight, color: Hsla, window: &mut Window) -> ShapedLine {
    let runs = [run(&text, weight, color)];
    window.text_system().shape_line(text, px(size), &runs, None)
}

/// `# Title` on the first line, then paragraphs, clipped to the box.
pub fn wrap(source: &str, width: f32, height: f32, window: &mut Window) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut top = PADDING;
    let room = width - 2. * PADDING;
    for (index, paragraph) in source.lines().enumerate() {
        let title = index == 0 && paragraph.starts_with("# ");
        let text = if title { &paragraph[2..] } else { paragraph };
        let (size, weight, line_height) = if title { (TITLE_SIZE, FontWeight::SEMIBOLD, 20.) } else { (BODY_SIZE, FontWeight::NORMAL, 18.) };
        for piece in break_lines(text, size, weight, room, window) {
            if top + line_height > height - PADDING / 2. {
                if let Some(last) = lines.last_mut() {
                    add_ellipsis(last, window);
                }
                return lines;
            }
            let text = SharedString::from(piece);
            let shaped = shape(text.clone(), size, weight, black(), window);
            lines.push(Line { text, shaped, size, weight, top, height: line_height });
            top += line_height;
        }
        if title {
            top += 4.;
        }
    }
    lines
}

fn add_ellipsis(line: &mut Line, window: &mut Window) {
    line.text = format!("{}…", line.text).into();
    line.shaped = shape(line.text.clone(), line.size, line.weight, black(), window);
}

fn break_lines(text: &str, size: f32, weight: FontWeight, width: f32, window: &mut Window) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let runs = [run(text, weight, black())];
    let Ok(wrapped) = window.text_system().shape_text(SharedString::from(text.to_string()), px(size), &runs, Some(px(width)), None) else {
        return vec![text.to_string()];
    };
    let mut pieces = Vec::new();
    for line in wrapped {
        let mut start = 0;
        for boundary in line.wrap_boundaries.iter() {
            let end = line.unwrapped_layout.runs[boundary.run_ix].glyphs[boundary.glyph_ix].index;
            pieces.push(line.text[start..end].trim_end().to_string());
            start = end;
        }
        pieces.push(line.text[start..].to_string());
    }
    pieces
}

/// Paints one line whose box starts at `origin` on screen.
pub fn paint_line(line: &Line, origin: Point<Pixels>, zoom: f32, mode: Mode, color: Hsla, window: &mut Window, cx: &mut App) -> usize {
    if mode == Mode::Shape {
        let shaped = shape(line.text.clone(), line.size * zoom, line.weight, color, window);
        let glyphs = shaped.runs.iter().map(|run| run.glyphs.len()).sum();
        let _ = shaped.paint(origin, px(line.height * zoom), TextAlign::Left, None, window, cx);
        return glyphs;
    }
    let scale = if mode == Mode::Stepped { snap_zoom(zoom) } else { zoom };
    let size = line.size * scale;
    let ascent = f32::from(line.shaped.ascent);
    let descent = f32::from(line.shaped.descent);
    let baseline = origin.y + px((line.height - ascent - descent) / 2. * zoom + ascent * zoom);
    let mask = window.content_mask().bounds;
    let mut painted = 0;
    for run in &line.shaped.runs {
        for glyph in &run.glyphs {
            let x = origin.x + glyph.position.x * scale;
            if x > mask.origin.x + mask.size.width || x + px(2. * size) < mask.origin.x {
                continue;
            }
            let at = point(x, baseline);
            let _ = if glyph.is_emoji {
                window.paint_emoji(at, run.font_id, glyph.id, px(size))
            } else {
                window.paint_glyph(at, run.font_id, glyph.id, px(size), color)
            };
            painted += 1;
        }
    }
    painted
}
