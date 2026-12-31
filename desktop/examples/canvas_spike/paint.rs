//! Draws the board: groups, then edges, then cards, then text. Each pass goes
//! in its own layer so primitives of one kind batch together on the GPU.

use std::sync::Arc;

use gpui_kit::*;

use crate::format::{Kind, Node};
use crate::geometry::{Camera, Curve, Rect};
use crate::text::{paint_line, run, Mode, BODY_SIZE, PADDING, TITLE_SIZE};
use crate::theme::Palette;
use crate::diagram::Picture;
use crate::view::Scene;

/// Body text smaller than this on screen is drawn as bars.
pub const READABLE_PX: f32 = 6.5;
/// Below this the bars go too.
const BARS_PX: f32 = 2.5;
/// Titles and section names never shrink under this.
const LABEL_PX: f32 = 11.;
const ARROW: f32 = 10.;

#[derive(Debug, Clone, Copy, Default)]
pub struct Counts {
    pub cards: usize,
    pub edges: usize,
    pub glyphs: usize,
}

struct View {
    camera: Camera,
    origin: Point<Pixels>,
}

impl View {
    fn point(&self, world: (f32, f32)) -> Point<Pixels> {
        let (x, y) = self.camera.to_screen(world);
        self.origin + point(px(x), px(y))
    }

    fn bounds(&self, rect: &Rect) -> Bounds<Pixels> {
        Bounds::new(self.point((rect.x, rect.y)), size(px(rect.w * self.camera.zoom), px(rect.h * self.camera.zoom)))
    }
}

