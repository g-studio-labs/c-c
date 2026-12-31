//! Camera, culling and edge curves. No GPUI here: these are the rules that
//! would move to `core/`.

pub const ZOOM_MIN: f32 = 0.02;
pub const ZOOM_MAX: f32 = 8.;

pub type Point = (f32, f32);

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn intersects(&self, other: &Rect) -> bool {
        self.x < other.x + other.w && other.x < self.x + self.w && self.y < other.y + other.h && other.y < self.y + self.h
    }

    pub fn union(&self, other: &Rect) -> Rect {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        Rect { x, y, w: (self.x + self.w).max(other.x + other.w) - x, h: (self.y + self.h).max(other.y + other.h) - y }
    }

    pub fn center(&self) -> Point {
        (self.x + self.w / 2., self.y + self.h / 2.)
    }
}

/// `x`, `y` is the world point shown at the top-left of the viewport.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

impl Camera {
    pub fn to_screen(&self, world: Point) -> Point {
        ((world.0 - self.x) * self.zoom, (world.1 - self.y) * self.zoom)
    }

    pub fn to_world(&self, screen: Point) -> Point {
        (screen.0 / self.zoom + self.x, screen.1 / self.zoom + self.y)
    }

    /// Zooms keeping the world point under `screen` where it is.
    pub fn zoom_at(&mut self, screen: Point, factor: f32) {
        let anchor = self.to_world(screen);
        self.zoom = (self.zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX);
        self.x = anchor.0 - screen.0 / self.zoom;
        self.y = anchor.1 - screen.1 / self.zoom;
    }

    /// Moves the content by screen pixels.
    pub fn pan(&mut self, dx: f32, dy: f32) {
        self.x -= dx / self.zoom;
        self.y -= dy / self.zoom;
    }

    /// The camera that shows `world` centered at `center_on` with that zoom.
    pub fn centered(world: Point, zoom: f32, viewport: Point) -> Camera {
        let zoom = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        Camera { x: world.0 - viewport.0 / 2. / zoom, y: world.1 - viewport.1 / 2. / zoom, zoom }
    }

    pub fn fit(bounds: Rect, viewport: Point, margin: f32) -> Camera {
        let width = (viewport.0 - 2. * margin).max(1.) / bounds.w.max(1.);
        let height = (viewport.1 - 2. * margin).max(1.) / bounds.h.max(1.);
        Camera::centered(bounds.center(), width.min(height).min(1.), viewport)
    }

    /// The part of the world on screen.
    pub fn visible(&self, viewport: Point) -> Rect {
        Rect { x: self.x, y: self.y, w: viewport.0 / self.zoom, h: viewport.1 / self.zoom }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    pub fn parse(text: &str) -> Option<Side> {
        match text {
            "top" => Some(Side::Top),
            "right" => Some(Side::Right),
            "bottom" => Some(Side::Bottom),
            "left" => Some(Side::Left),
            _ => None,
        }
    }

    /// The sides to use when the file names none.
    pub fn facing(from: &Rect, to: &Rect) -> (Side, Side) {
        let (a, b) = (from.center(), to.center());
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        if dx.abs() >= dy.abs() {
            if dx >= 0. { (Side::Right, Side::Left) } else { (Side::Left, Side::Right) }
        } else if dy >= 0. {
            (Side::Bottom, Side::Top)
        } else {
            (Side::Top, Side::Bottom)
        }
    }

    pub fn anchor(self, rect: &Rect) -> Point {
        match self {
            Side::Top => (rect.x + rect.w / 2., rect.y),
            Side::Right => (rect.x + rect.w, rect.y + rect.h / 2.),
            Side::Bottom => (rect.x + rect.w / 2., rect.y + rect.h),
            Side::Left => (rect.x, rect.y + rect.h / 2.),
        }
    }

    /// Unit vector pointing out of the box.
    pub fn normal(self) -> Point {
        match self {
            Side::Top => (0., -1.),
            Side::Right => (1., 0.),
            Side::Bottom => (0., 1.),
            Side::Left => (-1., 0.),
        }
    }
}

/// A cubic bezier in world coordinates.
#[derive(Debug, Clone, Copy)]
pub struct Curve {
    pub start: Point,
    pub c1: Point,
    pub c2: Point,
    pub end: Point,
}

impl Curve {
    pub fn between(from: &Rect, from_side: Side, to: &Rect, to_side: Side) -> Curve {
        let (start, end) = (from_side.anchor(from), to_side.anchor(to));
        let reach = ((end.0 - start.0).hypot(end.1 - start.1) * 0.4).clamp(30., 220.);
        let out = |point: Point, side: Side| (point.0 + side.normal().0 * reach, point.1 + side.normal().1 * reach);
        Curve { start, c1: out(start, from_side), c2: out(end, to_side), end }
    }

