//! El zoom del visor de imágenes: una sola lógica para todas las apps que
//! enseñan una imagen a pantalla completa (chats, tareas, multimedia).
//!
//! Aquí van los números y las reglas: hasta dónde se acerca, hacia dónde, qué
//! parte de la imagen no se puede dejar de ver, qué hace cada tecla y si una
//! flecha mueve la imagen o pasa a la siguiente. La vista sólo mide, pinta y
//! traduce eventos.
//!
//! Las coordenadas son en píxeles de pantalla y **relativas al centro del
//! escenario** (la zona donde se ve la imagen): el cursor en el centro es
//! `(0, 0)`, y `pan` es cuánto está corrido el centro de la imagen.

/// Lo más que se acerca, en veces el tamaño original (1000 %). Lo pidió José:
/// «más vale que sobre que falte».
pub const ZOOM_MAX: f32 = 10.;

/// Cuánto sube o baja una pulsación de `+` o `−`, o un clic de los botones.
pub const ZOOM_STEP: f32 = 1.5;

/// Qué parte del escenario recorre una flecha con la imagen ampliada.
pub const ARROW_PAN: f32 = 0.25;

/// Cuánto zoom da cada píxel de rueda: `exp(píxeles × esto)`. Cien píxeles
/// (un clic de rueda típico) son ×1,35.
const WHEEL_RATE: f32 = 0.003;

/// Una «línea» de rueda, en píxeles, para las ruedas que cuentan líneas.
pub const WHEEL_LINE_PIXELS: f32 = 40.;

/// Cuando el tamaño de la imagen y el del encaje difieren menos que esto, se
/// da por encajada (los decimales de acercar y alejar no la sacan de ahí).
const FIT_EPSILON: f32 = 1e-3;

/// Las medidas con las que se razona: lo que hay no lo decide el zoom.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// El escenario (la ventana entera): ancho y alto.
    pub stage: (f32, f32),
    /// La imagen en su tamaño original.
    pub image: (f32, f32),
    /// Lo que se deja libre a cada lado al encajar (la barra, las flechas).
    pub margin: (f32, f32),
}

impl Frame {
    /// La escala que la deja entera y sin deformar, sin pasar de su tamaño
    /// original: una imagen pequeña no se estira.
    pub fn fit_scale(&self) -> f32 {
        let (iw, ih) = (self.image.0.max(1.), self.image.1.max(1.));
        let width = (self.stage.0 - 2. * self.margin.0).max(1.);
        let height = (self.stage.1 - 2. * self.margin.1).max(1.);
        (width / iw).min(height / ih).min(1.)
    }

    /// La escala a la que lleva un doble clic desde «cabe»: el 100 %, o, si
    /// ya cabe a 100 % (una imagen pequeña), cuatro veces eso.
    fn zoomed_scale(&self) -> f32 {
        let fit = self.fit_scale();
        if fit < 1. - FIT_EPSILON {
            1.
        } else {
            4.
        }
    }
}

/// Qué hace una flecha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrowResult {
    /// Mueve la imagen ampliada: ya está hecho.
    Panned,
    /// Pasa a la imagen anterior (−1) o siguiente (1): lo hace quien tiene
    /// la lista.
    Step(i32),
}

/// Una tecla del zoom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoomKey {
    In,
    Out,
    Fit,
}

impl ZoomKey {
    /// La tecla de una pulsación (`keystroke.key`, o el carácter que escribe),
    /// si es del zoom: `+` o `=` (la misma tecla sin mayúsculas), `-`, `0`.
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "+" | "=" | "plus" | "add" => Some(Self::In),
            "-" | "_" | "minus" | "subtract" => Some(Self::Out),
            "0" => Some(Self::Fit),
            _ => None,
        }
    }
}

/// Dónde está el zoom de la imagen que se ve.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ImageZoom {
    /// `None`: encajada, sea cual sea el tamaño de la ventana. `Some`: la
    /// escala a la que se ve.
    scale: Option<f32>,
    pan: (f32, f32),
}

