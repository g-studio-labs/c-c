//! Ver un PDF y oír una grabación dentro de la app (command-and-control-661).
//!
//! Quien dibuja páginas (hayro) y quien decodifica audio (symphonia) es de la
//! nativa; aquí vive lo que decide: cuántas páginas se dibujan, qué zoom toca,
//! qué página se está viendo, cómo se dice una posición y cómo se pasa el audio
//! de la grabación al formato de la salida de sonido.

/// Tope de páginas que se dibujan: cada una son ~4,5 MB de píxeles. El resto
/// se abre con el programa del sistema, y la pantalla lo dice.
pub const PDF_PAGE_CAP: usize = 40;

/// Los zooms del visor de PDF, en tanto por uno. 1,0 es 96 ppp.
pub const PDF_ZOOMS: [f32; 8] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 2.5, 3.0];

/// Separación entre páginas, en píxeles lógicos.
pub const PDF_PAGE_GAP: f32 = 12.;

/// Si el nombre es el de un PDF.
pub fn is_pdf(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("pdf"))
}

/// Cuántas páginas se dibujan de las que tiene el fichero.
pub fn pdf_pages_shown(total: usize) -> usize {
    total.min(PDF_PAGE_CAP)
}

/// El zoom siguiente (`by` > 0) o el anterior (`by` < 0), sin salirse de la
/// lista. Un zoom que no está en la lista se sustituye por el más cercano.
pub fn pdf_zoom_step(current: f32, by: i32) -> f32 {
    let at = PDF_ZOOMS.iter().enumerate().min_by(|(_, a), (_, b)| (*a - current).abs().total_cmp(&(*b - current).abs())).map_or(2, |(at, _)| at);
    let to = (at as i32 + by.signum()).clamp(0, PDF_ZOOMS.len() as i32 - 1) as usize;
    PDF_ZOOMS[to]
}

/// Dónde empieza la página `page` (desde 0), con la altura de cada una y la
/// separación entre ellas.
pub fn pdf_page_top(heights: &[f32], page: usize) -> f32 {
    heights.iter().take(page).map(|height| height + PDF_PAGE_GAP).sum()
}

/// La página que se está viendo (desde 0), dado cuánto se ha deslizado: la
/// última que ya empezó a la altura de un tercio de lo que se ve. Sin páginas,
/// 0.
pub fn pdf_current_page(heights: &[f32], scrolled: f32, viewport: f32) -> usize {
    let line = scrolled.max(0.) + viewport / 3.;
    let mut top = 0.;
    for (at, height) in heights.iter().enumerate() {
        let bottom = top + height + PDF_PAGE_GAP;
        if line < bottom {
            return at;
        }
        top = bottom;
    }
    heights.len().saturating_sub(1)
}

