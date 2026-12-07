//! La vista previa de un PDF dentro de la app (command-and-control-661): las
//! páginas una debajo de otra sobre toda la ventana, con zoom, contador y
//! «Abrir con tu sistema» para lo que un visor no hace (imprimir, rellenar).
//!
//! Las páginas las dibuja hayro (Rust puro, en CPU) en un hilo aparte, de a
//! cuatro, para que la primera salga pronto. Hasta [`PDF_PAGE_CAP`] páginas: lo
//! que pasa de ahí se dice y se abre fuera. Qué zoom toca, qué página se está
//! viendo y cuánto dibujar lo decide el core (`cac_core::playback`).
//!
//! Se abre desde `files::open_document`, que es por donde pasan todos los
//! adjuntos que se bajan para verlos; la ventana (`Shell`) lo pinta.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cac_core::playback::{pdf_current_page, pdf_page_top, pdf_pages_shown, pdf_zoom_step, PDF_PAGE_CAP, PDF_PAGE_GAP};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::files;
use crate::lang::{locale, tr};
use crate::theme::Leading as _;

/// A cuánto se dibuja cada página respecto a 72 ppp. 1,5 da un A4 de unos
/// 890×1260 píxeles (4,5 MB).
const RENDER_SCALE: f32 = 1.5;
/// De 72 ppp (el punto del PDF) a 96 (el píxel lógico): el zoom 100 %.
const POINT_TO_PIXEL: f32 = 96. / 72.;
/// Cuántas páginas se dibujan por tanda.
const BATCH: usize = 4;

/// Una página ya dibujada.
struct Page {
    image: Arc<RenderImage>,
    /// Lo que mide en píxeles lógicos al 100 %.
    size: (f32, f32),
}

/// Una página recién dibujada, antes de ser imagen: el PNG y su medida.
pub(crate) struct Drawn {
    pub points: (f32, f32),
    pub png: Vec<u8>,
}

/// Lo que dio una tanda: cuántas páginas tiene el fichero y las dibujadas.
pub(crate) struct Batch {
    pub total: usize,
    pub pages: Vec<Drawn>,
}

/// Dibuja las páginas `from..to` (acotadas al fichero). `Err` si el fichero no
/// es un PDF que se pueda leer; un fallo dibujando también lo es, porque la
/// biblioteca puede entrar en pánico con un fichero roto.
pub(crate) fn draw_pages(data: Arc<Vec<u8>>, from: usize, to: usize) -> Result<Batch, String> {
    std::panic::catch_unwind(move || {
        let pdf = hayro::hayro_syntax::Pdf::new(data).map_err(|error| format!("{error:?}"))?;
        let pages = pdf.pages();
        let total = pages.len();
        let cache = hayro::RenderCache::new();
        let interpreter = hayro::hayro_interpret::InterpreterSettings::default();
        let render = hayro::RenderSettings::default();
        let settings = hayro::PixmapSettings { x_scale: RENDER_SCALE, y_scale: RENDER_SCALE, bg_color: hayro::vello_cpu::color::palette::css::WHITE };
        let mut drawn = Vec::new();
        for page in pages.iter().skip(from).take(to.saturating_sub(from)) {
            let points = page.render_dimensions();
            let pixmap = hayro::render(page, &cache, &interpreter, &render, &settings);
            let png = pixmap.into_png().map_err(|error| error.to_string())?;
            drawn.push(Drawn { points, png });
        }
        Ok(Batch { total, pages: drawn })
    })
    .map_err(|_| "the PDF renderer stopped on this file".to_string())?
}

/// Se cerró el visor.
pub(crate) struct Closed;

impl EventEmitter<Closed> for PdfPreview {}

enum Load {
    Reading,
    Failed,
    Ready,
}

pub(crate) struct PdfPreview {
    path: PathBuf,
    name: String,
    state: Load,
    pages: Vec<Page>,
    /// Cuántas páginas tiene el fichero, aunque no se dibujen todas.
    total: usize,
    zoom: f32,
    scroll: ScrollHandle,
    focus: FocusHandle,
    /// Dónde estaba el foco antes de abrir, para devolverlo al cerrar.
    before: Option<FocusHandle>,
    focused: bool,
    notice: Option<String>,
}