pub fn paint(scene: &Scene, picture: Option<&Picture>, camera: Camera, mode: Mode, palette: &Palette, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> Counts {
    let view = View { camera, origin: bounds.origin };
    let zoom = camera.zoom;
    let visible = camera.visible((f32::from(bounds.size.width), f32::from(bounds.size.height)));
    let mut counts = Counts::default();
    window.paint_quad(fill(bounds, palette.background));

    let nodes = &scene.board.nodes;
    let groups: Vec<&Node> = nodes.iter().filter(|node| matches!(node.kind, Kind::Group(_)) && node.rect.intersects(&visible)).collect();
    let cards: Vec<usize> = (0..nodes.len()).filter(|&index| matches!(nodes[index].kind, Kind::Text(_)) && nodes[index].rect.intersects(&visible)).collect();
    counts.cards = cards.len();

    window.paint_layer(bounds, |window| {
        for group in &groups {
            let tint = group.color.as_ref().map_or(palette.muted_foreground, |colour| palette.colour(colour));
            window.paint_quad(quad(view.bounds(&group.rect), px(16. * zoom), tint.opacity(0.06), px(1.), tint.opacity(0.35), BorderStyle::Solid));
        }
    });

    let edges: Vec<(usize, Curve)> = scene
        .curves
        .iter()
        .enumerate()
        .filter(|(_, curve)| curve.bounds().intersects(&visible))
        .map(|(index, curve)| (index, *curve))
        .collect();
    counts.edges = edges.len();
    window.paint_layer(bounds, |window| {
        let width = (1.6 * zoom).max(0.7);
        let head = (ARROW * zoom).max(4.);
        for (index, curve) in &edges {
            let edge = &scene.board.edges[*index];
            let colour = edge.color.as_ref().map_or(palette.muted_foreground, |colour| palette.colour(colour));
            // The stroke stops at the back of the arrowhead.
            let shorten = |end: (f32, f32), normal: (f32, f32), arrow: bool| {
                let back = if arrow { head * 0.95 / zoom } else { 0. };
                (end.0 + normal.0 * back, end.1 + normal.1 * back)
            };
            let start = shorten(curve.start, edge.from_side.normal(), edge.from_arrow);
            let end = shorten(curve.end, edge.to_side.normal(), edge.to_arrow);
            let mut path = PathBuilder::stroke(px(width));
            path.move_to(view.point(start));
            path.cubic_bezier_to(view.point(end), view.point(curve.c1), view.point(curve.c2));
            if let Ok(path) = path.build() {
                window.paint_path(path, colour);
            }
            for (tip, normal, arrow) in [(curve.start, edge.from_side.normal(), edge.from_arrow), (curve.end, edge.to_side.normal(), edge.to_arrow)] {
                if !arrow {
                    continue;
                }
                let tip = view.point(tip);
                let base = tip + point(px(normal.0 * head), px(normal.1 * head));
                let side = point(px(-normal.1 * head * 0.5), px(normal.0 * head * 0.5));
                let mut triangle = PathBuilder::fill();
                triangle.move_to(tip);
                triangle.line_to(base + side);
                triangle.line_to(base - side);
                triangle.close();
                if let Ok(path) = triangle.build() {
                    window.paint_path(path, colour);
                }
            }
        }
    });

    let body_px = BODY_SIZE * zoom;
    window.paint_layer(bounds, |window| {
        for &index in &cards {
            let node = &nodes[index];
            let box_bounds = view.bounds(&node.rect);
            let accent = node.color.as_ref().map(|colour| palette.colour(colour));
            let far = body_px < BARS_PX;
            let background = match accent {
                Some(colour) if far => colour.opacity(0.7),
                _ => palette.card,
            };
            window.paint_quad(quad(box_bounds, px(8. * zoom), background, px(1.), accent.map_or(palette.border, |colour| colour.opacity(0.8)), BorderStyle::Solid));
            if let (Some(colour), false) = (accent, far) {
                let strip = Bounds::new(box_bounds.origin + point(px(0.), px(8. * zoom)), size(px((3. * zoom).max(1.5)), box_bounds.size.height - px(16. * zoom)));
                window.paint_quad(fill(strip, colour));
            }
            // Bars stand for the lines that are too small to read. When the
            // title is drawn enlarged they start under it.
            if body_px < READABLE_PX && !far && scene.diagram_node != Some(index) {
                let title_shown = shows_far_title(node.rect.w * zoom);
                for line in &scene.lines[index] {
                    let top = line.top * zoom;
                    if title_shown && top < LABEL_PX * 2. {
                        continue;
                    }
                    let bar = Bounds::new(
                        box_bounds.origin + point(px(PADDING * zoom), px(top + line.height * zoom * 0.3)),
                        size(line.shaped.width * zoom, px((line.height * zoom * 0.4).max(1.))),
                    );
                    window.paint_quad(fill(bar, palette.muted_foreground.opacity(0.35)));
                }
            }
        }
    });

    if let Some(index) = scene.diagram_node.filter(|index| cards.contains(index)) {
        if let Some(picture) = picture {
            paint_diagram(&view, &nodes[index].rect, picture, window);
        }
    }

    window.paint_layer(bounds, |window| {
        for &index in &cards {
            if scene.diagram_node == Some(index) {
                continue;
            }
            let node = &nodes[index];
            let box_bounds = view.bounds(&node.rect);
            window.with_content_mask(Some(ContentMask { bounds: box_bounds }), |window| {
                if body_px >= READABLE_PX {
                    let mask = window.content_mask().bounds;
                    for line in &scene.lines[index] {
                        let origin = box_bounds.origin + point(px(PADDING * zoom), px(line.top * zoom));
                        if origin.y > mask.origin.y + mask.size.height || origin.y + px(line.height * zoom) < mask.origin.y {
                            continue;
                        }
                        let colour = if line.size == TITLE_SIZE { palette.foreground } else { palette.muted_foreground };
                        counts.glyphs += paint_line(line, origin, zoom, mode, colour, window, cx);
                    }
                } else if shows_far_title(node.rect.w * zoom) {
                    if let Some(title) = scene.lines[index].first() {
                        let origin = box_bounds.origin + point(px(6.), px(4.));
                        counts.glyphs += label(title.text.clone(), origin, LABEL_PX, FontWeight::SEMIBOLD, palette.foreground, window, cx);
                    }
                }
            });
        }
        for group in &groups {
            let Kind::Group(name) = &group.kind else { continue };
            let size = (18. * zoom).max(LABEL_PX + 2.);
            let bounds = view.bounds(&group.rect);
            let origin = bounds.origin + point(px(14. * zoom), px(12. * zoom));
            let tint = group.color.as_ref().map_or(palette.foreground, |colour| palette.colour(colour));
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                counts.glyphs += label(name.clone().into(), origin, size, FontWeight::BOLD, tint, window, cx);
            });
        }
    });

    // Edge labels, over everything, only when they can be read.
    if body_px >= READABLE_PX {
        let size = 12. * zoom;
        let labels: Vec<_> = edges
            .iter()
            .filter_map(|(index, curve)| {
                let text = SharedString::from(scene.board.edges[*index].label.clone()?);
                let shaped = crate::text::shape(text.clone(), size, FontWeight::MEDIUM, palette.foreground, window);
                let middle = view.point(curve.middle());
                let pad = px(5. * zoom);
                let box_size = gpui_kit::size(shaped.width + pad * 2., px(18. * zoom));
                let origin = middle - point(box_size.width / 2., box_size.height / 2.);
                Some((Bounds::new(origin, box_size), shaped, pad))
            })
            .collect();
        window.paint_layer(bounds, |window| {
            for (area, _, _) in &labels {
                window.paint_quad(quad(*area, px(5. * zoom), palette.background, px(1.), palette.border, BorderStyle::Solid));
            }
        });
        window.paint_layer(bounds, |window| {
            for (area, shaped, pad) in &labels {
                let _ = shaped.paint(area.origin + point(*pad, px(0.)), area.size.height, TextAlign::Left, None, window, cx);
            }
        });
    }
    counts
}

fn shows_far_title(screen_width: f32) -> bool {
    screen_width >= 70.
}

/// A label at a fixed screen size: not part of the box's wrapped text.
fn label(text: SharedString, origin: Point<Pixels>, size: f32, weight: FontWeight, colour: Hsla, window: &mut Window, cx: &mut App) -> usize {
    let runs = [run(&text, weight, colour)];
    let shaped = window.text_system().shape_line(text, px(size), &runs, None);
    let glyphs = shaped.runs.iter().map(|run| run.glyphs.len()).sum();
    let _ = shaped.paint(origin, px(size * 1.35), TextAlign::Left, None, window, cx);
    glyphs
}

/// The diagram keeps its proportions inside the box.
pub fn diagram_area(rect: &Rect, natural: (f32, f32)) -> Rect {
    let room = (rect.w - 2. * PADDING, rect.h - 2. * PADDING);
    let scale = (room.0 / natural.0).min(room.1 / natural.1);
    let (w, h) = (natural.0 * scale, natural.1 * scale);
    Rect { x: rect.x + (rect.w - w) / 2., y: rect.y + (rect.h - h) / 2., w, h }
}

fn paint_diagram(view: &View, rect: &Rect, picture: &Picture, window: &mut Window) {
    let area = view.bounds(&diagram_area(rect, picture.natural));
    let image: Arc<RenderImage> = picture.image.clone();
    let _ = window.paint_image(area, area, Corners::default(), image, 0, false);
}