    /// Box around the control points: always contains the curve.
    pub fn bounds(&self) -> Rect {
        let points = [self.start, self.c1, self.c2, self.end];
        let (mut min, mut max) = (self.start, self.start);
        for point in points {
            min = (min.0.min(point.0), min.1.min(point.1));
            max = (max.0.max(point.0), max.1.max(point.1));
        }
        Rect { x: min.0, y: min.1, w: (max.0 - min.0).max(1.), h: (max.1 - min.1).max(1.) }
    }

    pub fn middle(&self) -> Point {
        let at = |a: f32, b: f32, c: f32, d: f32| (a + 3. * b + 3. * c + d) / 8.;
        (at(self.start.0, self.c1.0, self.c2.0, self.end.0), at(self.start.1, self.c1.1, self.c2.1, self.end.1))
    }
}

/// Zoom snapped down to a ladder of eight steps per octave, so text reuses the
/// glyphs already rasterized. The ladder goes through 1: at 100 %, 200 % or
/// 50 % the text is at its exact size.
pub fn snap_zoom(zoom: f32) -> f32 {
    ((zoom.log2() * 8. + 1e-3).floor() / 8.).exp2()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Point, b: Point) -> bool {
        (a.0 - b.0).abs() < 1e-2 && (a.1 - b.1).abs() < 1e-2
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let mut camera = Camera { x: 40., y: -20., zoom: 0.5 };
        let under = camera.to_world((300., 200.));
        camera.zoom_at((300., 200.), 3.);
        assert!(close(camera.to_screen(under), (300., 200.)));
        assert_eq!(camera.zoom, 1.5);
        camera.zoom_at((300., 200.), 1000.);
        assert_eq!(camera.zoom, ZOOM_MAX);
        assert!(close(camera.to_screen(under), (300., 200.)));
    }

    #[test]
    fn panning_moves_the_content_by_screen_pixels() {
        let mut camera = Camera { x: 0., y: 0., zoom: 2. };
        camera.pan(10., -6.);
        assert!(close(camera.to_screen((0., 0.)), (10., -6.)));
    }

    #[test]
    fn fit_shows_everything_and_never_enlarges() {
        let bounds = Rect { x: -100., y: 50., w: 4000., h: 1000. };
        let camera = Camera::fit(bounds, (1000., 800.), 20.);
        assert!(close(camera.to_screen((bounds.x, bounds.center().1)), (20., 400.)));
        assert!(close(camera.to_screen((bounds.x + bounds.w, bounds.center().1)), (980., 400.)));
        assert_eq!(Camera::fit(Rect { x: 0., y: 0., w: 10., h: 10. }, (1000., 800.), 20.).zoom, 1.);
    }

    #[test]
    fn only_what_is_on_screen_intersects_the_visible_part() {
        let visible = Camera { x: 100., y: 100., zoom: 2. }.visible((400., 200.));
        assert_eq!(visible, Rect { x: 100., y: 100., w: 200., h: 100. });
        assert!(visible.intersects(&Rect { x: 290., y: 190., w: 50., h: 50. }));
        assert!(!visible.intersects(&Rect { x: 301., y: 100., w: 50., h: 50. }));
        assert!(!visible.intersects(&Rect { x: 100., y: 40., w: 50., h: 50. }));
    }

    #[test]
    fn a_curve_leaves_and_arrives_perpendicular_to_its_sides() {
        let from = Rect { x: 0., y: 0., w: 100., h: 50. };
        let to = Rect { x: 400., y: 200., w: 100., h: 50. };
        let curve = Curve::between(&from, Side::Right, &to, Side::Top);
        assert_eq!((curve.start, curve.end), ((100., 25.), (450., 200.)));
        assert!(curve.c1.0 > curve.start.0 && curve.c1.1 == curve.start.1);
        assert!(curve.c2.1 < curve.end.1 && curve.c2.0 == curve.end.0);
        let bounds = curve.bounds();
        let middle = curve.middle();
        assert!(bounds.intersects(&Rect { x: middle.0, y: middle.1, w: 1., h: 1. }));
    }

    #[test]
    fn snapped_zooms_are_few_never_larger_and_exact_at_100_percent() {
        for exact in [0.5, 1., 2., 4.] {
            assert!((snap_zoom(exact) - exact).abs() < 1e-4, "{exact}");
        }
        let mut seen = std::collections::BTreeSet::new();
        for step in 0..1000 {
            let zoom = 1.001 + step as f32 * 0.000998;
            let snapped = snap_zoom(zoom);
            assert!(snapped <= zoom * 1.001 && snapped > zoom / 1.1);
            seen.insert(snapped.to_bits());
        }
        assert!(seen.len() <= 8, "{}", seen.len());
    }
}
