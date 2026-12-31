//! The window: the camera, its input and when to redraw the diagram.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cac_diagram::Painter;
use gpui_kit::*;

use crate::bench::{rss_mb, Bench};
use crate::diagram::{self, Picture};
use crate::format::{Board, Kind};
use crate::geometry::{Camera, Curve, Rect};
use crate::paint::{diagram_area, paint, Counts};
use crate::text::{wrap, Line, Mode};
use crate::theme::Palette;

/// Wheel lines in pixels, and how much zoom each pixel of Ctrl+wheel gives.
const WHEEL_LINE: f32 = 40.;
const WHEEL_ZOOM: f32 = 0.003;
const KEY_ZOOM: f32 = 1.25;
const KEY_PAN: f32 = 80.;
/// The camera has to rest this long before the diagram is redrawn.
const SETTLE: Duration = Duration::from_millis(150);

/// What does not change once loaded.
pub struct Scene {
    pub board: Board,
    pub curves: Vec<Curve>,
    /// Wrapped text per node; empty for groups and the diagram.
    pub lines: Vec<Vec<Line>>,
    pub diagram_node: Option<usize>,
    pub bounds: Rect,
    pub layout_millis: f32,
}

impl Scene {
    pub fn new(board: Board, window: &mut Window) -> Scene {
        let started = Instant::now();
        let diagram_node = board.nodes.iter().position(|node| matches!(&node.kind, Kind::Text(text) if diagram::source_of(text).is_some()));
        let lines = board
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| match &node.kind {
                Kind::Text(text) if Some(index) != diagram_node => wrap(text, node.rect.w, node.rect.h, window),
                _ => Vec::new(),
            })
            .collect();
        let curves = board
            .edges
            .iter()
            .map(|edge| Curve::between(&board.nodes[edge.from].rect, edge.from_side, &board.nodes[edge.to].rect, edge.to_side))
            .collect::<Vec<_>>();
        let bounds = board.nodes.iter().map(|node| node.rect).reduce(|a, b| a.union(&b)).unwrap_or_default();
        Scene { board, curves, lines, diagram_node, bounds, layout_millis: started.elapsed().as_secs_f32() * 1000. }
    }
}

#[derive(Default)]
pub struct Meter {
    pub paint_millis: Cell<f32>,
    pub frame_millis: Cell<f32>,
    pub counts: Cell<Counts>,
}

pub struct Options {
    pub mode: Mode,
    pub dark: bool,
    pub zoom: Option<f32>,
    pub center: Option<(f32, f32)>,
    pub hud: bool,
    pub bench_frames: Option<usize>,
    pub sweeps: Option<usize>,
}

pub struct CanvasView {
    scene: Rc<Scene>,
    pub camera: Option<Camera>,
    mode: Mode,
    palette: Palette,
    hud: bool,
    focus: FocusHandle,
    drag: Option<Point<Pixels>>,
    pub viewport: (f32, f32),
    zoom: Option<f32>,
    center: Option<(f32, f32)>,
    meter: Rc<Meter>,
    painter: Arc<Painter>,
    picture: Option<Picture>,
    pub drawing: Option<Task<()>>,
    stale: Vec<Arc<RenderImage>>,
    moved: Instant,
    seen: Option<Camera>,
    settle: Option<Task<()>>,
    bench: Option<Bench>,
}

impl CanvasView {
    pub fn new(board: Board, options: Options, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let scene = Rc::new(Scene::new(board, window));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        CanvasView {
            bench: options.bench_frames.map(|frames| {
                let bench = Bench::new(frames, &scene);
                match options.sweeps {
                    Some(count) => bench.sweeps(count),
                    None => bench,
                }
            }),
            scene,
            camera: None,
            mode: options.mode,
            palette: Palette::load(options.dark),
            hud: options.hud,
            focus,
            drag: None,
            viewport: (0., 0.),
            zoom: options.zoom,
            center: options.center,
            meter: Rc::default(),
            painter: Arc::new(diagram::painter()),
            picture: None,
            drawing: None,
            stale: Vec::new(),
            moved: Instant::now(),
            seen: None,
            settle: None,
        }
    }

    fn fitted(&self) -> Camera {
        Camera::fit(self.scene.bounds, self.viewport, 24.)
    }