impl ImageZoom {
    /// Vuelve a encajar (al cambiar de imagen, o con `0`).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn is_fitted(&self) -> bool {
        self.scale.is_none()
    }

    /// La escala a la que se ve ahora.
    pub fn scale(&self, frame: &Frame) -> f32 {
        self.scale.unwrap_or_else(|| frame.fit_scale())
    }

    /// El porcentaje que enseña la barra: 100 es el tamaño original.
    pub fn percent(&self, frame: &Frame) -> u32 {
        (self.scale(frame) * 100.).round() as u32
    }

    /// Cuánto está corrida la imagen, ya dentro de lo que se permite.
    pub fn pan(&self, frame: &Frame) -> (f32, f32) {
        clamp_pan(self.pan, self.scale(frame), frame)
    }

    /// Dónde cae la esquina de arriba a la izquierda de la imagen en el
    /// escenario, y su tamaño: lo que la vista pinta.
    pub fn placement(&self, frame: &Frame) -> ((f32, f32), (f32, f32)) {
        let scale = self.scale(frame);
        let size = (frame.image.0.max(1.) * scale, frame.image.1.max(1.) * scale);
        let pan = self.pan(frame);
        ((frame.stage.0 / 2. + pan.0 - size.0 / 2., frame.stage.1 / 2. + pan.1 - size.1 / 2.), size)
    }

    /// Fija la escala dejando quieto el punto de la imagen que hay bajo
    /// `cursor` (relativo al centro del escenario). Se queda entre «cabe» y
    /// [`ZOOM_MAX`]; si cae en «cabe», queda encajada.
    pub fn zoom_to(&mut self, frame: &Frame, to: f32, cursor: (f32, f32)) {
        let fit = frame.fit_scale();
        let now = self.scale(frame);
        let to = if to.is_finite() { to.min(ZOOM_MAX.max(fit)) } else { now };
        if to <= fit + FIT_EPSILON {
            self.reset();
            return;
        }
        let ratio = to / now;
        let pan = self.pan(frame);
        // El punto de la imagen bajo el cursor es el mismo antes y después:
        // cursor − pan crece con la escala.
        let moved = (cursor.0 - (cursor.0 - pan.0) * ratio, cursor.1 - (cursor.1 - pan.1) * ratio);
        self.scale = Some(to);
        self.pan = clamp_pan(moved, to, frame);
    }

    /// Acerca (`factor` > 1) o aleja (< 1) hacia `cursor`.
    pub fn zoom_by(&mut self, frame: &Frame, factor: f32, cursor: (f32, f32)) {
        self.zoom_to(frame, self.scale(frame) * factor, cursor);
    }

    /// La rueda: `pixels` > 0 es girar hacia arriba (acercar), como en
    /// cualquier visor. El pellizco del touchpad llega como rueda con Ctrl
    /// en Linux y Windows, y como gesto (`pinch`) en macOS.
    pub fn wheel(&mut self, frame: &Frame, pixels: f32, cursor: (f32, f32)) {
        self.zoom_by(frame, wheel_factor(pixels), cursor);
    }

    /// El pellizco: `delta` es la variación relativa (0,1 = un 10 % más).
    pub fn pinch(&mut self, frame: &Frame, delta: f32, cursor: (f32, f32)) {
        if delta.is_finite() && delta > -1. {
            self.zoom_by(frame, 1. + delta, cursor);
        }
    }

    /// Doble clic: de «cabe» al 100 %, y de cualquier otro zoom a «cabe».
    /// Con el cursor quieto sobre el mismo punto.
    pub fn toggle(&mut self, frame: &Frame, cursor: (f32, f32)) {
        if self.is_fitted() {
            self.zoom_to(frame, frame.zoomed_scale(), cursor);
        } else {
            self.reset();
        }
    }

    /// Una tecla del zoom, hacia el centro. Devuelve si cambió algo.
    pub fn key(&mut self, frame: &Frame, key: ZoomKey) -> bool {
        let before = *self;
        match key {
            ZoomKey::In => self.zoom_by(frame, ZOOM_STEP, (0., 0.)),
            ZoomKey::Out => self.zoom_by(frame, 1. / ZOOM_STEP, (0., 0.)),
            ZoomKey::Fit => self.reset(),
        }
        *self != before
    }

    /// Arrastrar: mueve la imagen lo que se movió el ratón, sin perder de
    /// vista sus bordes. Encajada, no hay nada que mover.
    pub fn drag(&mut self, frame: &Frame, dx: f32, dy: f32) {
        // Encajada, `clamp_pan` la deja centrada: no hay nada que mover.
        let pan = self.pan(frame);
        self.pan = clamp_pan((pan.0 + dx, pan.1 + dy), self.scale(frame), frame);
    }

    /// Una flecha (`dx`, `dy` ∈ {−1, 0, 1}: hacia dónde se mueve la vista):
    /// con zoom mueve la imagen y se queda ahí; encajada pasa de imagen
    /// (izquierda/arriba, la anterior; derecha/abajo, la siguiente).
    ///
    /// Con zoom pero sin que haya más imagen en esa dirección (ya se ve el
    /// borde) también pasa: de otro modo con zoom no se podría llegar a la
    /// siguiente sin volver a encajar.
    pub fn arrow(&mut self, frame: &Frame, dx: i32, dy: i32) -> ArrowResult {
        let step = if dx < 0 || dy < 0 { -1 } else { 1 };
        // Encajada, la imagen cabe y no hay a dónde moverla: pasa.
        let before = self.pan(frame);
        // La imagen se mueve al revés de la vista: ir a la derecha enseña lo
        // que hay a la derecha, o sea, corre la imagen a la izquierda.
        let pan = (before.0 - dx as f32 * ARROW_PAN * frame.stage.0, before.1 - dy as f32 * ARROW_PAN * frame.stage.1);
        let pan = clamp_pan(pan, self.scale(frame), frame);
        if pan == before {
            return ArrowResult::Step(step);
        }
        self.pan = pan;
        ArrowResult::Panned
    }
}

