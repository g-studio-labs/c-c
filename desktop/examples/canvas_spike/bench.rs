//! A scripted tour that moves the camera one step per frame and reports median
//! and p95 per scenario.

use std::time::Instant;

use gpui_kit::Window;

use crate::diagram::Picture;
use crate::format::Kind;
use crate::geometry::{Camera, Rect};
use crate::text::Mode;
use crate::view::{Meter, Scene};

const WARMUP: usize = 15;

#[derive(Clone, Copy)]
enum Motion {
    /// Fit everything and hold.
    Fit,
    /// Pan across the board at this zoom.
    Pan(f32),
    /// Zoom from the fitted view to 400 % around one card and back. Each
    /// repeat is shifted a little, so it asks for sizes not seen before.
    Sweep(usize),
}

struct Row {
    name: String,
    paint: Vec<f32>,
    frame: Vec<f32>,
    interval: Vec<f32>,
    cards: usize,
    edges: usize,
    glyphs: usize,
    rss: u64,
}

pub struct Bench {
    scenarios: Vec<Motion>,
    rows: Vec<Row>,
    at: usize,
    warm: usize,
    frame: usize,
    frames: usize,
    last: Instant,
    focus: (f32, f32),
    fit_zoom: f32,
    bounds: Rect,
    keep_open: bool,
    rss_start: u64,
}

impl Bench {
    pub fn new(frames: usize, scene: &Scene) -> Bench {
        let motions = [Motion::Fit, Motion::Pan(0.25), Motion::Pan(0.5), Motion::Pan(1.), Motion::Pan(2.), Motion::Pan(4.), Motion::Sweep(0)];
        // The first card of the first section: there is text around it.
        let focus = scene
            .board
            .nodes
            .iter()
            .find(|node| matches!(node.kind, Kind::Text(_)))
            .map_or_else(|| scene.bounds.center(), |node| (node.rect.x + node.rect.w, node.rect.y + node.rect.h));
        Bench {
            scenarios: motions.to_vec(),
            rows: Vec::new(),
            at: 0,
            warm: 0,
            frame: 0,
            frames,
            last: Instant::now(),
            focus,
            fit_zoom: 1.,
            bounds: scene.bounds,
            keep_open: false,
            rss_start: rss_mb(),
        }
    }

    /// Only zoom sweeps, to see how memory grows with continuous zooming.
    pub fn sweeps(mut self, count: usize) -> Bench {
        self.scenarios = (0..count).map(Motion::Sweep).collect();
        self
    }

    pub fn keep_open(mut self) -> Bench {
        self.keep_open = true;
        self
    }

    pub fn stays_open(&self) -> bool {
        self.keep_open
    }

    /// The camera for the next frame, or `None` when the tour is over. The
    /// meter holds what the previous frame cost.
    pub fn step(&mut self, viewport: (f32, f32), ready: bool, meter: &Meter) -> Option<Camera> {
        let now = Instant::now();
        let interval = now.duration_since(self.last).as_secs_f32() * 1000.;
        self.last = now;
        let motion = *self.scenarios.get(self.at)?;
        let fitted = Camera::fit(self.bounds, viewport, 24.);
        self.fit_zoom = fitted.zoom;

        let sweeping = matches!(motion, Motion::Sweep(_));
        let total = if sweeping { self.frames * 2 } else { self.frames };
        // Waiting for the diagram only happens before the first measured frame.
        if self.frame > 0 || (self.warm >= WARMUP && ready) || self.warm >= WARMUP * 20 {
            if self.frame > 0 {
                let counts = meter.counts.get();
                let row = self.rows.last_mut().expect("opened with the scenario");
                row.paint.push(meter.paint_millis.get());
                row.frame.push(meter.frame_millis.get());
                row.interval.push(interval);
                row.cards = row.cards.max(counts.cards);
                row.edges = row.edges.max(counts.edges);
                row.glyphs = row.glyphs.max(counts.glyphs);
            }
            if self.frame == total {
                self.rows.last_mut().expect("open row").rss = rss_mb();
                self.at += 1;
                self.warm = 0;
                self.frame = 0;
                return self.step(viewport, false, meter);
            }
            if self.frame == 0 {
                self.rows.push(Row { name: name(motion), paint: Vec::new(), frame: Vec::new(), interval: Vec::new(), cards: 0, edges: 0, glyphs: 0, rss: 0 });
            }
            let camera = self.camera_at(motion, fitted, viewport, self.frame, total);
            self.frame += 1;
            Some(camera)
        } else {
            self.warm += 1;
            Some(self.camera_at(motion, fitted, viewport, 0, total))
        }
    }