    fn initial(&self) -> Camera {
        match (self.zoom, self.center) {
            (None, None) => self.fitted(),
            (zoom, center) => Camera::centered(center.unwrap_or(self.scene.bounds.center()), zoom.unwrap_or(1.), self.viewport),
        }
    }

    fn change(&mut self, change: impl FnOnce(&mut Camera), cx: &mut Context<Self>) {
        if let Some(camera) = self.camera.as_mut() {
            change(camera);
            cx.notify();
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let middle = (self.viewport.0 / 2., self.viewport.1 / 2.);
        let fit = self.fitted();
        let key = event.keystroke.key.as_str();
        let typed = event.keystroke.key_char.as_deref().unwrap_or(key);
        match (key, typed) {
            (_, "+") | (_, "=") => self.change(|camera| camera.zoom_at(middle, KEY_ZOOM), cx),
            (_, "-") => self.change(|camera| camera.zoom_at(middle, 1. / KEY_ZOOM), cx),
            (_, "0") => self.change(|camera| *camera = fit, cx),
            (_, "1") => self.change(|camera| camera.zoom_at(middle, 1. / camera.zoom), cx),
            ("left", _) => self.change(|camera| camera.pan(KEY_PAN, 0.), cx),
            ("right", _) => self.change(|camera| camera.pan(-KEY_PAN, 0.), cx),
            ("up", _) => self.change(|camera| camera.pan(0., KEY_PAN), cx),
            ("down", _) => self.change(|camera| camera.pan(0., -KEY_PAN), cx),
            (_, "t") => {
                self.palette = Palette::load(!self.palette.dark);
                cx.notify();
            }
            (_, "m") => {
                self.mode = self.mode.next();
                cx.notify();
            }
            (_, "h") => {
                self.hud = !self.hud;
                cx.notify();
            }
            (_, "b") => {
                self.bench = Some(Bench::new(120, &self.scene).keep_open());
                cx.notify();
            }
            (_, "q") => window.remove_window(),
            _ => {}
        }
    }

    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(WHEEL_LINE));
        let (mut dx, mut dy) = (f32::from(delta.x), f32::from(delta.y));
        let at = (f32::from(event.position.x), f32::from(event.position.y));
        if event.modifiers.control || event.modifiers.platform {
            self.change(|camera| camera.zoom_at(at, (dy * WHEEL_ZOOM).exp()), cx);
        } else {
            if event.modifiers.shift && dx == 0. {
                std::mem::swap(&mut dx, &mut dy);
            }
            self.change(|camera| camera.pan(dx, dy), cx);
        }
    }

    /// Redraws the diagram when the zoom or the theme asks for another picture.
    fn keep_diagram_sharp(&mut self, camera: Camera, window: &mut Window, cx: &mut Context<Self>) {
        for image in self.stale.drain(..) {
            let _ = window.drop_image(image);
        }
        let Some(index) = self.scene.diagram_node else { return };
        let node = &self.scene.board.nodes[index];
        if self.drawing.is_some() || !node.rect.intersects(&camera.visible(self.viewport)) {
            return;
        }
        let Kind::Text(text) = &node.kind else { return };
        let dark = self.palette.dark;
        let wanted = match &self.picture {
            None => window.scale_factor(),
            Some(picture) => {
                let area = diagram_area(&node.rect, picture.natural);
                let wanted = diagram::bucket(area.w / picture.natural.0 * camera.zoom * window.scale_factor());
                if picture.dark == dark && (wanted == picture.scale || (picture.capped() && wanted > picture.scale)) {
                    return;
                }
                wanted
            }
        };
        let rest = self.moved.elapsed();
        if self.picture.as_ref().is_some_and(|picture| picture.dark == dark) && rest < SETTLE {
            self.settle = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SETTLE - rest).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            }));
            return;
        }
        let source = diagram::source_of(text).expect("checked when the scene was built").to_string();
        let (painter, svg) = (self.painter.clone(), cx.svg_renderer());
        let work = cx.background_spawn(async move { diagram::render(&painter, &source, dark, wanted, svg) });
        self.drawing = Some(cx.spawn(async move |this, cx| {
            let drawn = work.await;
            let _ = this.update(cx, |this, cx| {
                match drawn {
                    Ok(picture) => {
                        eprintln!(
                            "diagram: scale {} -> {}x{} px{} in {:.0} ms",
                            picture.scale,
                            picture.pixels.0,
                            picture.pixels.1,
                            if picture.capped() { " (capped)" } else { "" },
                            picture.millis
                        );
                        if let Some(old) = this.picture.replace(picture) {
                            this.stale.push(old.image);
                        }
                    }
                    Err(error) => eprintln!("diagram failed: {error}"),
                }
                this.drawing = None;
                cx.notify();
            });
        }));
    }

    fn hud_text(&self, camera: Camera) -> String {
        let counts = self.meter.counts.get();
        let diagram = self.picture.as_ref().zip(self.scene.diagram_node).map_or(String::new(), |(picture, index)| {
            let area = diagram_area(&self.scene.board.nodes[index].rect, picture.natural);
            let stretch = area.w * camera.zoom / picture.pixels.0 as f32;
            format!(" · diagrama {}x{} px, estirado {:.2}x", picture.pixels.0, picture.pixels.1, stretch)
        });
        format!(
            "{:.0} % · texto {} · {} cajas, {} flechas, {} glifos · pintar {:.1} ms · cuadro {:.1} ms · {} MB{}",
            camera.zoom * 100.,
            self.mode.name(),
            counts.cards,
            counts.edges,
            counts.glyphs,
            self.meter.paint_millis.get(),
            self.meter.frame_millis.get(),
            rss_mb(),
            diagram
        )
    }
}