impl PdfPreview {
    pub(crate) fn new(path: &Path, cx: &mut Context<Self>) -> Self {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let this = Self {
            path: path.to_path_buf(),
            name,
            state: Load::Reading,
            pages: Vec::new(),
            total: 0,
            zoom: 1.,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            before: None,
            focused: false,
            notice: None,
        };
        this.draw(cx);
        this
    }

    /// Lee el fichero y lo dibuja por tandas, fuera del hilo que pinta.
    fn draw(&self, cx: &mut Context<Self>) {
        let path = self.path.clone();
        let svg = cx.svg_renderer();
        cx.spawn(async move |this, cx| {
            let read = cx.background_spawn(async move { std::fs::read(&path) }).await;
            let Ok(bytes) = read else {
                this.update(cx, |this, cx| this.fail(cx)).ok();
                return;
            };
            let data = Arc::new(bytes);
            let mut from = 0;
            loop {
                let (job, upto) = (data.clone(), from + BATCH);
                let svg = svg.clone();
                let batch = cx
                    .background_spawn(async move {
                        let batch = draw_pages(job, from, upto)?;
                        let pages = batch
                            .pages
                            .into_iter()
                            .filter_map(|drawn| {
                                let image = Image::from_bytes(ImageFormat::Png, drawn.png).to_image_data(svg.clone()).ok()?;
                                Some(Page { image, size: (drawn.points.0 * POINT_TO_PIXEL, drawn.points.1 * POINT_TO_PIXEL) })
                            })
                            .collect::<Vec<_>>();
                        Ok::<_, String>((batch.total, pages))
                    })
                    .await;
                let Ok((total, pages)) = batch else {
                    // Si ya hay páginas, lo que no salió no tira lo que sí.
                    this.update(cx, |this, cx| if this.pages.is_empty() { this.fail(cx) }).ok();
                    return;
                };
                let (got, shown) = (pages.len(), pdf_pages_shown(total));
                let alive = this.update(cx, |this, cx| {
                    this.total = total;
                    this.pages.extend(pages);
                    this.state = Load::Ready;
                    cx.notify();
                });
                from = upto;
                if alive.is_err() || got == 0 || from >= shown {
                    return;
                }
            }
        })
        .detach();
    }

    fn fail(&mut self, cx: &mut Context<Self>) {
        self.state = Load::Failed;
        cx.notify();
    }

    fn heights(&self) -> Vec<f32> {
        self.pages.iter().map(|page| page.size.1 * self.zoom).collect()
    }

    fn scrolled(&self) -> f32 {
        -f32::from(self.scroll.offset().y)
    }

    fn current_page(&self) -> usize {
        pdf_current_page(&self.heights(), self.scrolled(), f32::from(self.scroll.bounds().size.height))
    }

    /// Lleva la página `page` (desde 0) arriba.
    fn go_to(&mut self, page: usize, cx: &mut Context<Self>) {
        let page = page.min(self.pages.len().saturating_sub(1));
        let top = pdf_page_top(&self.heights(), page);
        self.scroll.set_offset(point(self.scroll.offset().x, px(-top)));
        cx.notify();
    }

    /// Cambia el zoom sin perder la página que se estaba viendo.
    fn zoom_by(&mut self, by: i32, cx: &mut Context<Self>) {
        self.set_zoom(pdf_zoom_step(self.zoom, by), cx);
    }

    fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let page = self.current_page();
        self.zoom = zoom;
        self.go_to(page, cx);
    }

    fn scroll_by(&mut self, delta: f32, cx: &mut Context<Self>) {
        let offset = self.scroll.offset();
        let max = f32::from(self.scroll.max_offset().y);
        self.scroll.set_offset(point(offset.x, px((f32::from(offset.y) + delta).clamp(-max, 0.))));
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(before) = self.before.take() {
            before.focus(window, cx);
        }
        cx.emit(Closed);
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let key = event.keystroke.key.as_str();
        let typed = event.keystroke.key_char.as_deref();
        let page = self.current_page();
        match (key, typed) {
            ("escape", _) => self.close(window, cx),
            (_, Some("+")) | ("=", _) => self.zoom_by(1, cx),
            (_, Some("-")) | ("minus", _) => self.zoom_by(-1, cx),
            (_, Some("0")) => self.set_zoom(1., cx),
            ("pagedown", _) | ("right", _) => self.go_to(page + 1, cx),
            ("pageup", _) | ("left", _) => self.go_to(page.saturating_sub(1), cx),
            ("home", _) => self.go_to(0, cx),
            ("end", _) => self.go_to(self.pages.len(), cx),
            ("down", _) => self.scroll_by(-60., cx),
            ("up", _) => self.scroll_by(60., cx),
            _ => return false,
        }
        true
    }

    fn open_outside(&mut self, cx: &mut Context<Self>) {
        files::open_with_system(&self.path, cx, |this, text, cx| {
            this.notice = Some(text);
            cx.notify();
        });
    }
}