    fn camera_at(&self, motion: Motion, fitted: Camera, viewport: (f32, f32), frame: usize, total: usize) -> Camera {
        match motion {
            Motion::Fit => fitted,
            Motion::Pan(zoom) => {
                // Out and back, 14 px per frame.
                let half = (total / 2) as f32;
                let travelled = (half - (frame as f32 - half).abs()) * 14.;
                let mut camera = Camera::centered(self.focus, zoom, viewport);
                camera.pan(-travelled, -travelled * 0.5);
                camera
            }
            Motion::Sweep(repeat) => {
                let half = (total / 2) as f32;
                let progress = 1. - (frame as f32 - half).abs() / half;
                let zoom = fitted.zoom * (4. / fitted.zoom).powf(progress) * (1. + repeat as f32 * 0.011);
                Camera::centered(self.focus, zoom, viewport)
            }
        }
    }

    pub fn report(&self, scene: &Scene, mode: Mode, picture: Option<&Picture>, window: &mut Window) {
        let specs = window.gpu_specs();
        let size = window.viewport_size();
        println!(
            "device: {} · driver: {} · software: {}",
            specs.as_ref().map_or("?", |specs| specs.device_name.as_str()),
            specs.as_ref().map_or("?", |specs| specs.driver_name.as_str()),
            specs.as_ref().map_or("?".to_string(), |specs| specs.is_software_emulated.to_string()),
        );
        println!(
            "window {:.0}x{:.0} at scale {} · text mode {} · {} nodes, {} edges · text wrapped once in {:.0} ms · fit zoom {:.3}",
            f32::from(size.width),
            f32::from(size.height),
            window.scale_factor(),
            mode.name(),
            scene.board.nodes.len(),
            scene.board.edges.len(),
            scene.layout_millis,
            self.fit_zoom
        );
        if let Some(picture) = picture {
            println!("diagram: {}x{} px, last draw {:.0} ms", picture.pixels.0, picture.pixels.1, picture.millis);
        }
        println!("| scenario | paint med | paint p95 | frame med | frame p95 | interval med | interval p95 | cards | edges | glyphs | RSS MB |");
        println!("|---|---|---|---|---|---|---|---|---|---|---|");
        for row in &self.rows {
            println!(
                "| {} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {} | {} | {} | {} |",
                row.name,
                percentile(&row.paint, 0.5),
                percentile(&row.paint, 0.95),
                percentile(&row.frame, 0.5),
                percentile(&row.frame, 0.95),
                percentile(&row.interval, 0.5),
                percentile(&row.interval, 0.95),
                row.cards,
                row.edges,
                row.glyphs,
                row.rss
            );
        }
        println!("RSS at start of the tour: {} MB", self.rss_start);
    }
}

fn name(motion: Motion) -> String {
    match motion {
        Motion::Fit => "fit all".into(),
        Motion::Pan(zoom) => format!("pan {:.0} %", zoom * 100.),
        Motion::Sweep(repeat) => format!("zoom sweep fit-400 % #{}", repeat + 1),
    }
}

/// Nearest-rank percentile.
pub fn percentile(samples: &[f32], at: f32) -> f32 {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f32::total_cmp);
    let rank = (at * sorted.len() as f32).ceil() as usize;
    sorted.get(rank.saturating_sub(1)).copied().unwrap_or(0.)
}

/// Resident memory, Linux only.
pub fn rss_mb() -> u64 {
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|text| text.split_whitespace().nth(1)?.parse::<u64>().ok())
        .map_or(0, |pages| pages * 4096 / 1_000_000)
}

#[cfg(test)]
mod tests {
    use super::percentile;

    #[test]
    fn median_and_p95_are_nearest_rank() {
        let samples: Vec<f32> = (1..=100).rev().map(|value| value as f32).collect();
        assert_eq!(percentile(&samples, 0.5), 50.);
        assert_eq!(percentile(&samples, 0.95), 95.);
        assert_eq!(percentile(&[5., 1., 4., 2., 3.], 0.5), 3.);
        assert_eq!(percentile(&[], 0.5), 0.);
    }
}