/// Una posición para leerla: `m:ss`, o `h:mm:ss` desde la hora.
pub fn clock(ms: u64) -> String {
    let total = ms / 1000;
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// A qué milisegundo lleva soltar la barra en `fraction` (0 a 1) de su largo.
pub fn seek_target(fraction: f32, duration_ms: u64) -> u64 {
    (fraction.clamp(0., 1.) as f64 * duration_ms as f64).round() as u64
}

/// Cuánta parte de la grabación va oída (0 a 1); 0 si no se sabe lo que dura.
pub fn progress(position_ms: u64, duration_ms: u64) -> f32 {
    if duration_ms == 0 {
        0.
    } else {
        (position_ms as f64 / duration_ms as f64).clamp(0., 1.) as f32
    }
}

/// Audio de cualquier número de canales a estéreo intercalado. Un canal suena
/// igual por los dos lados; con más de dos, los dos primeros (la mezcla de una
/// llamada va en ellos).
pub fn to_stereo(interleaved: &[f32], channels: usize, out: &mut Vec<f32>) {
    match channels {
        0 => {}
        1 => out.extend(interleaved.iter().flat_map(|sample| [*sample, *sample])),
        2 => out.extend_from_slice(interleaved),
        n => out.extend(interleaved.chunks_exact(n).flat_map(|frame| [frame[0], frame[1]])),
    }
}

/// Cambia la frecuencia del audio estéreo por interpolación lineal, de a
/// trozos: recuerda dónde se quedó, así que el resultado de trocear es el mismo
/// que el de pasarlo entero. Basta para oír una reunión; no es de estudio.
#[derive(Debug, Clone)]
pub struct Resampler {
    step: f64,
    position: f64,
    last: [f32; 2],
}

impl Resampler {
    pub fn new(from_rate: u32, to_rate: u32) -> Self {
        Self { step: from_rate as f64 / to_rate.max(1) as f64, position: 0., last: [0.; 2] }
    }

    /// El siguiente trozo, estéreo intercalado, ya a la frecuencia nueva.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let frames = input.len() / 2;
        if frames == 0 {
            return;
        }
        if self.step == 1. {
            out.extend_from_slice(&input[..frames * 2]);
            return;
        }
        let frame = |at: isize, side: usize, last: [f32; 2]| if at < 0 { last[side] } else { input[at as usize * 2 + side] };
        while self.position < (frames - 1) as f64 {
            let at = self.position.floor();
            let fraction = (self.position - at) as f32;
            let at = at as isize;
            for side in 0..2 {
                let (a, b) = (frame(at, side, self.last), frame(at + 1, side, self.last));
                out.push(a + (b - a) * fraction);
            }
            self.position += self.step;
        }
        self.position -= frames as f64;
        self.last = [input[(frames - 1) * 2], input[(frames - 1) * 2 + 1]];
    }

    /// Olvida lo anterior: tras saltar a otro punto del fichero.
    pub fn reset(&mut self) {
        self.position = 0.;
        self.last = [0.; 2];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sólo `.pdf` es un PDF, sin mirar mayúsculas.
    ///
    /// Roturas que atrapa: mirar si el nombre *contiene* «pdf»; distinguir
    /// mayúsculas; un nombre sin extensión.
    #[test]
    fn only_a_pdf_extension_makes_a_pdf() {
        assert!(is_pdf("plan.pdf"));
        assert!(is_pdf("PLAN.PDF"));
        assert!(is_pdf("v1.2.final.Pdf"));
        assert!(!is_pdf("pdf"));
        assert!(!is_pdf("plan.pdf.png"));
        assert!(!is_pdf("planpdf"));
        assert!(!is_pdf("foto.png"));
    }

    /// El zoom recorre la lista y se queda en los extremos.
    ///
    /// Roturas que atrapa: pasarse del último; un zoom fuera de lista que
    /// salte dos pasos; que alejar acerque.
    #[test]
    fn zoom_steps_along_the_list_and_stops_at_the_ends() {
        assert_eq!(pdf_zoom_step(1.0, 1), 1.25);
        assert_eq!(pdf_zoom_step(1.0, -1), 0.75);
        assert_eq!(pdf_zoom_step(3.0, 1), 3.0);
        assert_eq!(pdf_zoom_step(0.5, -1), 0.5);
        assert_eq!(pdf_zoom_step(1.1, 1), 1.25, "1,1 es un 1,0 que se acerca un paso");
        assert_eq!(pdf_zoom_step(1.0, 0), 1.0);
    }

    /// Qué página se ve según lo deslizado, y dónde empieza cada una.
    ///
    /// Roturas que atrapa: olvidar la separación entre páginas; contar la
    /// página por su arriba y no por un tercio de lo que se ve; pasarse de la
    /// última; salirse por arriba con un desplazamiento negativo.
    #[test]
    fn the_current_page_follows_the_scroll() {
        let heights = [100., 100., 100.];
        assert_eq!(pdf_page_top(&heights, 0), 0.);
        assert_eq!(pdf_page_top(&heights, 2), 2. * (100. + PDF_PAGE_GAP));
        assert_eq!(pdf_current_page(&heights, 0., 90.), 0);
        assert_eq!(pdf_current_page(&heights, -50., 90.), 0, "rebotar arriba no da una página antes de la primera");
        let second = pdf_page_top(&heights, 1);
        assert_eq!(pdf_current_page(&heights, second - 31., 90.), 0, "falta un poco para que la segunda llegue al tercio");
        assert_eq!(pdf_current_page(&heights, second - 29., 90.), 1);
        assert_eq!(pdf_current_page(&heights, 10_000., 90.), 2);
        assert_eq!(pdf_current_page(&[], 0., 90.), 0);
    }

    /// Sólo se dibujan hasta el tope.
    ///
    /// Roturas que atrapa: quitar el tope; contar de menos un PDF corto.
    #[test]
    fn pages_are_capped() {
        assert_eq!(pdf_pages_shown(3), 3);
        assert_eq!(pdf_pages_shown(PDF_PAGE_CAP + 50), PDF_PAGE_CAP);
    }

    /// Una posición se lee `m:ss` y, desde la hora, `h:mm:ss`.
    ///
    /// Roturas que atrapa: perder el cero de los segundos; contar los minutos
    /// pasados de 60 sin horas; redondear hacia arriba un segundo que no ha
    /// pasado.
    #[test]
    fn a_position_reads_as_a_clock() {
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(5_999), "0:05");
        assert_eq!(clock(65_000), "1:05");
        assert_eq!(clock(3_599_000), "59:59");
        assert_eq!(clock(3_600_000), "1:00:00");
        assert_eq!(clock(7_325_000), "2:02:05");
    }

    /// La barra: de fracción a milisegundo, y el progreso al revés.
    ///
    /// Roturas que atrapa: no acotar una fracción fuera de [0, 1]; dividir por
    /// cero con una duración que no se sabe.
    #[test]
    fn the_bar_maps_to_milliseconds_and_back() {
        assert_eq!(seek_target(0.5, 60_000), 30_000);
        assert_eq!(seek_target(1.7, 60_000), 60_000);
        assert_eq!(seek_target(-0.2, 60_000), 0);
        assert_eq!(progress(15_000, 60_000), 0.25);
        assert_eq!(progress(90_000, 60_000), 1.0);
        assert_eq!(progress(5, 0), 0.);
    }

    /// Mono se duplica, estéreo se queda y de más canales valen los dos primeros.
    ///
    /// Roturas que atrapa: dejar el mono por un solo lado; mezclar los canales
    /// de más en vez de ignorarlos; no cuadrar el trozo con un número de
    /// canales que no divide las muestras.
    #[test]
    fn any_channel_count_becomes_stereo() {
        let mut out = Vec::new();
        to_stereo(&[1., 2., 3.], 1, &mut out);
        assert_eq!(out, [1., 1., 2., 2., 3., 3.]);
        out.clear();
        to_stereo(&[1., 2., 3., 4.], 2, &mut out);
        assert_eq!(out, [1., 2., 3., 4.]);
        out.clear();
        to_stereo(&[1., 2., 9., 9., 3., 4., 9., 9.], 4, &mut out);
        assert_eq!(out, [1., 2., 3., 4.]);
        out.clear();
        to_stereo(&[1., 2., 9., 3.], 3, &mut out);
        assert_eq!(out, [1., 2.], "la muestra suelta del final no es un cuadro");
    }

    fn ramp(frames: usize) -> Vec<f32> {
        (0..frames).flat_map(|at| [at as f32, -(at as f32)]).collect()
    }

    /// A la misma frecuencia, el audio pasa tal cual.
    ///
    /// Rotura que atrapa: tocar muestras (o perder un cuadro) cuando no hay
    /// nada que cambiar.
    #[test]
    fn the_same_rate_changes_nothing() {
        let mut resampler = Resampler::new(48_000, 48_000);
        let mut out = Vec::new();
        resampler.process(&ramp(10), &mut out);
        assert_eq!(out, ramp(10));
    }

    /// Subir de 24 a 48 kHz dobla los cuadros e interpola entre vecinos.
    ///
    /// Roturas que atrapa: no interpolar (repetir muestras); el paso al revés
    /// (bajar al subir); mezclar los dos lados.
    #[test]
    fn doubling_the_rate_interpolates() {
        let mut resampler = Resampler::new(24_000, 48_000);
        let mut out = Vec::new();
        resampler.process(&ramp(4), &mut out);
        assert_eq!(out, [0., 0., 0.5, -0.5, 1., -1., 1.5, -1.5, 2., -2., 2.5, -2.5]);
    }

    /// Bajar la frecuencia da menos cuadros.
    ///
    /// Rotura que atrapa: un paso que no es el cociente de las frecuencias.
    #[test]
    fn halving_the_rate_halves_the_frames() {
        let mut resampler = Resampler::new(48_000, 24_000);
        let mut out = Vec::new();
        resampler.process(&ramp(100), &mut out);
        assert!((out.len() as i64 / 2 - 50).abs() <= 1, "{}", out.len() / 2);
        assert_eq!(&out[..4], [0., 0., 2., -2.]);
    }

    /// Trocear el audio da lo mismo que pasarlo entero: no hay un salto en cada
    /// frontera entre trozos.
    ///
    /// Roturas que atrapa: perder `last` (el primer cuadro de cada trozo sale
    /// de un cero); no restar los cuadros del trozo a la posición.
    #[test]
    fn chunking_is_the_same_as_one_pass() {
        let whole = ramp(1000);
        let mut one = Resampler::new(44_100, 48_000);
        let mut expected = Vec::new();
        one.process(&whole, &mut expected);

        let mut chunked = Resampler::new(44_100, 48_000);
        let mut got = Vec::new();
        for chunk in whole.chunks(2 * 37) {
            chunked.process(chunk, &mut got);
        }
        // Cada frontera de trozo puede dejar un cuadro por salir: se compara
        // lo que sale en común.
        let common = got.len().min(expected.len()) - 4;
        for at in 0..common {
            assert!((got[at] - expected[at]).abs() < 1e-3, "muestra {at}: {} contra {}", got[at], expected[at]);
        }
        assert!(got.len() + 8 >= expected.len(), "{} contra {}", got.len(), expected.len());
    }
}