impl Render for PdfPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focused {
            self.focused = true;
            self.before = window.focused(cx);
            window.focus(&self.focus, cx);
        }
        let white = gpui_kit::white();
        let size = window.viewport_size();
        let shown = pdf_pages_shown(self.total);
        let page = self.current_page();
        let counter = (!self.pages.is_empty()).then(|| format!("{} / {}", page + 1, self.total));
        let cut = (self.total > PDF_PAGE_CAP).then(|| cac_core::text_with(locale(cx), "common:last.pdfCut", &[("shown", &shown.to_string()), ("total", &self.total.to_string())]));
        let percent = (self.zoom * 100.).round() as u32;

        let body: AnyElement = match self.state {
            Load::Reading => div().size_full().flex().items_center().justify_center().child(Spinner::new().color(white)).into_any_element(),
            Load::Failed => div()
                .id("pdf-preview-failed")
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(white.opacity(0.8))
                .child(tr(cx, "common:last.pdfCannotShow"))
                .test_support()
                .into_any_element(),
            Load::Ready => {
                let zoom = self.zoom;
                let widest = self.pages.iter().map(|page| page.size.0 * zoom).fold(0., f32::max);
                let pages = self.pages.iter().enumerate().map(|(at, drawn)| {
                    div()
                        .id(SharedString::from(format!("pdf-page-{at}")))
                        .flex_none()
                        .w(px(drawn.size.0 * zoom))
                        .h(px(drawn.size.1 * zoom))
                        .bg(white)
                        .child(img(drawn.image.clone()).size_full())
                        .test_support()
                        .into_any_element()
                });
                div()
                    .id("pdf-preview-pages")
                    .size_full()
                    .overflow_scroll()
                    .track_scroll(&self.scroll)
                    .child(div().w_full().min_w(px(widest)).flex().flex_col().items_center().gap(px(PDF_PAGE_GAP)).pb_4().children(pages).children(cut.map(|said| {
                        div().id("pdf-preview-cut").pb_4().text_color(white.opacity(0.7)).child(said).test_support()
                    })))
                    .test_support()
                    .into_any_element()
            }
        };

        let notice = self.notice.clone().map(|said| div().id("pdf-preview-notice").px_3().text_color(white.opacity(0.8)).child(said).test_support());
        let zoom_button = |id: &'static str, icon: Lucide, said: String, by: i32, cx: &mut Context<Self>| {
            Button::new(id).ghost().small().icon(Icon::new(icon)).tooltip(said).on_click(cx.listener(move |this, _, _, cx| this.zoom_by(by, cx)))
        };
        let bar = div()
            .flex_none()
            .h(px(56.))
            .px_4()
            .flex()
            .items_center()
            .gap_3()
            .text_color(white)
            .child(div().id("pdf-preview-name").flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).aria_label(self.name.clone()).child(self.name.clone()).test_support())
            .children(notice)
            .when_some(counter, |this, counter| {
                this.child(
                    Button::new("pdf-preview-previous")
                        .ghost()
                        .small()
                        .icon(Icon::new(Lucide::ChevronLeft))
                        .tooltip(tr(cx, "common:last.previousPage"))
                        .disabled(page == 0)
                        .on_click(cx.listener(move |this, _, _, cx| this.go_to(page.saturating_sub(1), cx))),
                )
                .child(div().id("pdf-preview-count").flex_none().text_color(white.opacity(0.8)).aria_label(counter.clone()).child(counter).test_support())
                .child(
                    Button::new("pdf-preview-next")
                        .ghost()
                        .small()
                        .icon(Icon::new(Lucide::ChevronRight))
                        .tooltip(tr(cx, "common:last.nextPage"))
                        .disabled(page + 1 >= self.pages.len())
                        .on_click(cx.listener(move |this, _, _, cx| this.go_to(page + 1, cx))),
                )
            })
            .child(zoom_button("pdf-preview-zoom-out", Lucide::Minus, tr(cx, "chat:zoomOut"), -1, cx))
            .child(div().id("pdf-preview-zoom").min_w(px(48.)).flex().justify_center().text_color(white.opacity(0.85)).aria_label(format!("{percent}%")).child(format!("{percent}%")).test_support())
            .child(zoom_button("pdf-preview-zoom-in", Lucide::Plus, tr(cx, "chat:zoomIn"), 1, cx))
            .child(Button::new("pdf-preview-zoom-fit").ghost().small().label(tr(cx, "chat:zoomFit")).on_click(cx.listener(|this, _, _, cx| this.set_zoom(1., cx))))
            .child(
                Button::new("pdf-preview-open")
                    .ghost()
                    .small()
                    .icon(Icon::new(Lucide::ExternalLink))
                    .tooltip(tr(cx, "common:last.openWithSystem"))
                    .on_click(cx.listener(|this, _, _, cx| this.open_outside(cx))),
            )
            .child(
                Button::new("pdf-preview-close")
                    .ghost()
                    .small()
                    .icon(Icon::new(Lucide::X))
                    .tooltip(tr(cx, "common:action.close"))
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
            );

        deferred(
            anchored().position(Point::default()).child(
                div()
                    .id("pdf-preview")
                    .track_focus(&self.focus)
                    .w(size.width)
                    .h(size.height)
                    .occlude()
                    .bg(gpui_kit::black().opacity(0.96))
                    .flex()
                    .flex_col()
                    .leading_sm()
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        if this.key(event, window, cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .child(bar)
                    .child(div().flex_1().min_h_0().child(body))
                    .test_support(),
            ),
        )
        .with_priority(3)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use super::draw_pages;

    /// Un PDF mínimo de dos páginas, una A4 y otra apaisada, sin texto ni
    /// fuentes: sólo lo que hace falta para que haya qué dibujar.
    pub(crate) fn two_page_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R >>".to_string(),
            "<< /Length 29 >>\nstream\n1 0 0 rg 100 100 200 200 re f\nendstream".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 842 595] >>".to_string(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (at, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend(format!("{} 0 obj\n{body}\nendobj\n", at + 1).into_bytes());
        }
        let xref = pdf.len();
        pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).into_bytes());
        for offset in offsets {
            pdf.extend(format!("{offset:010} 00000 n \n").into_bytes());
        }
        pdf.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).into_bytes());
        pdf
    }

    /// Un PDF se dibuja página a página, con la medida de cada una, y pedir
    /// de más no revienta.
    ///
    /// Roturas que atrapa: dibujar siempre desde la primera (ignorar `from`);
    /// no devolver cuántas páginas tiene el fichero; perder la medida de una
    /// página apaisada; un PNG vacío.
    #[test]
    fn a_pdf_is_drawn_page_by_page() {
        let data = Arc::new(two_page_pdf());
        let all = draw_pages(data.clone(), 0, 10).expect("draw both pages");
        assert_eq!(all.total, 2);
        assert_eq!(all.pages.len(), 2);
        assert_eq!(all.pages[0].points, (595., 842.));
        assert_eq!(all.pages[1].points, (842., 595.), "la segunda es apaisada");
        assert!(all.pages[0].png.starts_with(b"\x89PNG"), "es un PNG");

        let second = draw_pages(data, 1, 2).expect("draw the second page");
        assert_eq!(second.total, 2);
        assert_eq!(second.pages.len(), 1);
        assert_eq!(second.pages[0].points, (842., 595.));
    }

    /// Lo que no es un PDF da un error, no un pánico ni una página en blanco.
    ///
    /// Roturas que atrapa: `unwrap` al abrir; devolver cero páginas como si
    /// fuera un PDF vacío.
    #[test]
    fn something_that_is_not_a_pdf_is_an_error() {
        assert!(draw_pages(Arc::new(b"%PDF-1.7".to_vec()), 0, 4).is_err());
        assert!(draw_pages(Arc::new(b"not a pdf at all".to_vec()), 0, 4).is_err());
    }
}