/// El factor de zoom de una vuelta de rueda de `pixels` píxeles.
pub fn wheel_factor(pixels: f32) -> f32 {
    if pixels.is_finite() {
        (pixels * WHEEL_RATE).exp()
    } else {
        1.
    }
}

/// Deja `pan` donde los bordes de la imagen no se pierden: si en un eje la
/// imagen cabe en el escenario, centrada; si no, nunca más allá de que su
/// borde toque el del escenario.
fn clamp_pan(pan: (f32, f32), scale: f32, frame: &Frame) -> (f32, f32) {
    let axis = |pan: f32, image: f32, stage: f32| {
        let size = image.max(1.) * scale;
        if size <= stage {
            0.
        } else {
            let room = (size - stage) / 2.;
            pan.clamp(-room, room)
        }
    };
    (axis(pan.0, frame.image.0, frame.stage.0), axis(pan.1, frame.image.1, frame.stage.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un monitor vertical (1080×1920) con una captura horizontal grande, el
    /// caso de José: no cabe, y hay que poder leerla.
    fn frame() -> Frame {
        Frame { stage: (1080., 1920.), image: (3840., 1080.), margin: (96., 72.) }
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn fits_without_stretching_and_leaves_the_margins() {
        let frame = frame();
        // Manda el ancho: (1080 − 192) / 3840.
        assert!(near(frame.fit_scale(), 888. / 3840.));
        // Una pequeña no se estira.
        let small = Frame { image: (100., 50.), ..frame };
        assert_eq!(small.fit_scale(), 1.);
        // Una ventana minúscula no da cero ni negativo.
        assert!(Frame { stage: (10., 10.), ..frame }.fit_scale() > 0.);
    }

    #[test]
    fn it_starts_fitted_and_reports_its_percent() {
        let frame = frame();
        let zoom = ImageZoom::default();
        assert!(zoom.is_fitted());
        assert_eq!(zoom.percent(&frame), 23);
        assert_eq!(zoom.pan(&frame), (0., 0.));
    }

    #[test]
    fn the_range_goes_from_fit_to_ten_times_the_original() {
        let frame = frame();
        let mut zoom = ImageZoom::default();
        zoom.zoom_to(&frame, 1000., (0., 0.));
        assert_eq!(zoom.scale(&frame), ZOOM_MAX, "el techo es 10×, por encima del 100 %");
        assert_eq!(zoom.percent(&frame), 1000);
        zoom.zoom_to(&frame, 0.0001, (0., 0.));
        assert!(zoom.is_fitted(), "el suelo es «cabe», y ahí queda encajada");
        zoom.zoom_to(&frame, f32::NAN, (0., 0.));
        assert!(zoom.is_fitted(), "un número roto no cambia nada");
        // Alejando con la rueda se llega a «cabe» y se queda.
        zoom.zoom_to(&frame, 2., (0., 0.));
        for _ in 0..40 {
            zoom.wheel(&frame, -100., (10., 10.));
        }
        assert!(zoom.is_fitted());
        // Una imagen pequeña también llega a 10×.
        let small = Frame { image: (100., 50.), ..frame };
        let mut zoom = ImageZoom::default();
        zoom.zoom_to(&small, 50., (0., 0.));
        assert_eq!(zoom.scale(&small), 10.);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_cursor() {
        let frame = frame();
        let mut zoom = ImageZoom::default();
        zoom.zoom_to(&frame, 1., (0., 0.));
        // Un punto de la imagen bajo el cursor, antes…
        // (En vertical la imagen cabe y queda centrada: ahí no hay qué sostener.)
        let cursor = (300., 0.);
        let under = |zoom: &ImageZoom| {
            let ((left, top), _) = zoom.placement(&frame);
            let scale = zoom.scale(&frame);
            ((cursor.0 + frame.stage.0 / 2. - left) / scale, (cursor.1 + frame.stage.1 / 2. - top) / scale)
        };
        let before = under(&zoom);
        zoom.zoom_by(&frame, 2., cursor);
        let after = under(&zoom);
        assert!(near(before.0, after.0) && near(before.1, after.1), "{before:?} {after:?}");
        assert!(near(zoom.scale(&frame), 2.));
        // Y si el zoom sale hacia donde no hay más imagen, el encuadre manda
        // sobre el cursor: nunca deja un borde dentro del escenario.
        let mut edge = ImageZoom::default();
        edge.zoom_to(&frame, 1., (0., 0.));
        edge.zoom_by(&frame, 3., (-540., 0.));
        let ((left, _), size) = edge.placement(&frame);
        assert!(left <= 0.001 && left + size.0 >= frame.stage.0 - 0.001);
    }

    #[test]
    fn zooming_toward_the_cursor_is_not_zooming_toward_the_center() {
        // Mutante: ignorar el cursor. Acercar con el cursor a la izquierda
        // tiene que enseñar más de la izquierda que acercar al centro.
        let frame = frame();
        let (mut left, mut center) = (ImageZoom::default(), ImageZoom::default());
        left.zoom_to(&frame, 1., (0., 0.));
        center.zoom_to(&frame, 1., (0., 0.));
        left.zoom_by(&frame, 2., (-400., 0.));
        center.zoom_by(&frame, 2., (0., 0.));
        assert!(left.pan(&frame).0 > center.pan(&frame).0);
    }

    #[test]
    fn the_edges_of_the_image_never_leave_the_view() {
        let frame = frame();
        let mut zoom = ImageZoom::default();
        zoom.zoom_to(&frame, 1., (0., 0.));
        // 3840 de ancho en 1080: sobran 1380 a cada lado. De alto, 1080 en
        // 1920: cabe, y se queda centrada.
        zoom.drag(&frame, 99999., 99999.);
        assert_eq!(zoom.pan(&frame), (1380., 0.));
        zoom.drag(&frame, -99999., -99999.);
        assert_eq!(zoom.pan(&frame), (-1380., 0.));
        let ((left, top), size) = zoom.placement(&frame);
        assert!(near(left + size.0, 1080.));
        assert!(near(top, (1920. - 1080.) / 2.));
        // Otra ventana, otro límite: se mide al momento, no se guarda.
        let wide = Frame { stage: (2000., 1920.), ..frame };
        assert_eq!(zoom.pan(&wide), (-920., 0.));
    }

    #[test]
    fn a_fitted_image_does_not_move_when_dragged() {
        let frame = frame();
        let mut zoom = ImageZoom::default();
        zoom.drag(&frame, 50., 50.);
        assert!(zoom.is_fitted());
        assert_eq!(zoom.pan(&frame), (0., 0.));
        // Y la ventana puede cambiar de tamaño sin que deje de estar encajada.
        let other = Frame { stage: (800., 600.), ..frame };
        assert!(near(zoom.scale(&other), (800. - 192.) / 3840.));
    }

    #[test]
    fn double_click_goes_to_one_hundred_percent_and_back() {
        let frame = frame();
        let mut zoom = ImageZoom::default();
        zoom.toggle(&frame, (200., 0.));
        assert_eq!(zoom.percent(&frame), 100);
        zoom.toggle(&frame, (200., 0.));
        assert!(zoom.is_fitted());
        // Una imagen que ya cabe a 100 % no se queda igual: se acerca.
        let small = Frame { image: (100., 50.), ..frame };
        let mut zoom = ImageZoom::default();
        zoom.toggle(&small, (0., 0.));
        assert_eq!(zoom.percent(&small), 400);
        // Desde un zoom cualquiera, vuelve a «cabe».
        let mut zoom = ImageZoom::default();
        zoom.zoom_to(&frame, 3., (0., 0.));
        zoom.toggle(&frame, (0., 0.));
        assert!(zoom.is_fitted());
    }

    #[test]
    fn each_key_does_one_thing() {
        let frame = frame();
        assert_eq!(ZoomKey::from_key("+"), Some(ZoomKey::In));
        assert_eq!(ZoomKey::from_key("="), Some(ZoomKey::In));
        assert_eq!(ZoomKey::from_key("-"), Some(ZoomKey::Out));
        assert_eq!(ZoomKey::from_key("0"), Some(ZoomKey::Fit));
        assert_eq!(ZoomKey::from_key("a"), None);
        assert_eq!(ZoomKey::from_key("left"), None);

        let mut zoom = ImageZoom::default();
        let fit = zoom.scale(&frame);
        assert!(zoom.key(&frame, ZoomKey::In));
        assert!(near(zoom.scale(&frame), fit * ZOOM_STEP));
        assert!(zoom.key(&frame, ZoomKey::In));
        assert!(near(zoom.scale(&frame), fit * ZOOM_STEP * ZOOM_STEP));
        assert!(zoom.key(&frame, ZoomKey::Out));
        assert!(near(zoom.scale(&frame), fit * ZOOM_STEP));
        assert!(zoom.key(&frame, ZoomKey::Fit));
        assert!(zoom.is_fitted());
        assert!(!zoom.key(&frame, ZoomKey::Fit), "ya estaba encajada");
        assert!(!zoom.key(&frame, ZoomKey::Out), "no baja de «cabe»");
        // Arriba del todo, `+` no cambia nada.
        zoom.zoom_to(&frame, ZOOM_MAX, (0., 0.));
        assert!(!zoom.key(&frame, ZoomKey::In));
    }

    #[test]
    fn the_wheel_goes_in_when_turned_up_and_out_when_turned_down() {
        assert!(wheel_factor(100.) > 1.);
        assert!(wheel_factor(-100.) < 1.);
        assert!(near(wheel_factor(100.) * wheel_factor(-100.), 1.));
        assert_eq!(wheel_factor(f32::NAN), 1.);
        let frame = frame();
        let mut zoom = ImageZoom::default();
        zoom.wheel(&frame, 100., (0., 0.));
        assert!(zoom.scale(&frame) > frame.fit_scale());
        let mut zoom = ImageZoom::default();
        zoom.pinch(&frame, 0.5, (0., 0.));
        assert!(near(zoom.scale(&frame), frame.fit_scale() * 1.5));
        zoom.pinch(&frame, f32::NAN, (0., 0.));
        zoom.pinch(&frame, -1.5, (0., 0.));
        assert!(near(zoom.scale(&frame), frame.fit_scale() * 1.5), "un pellizco roto no hace nada");
    }

    #[test]
    fn arrows_pass_when_fitted_and_move_when_zoomed() {
        let frame = frame();
        let mut zoom = ImageZoom::default();
        assert_eq!(zoom.arrow(&frame, -1, 0), ArrowResult::Step(-1));
        assert_eq!(zoom.arrow(&frame, 1, 0), ArrowResult::Step(1));
        assert!(zoom.is_fitted());

        zoom.zoom_to(&frame, 1., (0., 0.));
        // Con zoom, mueve la imagen: derecha enseña lo de la derecha.
        assert_eq!(zoom.arrow(&frame, 1, 0), ArrowResult::Panned);
        assert!(near(zoom.pan(&frame).0, -0.25 * 1080.));
        assert_eq!(zoom.arrow(&frame, -1, 0), ArrowResult::Panned);
        assert!(near(zoom.pan(&frame).0, 0.));
        // Y el zoom sigue ahí: pasar de imagen es de «cabe».
        assert!(!zoom.is_fitted());
    }

    #[test]
    fn a_zoomed_arrow_at_the_edge_passes_to_the_next_picture() {
        let frame = frame();
        let mut zoom = ImageZoom::default();
        zoom.zoom_to(&frame, 1., (0., 0.));
        zoom.drag(&frame, 99999., 0.);
        // Ya se ve el borde izquierdo: otra flecha a la izquierda no mueve
        // nada, así que pasa a la anterior.
        assert_eq!(zoom.arrow(&frame, -1, 0), ArrowResult::Step(-1));
        // A la derecha todavía hay imagen.
        assert_eq!(zoom.arrow(&frame, 1, 0), ArrowResult::Panned);
        // Arriba o abajo con la imagen centrada en vertical (cabe): pasa.
        assert_eq!(zoom.arrow(&frame, 0, 1), ArrowResult::Step(1));
        assert_eq!(zoom.arrow(&frame, 0, -1), ArrowResult::Step(-1));
    }

    #[test]
    fn a_panned_zoom_is_reset_by_reset_and_keeps_nothing() {
        let frame = frame();
        let mut zoom = ImageZoom::default();
        zoom.zoom_to(&frame, 2., (100., 100.));
        zoom.drag(&frame, 10., 10.);
        zoom.reset();
        assert_eq!(zoom, ImageZoom::default());
    }
}