impl Render for CanvasView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let started = Instant::now();
        let size = window.viewport_size();
        self.viewport = (f32::from(size.width), f32::from(size.height));
        let mut camera = *self.camera.get_or_insert_with(|| Camera { x: 0., y: 0., zoom: 0. });
        if camera.zoom == 0. {
            camera = self.initial();
        }
        if let Some(mut bench) = self.bench.take() {
            let ready = self.drawing.is_none() && (self.picture.is_some() || self.scene.diagram_node.is_none());
            match bench.step(self.viewport, ready, &self.meter) {
                Some(next) => {
                    camera = next;
                    self.bench = Some(bench);
                    window.request_animation_frame();
                }
                None => {
                    bench.report(&self.scene, self.mode, self.picture.as_ref(), window);
                    if !bench.stays_open() {
                        cx.quit();
                    }
                }
            }
        }
        self.camera = Some(camera);
        if self.seen != Some(camera) {
            self.seen = Some(camera);
            self.moved = Instant::now();
        }
        self.keep_diagram_sharp(camera, window, cx);

        // Runs once this frame has been drawn and presented.
        let meter = self.meter.clone();
        cx.spawn(async move |_, _| meter.frame_millis.set(started.elapsed().as_secs_f32() * 1000.)).detach();

        let (scene, picture, mode, palette, meter) = (self.scene.clone(), self.picture.clone(), self.mode, self.palette, self.meter.clone());
        let board = canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let started = Instant::now();
                let counts = paint(&scene, picture.as_ref(), camera, mode, &palette, bounds, window, cx);
                meter.paint_millis.set(started.elapsed().as_secs_f32() * 1000.);
                meter.counts.set(counts);
            },
        )
        .size_full();

        div()
            .size_full()
            .relative()
            .font_family("Inter")
            .bg(palette.background)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| this.wheel(event, cx)))
            .on_pinch(cx.listener(|this, event: &PinchEvent, _, cx| {
                let at = (f32::from(event.position.x), f32::from(event.position.y));
                let factor = (1. + event.delta).max(0.1);
                this.change(|camera| camera.zoom_at(at, factor), cx);
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, _| this.drag = Some(event.position)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.drag = None))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let Some(from) = this.drag else { return };
                if event.pressed_button != Some(MouseButton::Left) {
                    this.drag = None;
                    return;
                }
                this.drag = Some(event.position);
                let (dx, dy) = (f32::from(event.position.x - from.x), f32::from(event.position.y - from.y));
                this.change(|camera| camera.pan(dx, dy), cx);
            }))
            .child(board)
            .children(self.hud.then(|| {
                div()
                    .absolute()
                    .left_2()
                    .bottom_2()
                    .px_2()
                    .py_1()
                    .rounded(px(6.))
                    .bg(palette.muted)
                    .text_color(palette.foreground)
                    .text_size(px(12.))
                    .child(self.hud_text(camera))
                    .child("Arrastrar o rueda: mover · Ctrl+rueda o pellizco: acercar · + − 0 1 · m: texto · t: tema · b: medir · h: ocultar · q: salir")
            }))
    }
}
