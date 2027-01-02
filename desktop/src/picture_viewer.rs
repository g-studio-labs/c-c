//! El visor de imágenes, uno solo para toda la nativa: una imagen sobre toda
//! la ventana, con zoom, y con las flechas, las demás de donde se abrió (el
//! chat, la tarea, la pestaña de multimedia).
//!
//! Qué imágenes hay, en qué orden y cómo se mueve el zoom lo dice el core
//! (`picture_step`, `ImageZoom`). Aquí queda lo de una pantalla: medir, pintar
//! y traducir los eventos. Cada pantalla que lo usa implementa [`ViewerHost`]
//! —qué imágenes tiene, dónde guarda el visor y sus miniaturas, y qué hace
//! «Descargar» y «Abrir fuera»— y recibe el visor entero con sus métodos.

use cac_core::{ApiError, ArrowResult, Core, Frame, ImageZoom, Picture, ZoomKey};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::lang::{locale, tr};
use crate::theme::Leading as _;
use crate::thumbs::{Thumb, Thumbs};

/// Cuánto se deja alrededor de la imagen al encajarla: arriba la barra, a
/// los lados las flechas.
const MARGIN_X: f32 = 96.;
const MARGIN_Y: f32 = 72.;

/// De dónde se baja una imagen: cada una con la ruta de su sesión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ViewerSource {
    /// Una ruta del servidor de la conversación (`core.chat().picture`).
    Chat(String),
    /// El id de un adjunto de una tarea (`core.tasks().picture`).
    Task(String),
}

impl ViewerSource {
    /// La clave con la que la pantalla guarda su miniatura: el id del
    /// adjunto, o la ruta.
    pub(crate) fn key(&self) -> &str {
        match self {
            Self::Chat(key) | Self::Task(key) => key,
        }
    }

    /// Baja la imagen por el core.
    pub(crate) async fn fetch(self, core: Core) -> Result<Picture, ApiError> {
        match self {
            Self::Chat(path) => core.chat().picture(&path).await,
            Self::Task(id) => core.tasks().picture(&id).await,
        }
    }
}

/// Una imagen del visor: de dónde sale, cómo se llama y quién la puso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ViewerImage {
    pub source: ViewerSource,
    pub name: String,
    pub author: String,
}

/// El visor abierto: qué imagen enseña (por su clave, que no cambia aunque
/// lleguen mensajes), su foco para las teclas, su zoom y el arrastre.
pub(crate) struct ImageViewer {
    key: String,
    focus: FocusHandle,
    zoom: ImageZoom,
    /// Dónde estaba el ratón en el último movimiento de un arrastre.
    drag: Option<Point<Pixels>>,
    /// Las medidas de lo último que se pintó: las teclas y el ratón razonan
    /// con ellas. Faltan hasta que la imagen llega.
    frame: Option<Frame>,
}

impl ImageViewer {
    #[cfg(test)]
    pub(crate) fn zoom_percent(&self) -> Option<u32> {
        self.frame.map(|frame| self.zoom.percent(&frame))
    }
}

/// Lo que una pantalla da al visor. Los métodos con cuerpo son el visor: no
/// se reescriben.
pub(crate) trait ViewerHost: Render + Sized + 'static {
    /// Dónde guarda esta pantalla su visor.
    fn viewer_slot(&mut self) -> &mut Option<ImageViewer>;
    /// Dónde guarda las imágenes que baja (el visor pide las suyas ahí).
    fn viewer_thumbs(&mut self) -> &mut Thumbs;
    /// Las imágenes que el visor recorre, en orden.
    fn viewer_images(&self, cx: &App) -> Vec<ViewerImage>;
    /// «Abrir fuera»: con el programa del sistema, y sólo porque se pidió.
    fn viewer_open_outside(&mut self, image: &ViewerImage, window: &mut Window, cx: &mut Context<Self>);
    /// «Descargar»: guardar una copia donde se elija.
    fn viewer_save(&mut self, image: &ViewerImage, window: &mut Window, cx: &mut Context<Self>);
    /// Copiar la imagen al portapapeles, si esta pantalla sabe.
    fn viewer_copy(&mut self, _image: &ViewerImage, _window: &mut Window, _cx: &mut Context<Self>) {}
    fn viewer_can_copy(&self) -> bool {
        false
    }
    /// Un aviso que enseñar sobre la imagen (se copió, no se pudo bajar).
    fn viewer_notice(&self) -> Option<String> {
        None
    }
    /// El visor se cerró: la pantalla devuelve el foco a donde estaba.
    fn viewer_closed(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    /// Abre el visor en esa imagen, ya encajada.
    fn open_viewer(&mut self, key: String, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        *self.viewer_slot() = Some(ImageViewer { key, focus, zoom: ImageZoom::default(), drag: None, frame: None });
        cx.notify();
    }

    fn close_viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        *self.viewer_slot() = None;
        self.viewer_closed(window, cx);
        cx.notify();
    }

    /// La imagen que se está viendo, si todavía está.
    fn viewed_image(&mut self, cx: &App) -> Option<(usize, Vec<ViewerImage>)> {
        let images = self.viewer_images(cx);
        let key = self.viewer_slot().as_ref()?.key.clone();
        let at = images.iter().position(|image| image.source.key() == key)?;
        Some((at, images))
    }

    /// Pasa a la anterior (−1) o a la siguiente (1). En los extremos, nada.
    /// Al cambiar de imagen el zoom vuelve a encajar.
    fn step_viewer(&mut self, by: i32, cx: &mut Context<Self>) {
        let Some((at, images)) = self.viewed_image(cx) else { return };
        if let Some(to) = cac_core::picture_step(images.len(), at, by) {
            if let Some(viewer) = self.viewer_slot().as_mut() {
                viewer.key = images[to].source.key().to_string();
                viewer.zoom.reset();
                viewer.drag = None;
                viewer.frame = None;
            }
            cx.notify();
        }
    }

    /// Cambia el zoom con lo que el core decide, si ya hay medidas. `cursor`
    /// es la posición del ratón en la ventana (o `None`: el centro).
    fn zoom_viewer(&mut self, cursor: Option<Point<Pixels>>, change: impl FnOnce(&mut ImageZoom, &Frame, (f32, f32)), cx: &mut Context<Self>) {
        let Some(viewer) = self.viewer_slot().as_mut() else { return };
        let Some(frame) = viewer.frame else { return };
        let at = cursor.map_or((0., 0.), |point| (f32::from(point.x) - frame.stage.0 / 2., f32::from(point.y) - frame.stage.1 / 2.));
        change(&mut viewer.zoom, &frame, at);
        cx.notify();
    }

    fn copy_viewed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((at, images)) = self.viewed_image(cx) {
            self.viewer_copy(&images[at], window, cx);
        }
    }

    /// Una tecla del visor. Devuelve si la usó.
    fn viewer_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let key = event.keystroke.key.as_str();
        let typed = event.keystroke.key_char.as_deref();
        if let Some(zoom) = ZoomKey::from_key(key).or_else(|| typed.and_then(ZoomKey::from_key)).filter(|_| !event.keystroke.modifiers.secondary(cx)) {
            self.zoom_viewer(None, |state, frame, _| drop(state.key(frame, zoom)), cx);
            return true;
        }
        let direction = match key {
            "left" => Some((-1, 0)),
            "right" => Some((1, 0)),
            "up" => Some((0, -1)),
            "down" => Some((0, 1)),
            _ => None,
        };
        if let Some((dx, dy)) = direction {
            let step = {
                let Some(viewer) = self.viewer_slot().as_mut() else { return true };
                match viewer.frame {
                    Some(frame) => viewer.zoom.arrow(&frame, dx, dy),
                    None => ArrowResult::Step(if dx < 0 || dy < 0 { -1 } else { 1 }),
                }
            };
            match step {
                ArrowResult::Step(by) => self.step_viewer(by, cx),
                ArrowResult::Panned => cx.notify(),
            }
            return true;
        }
        match key {
            // Ctrl+C, o ⌘C en macOS.
            "c" if event.keystroke.modifiers.secondary(cx) && self.viewer_can_copy() => {
                self.copy_viewed(window, cx);
                true
            }
            "escape" => {
                self.close_viewer(window, cx);
                true
            }
            _ => false,
        }
    }

    /// El visor, si está abierto: sobre toda la ventana.
    fn render_viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.viewer_slot().as_ref()?;
        // Si la imagen ya no está (se retiró su mensaje, o su adjunto), el
        // visor se cierra.
        let Some((at, images)) = self.viewed_image(cx) else {
            *self.viewer_slot() = None;
            return None;
        };
        let image = images[at].clone();
        let focus = self.viewer_slot().as_ref()?.focus.clone();
        // La que se ve y las de al lado, para que pasar no espere.
        for near in [Some(at), at.checked_sub(1), Some(at + 1)].into_iter().flatten().filter_map(|index| images.get(index)) {
            let source = near.source.clone();
            self.viewer_thumbs().request(source.key().to_string(), move |core| source.fetch(core), Self::viewer_thumbs, |_, _, _| {}, window, cx);
        }
        let has_previous = cac_core::picture_step(images.len(), at, -1).is_some();
        let has_next = cac_core::picture_step(images.len(), at, 1).is_some();
        let count = cac_core::text_with(locale(cx), "chat:pictureOf", &[("n", &(at + 1).to_string()), ("total", &images.len().to_string())]);
        let name = if image.name.trim().is_empty() { tr(cx, "chat:picture") } else { image.name.clone() };
        let size = window.viewport_size();
        let white = gpui_kit::white();

        let ready = match self.viewer_thumbs().get(image.source.key()) {
            Some(Thumb::Ready(picture)) => Some(picture.clone()),
            _ => None,
        };
        let failed = matches!(self.viewer_thumbs().get(image.source.key()), Some(Thumb::Failed));
        let unavailable = matches!(self.viewer_thumbs().get(image.source.key()), Some(Thumb::Unavailable));
        // Las medidas de esta pintada, que las teclas y el ratón usan después.
        let frame = ready.as_ref().map(|picture| {
            let natural = picture.size(0);
            Frame { stage: (f32::from(size.width), f32::from(size.height)), image: (natural.width.0.max(1) as f32, natural.height.0.max(1) as f32), margin: (MARGIN_X, MARGIN_Y) }
        });
        let zoom = {
            let viewer = self.viewer_slot().as_mut()?;
            viewer.frame = frame;
            viewer.zoom
        };
        let percent = frame.map(|frame| zoom.percent(&frame));
        let fitted = zoom.is_fitted();

        let shown: AnyElement = match (&ready, frame) {
            (Some(picture), Some(frame)) => {
                let ((left, top), (width, height)) = zoom.placement(&frame);
                div()
                    .id("picture-viewer-image")
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(width))
                    .h(px(height))
                    .aria_label(name.clone())
                    .when(!fitted, |this| this.cursor_grab())
                    .child(img(picture.clone()).w(px(width)).h(px(height)).object_fit(ObjectFit::Contain))
                    // Pulsar la imagen no cierra: arrastra, y el doble clic
                    // la pasa de «cabe» a 100 % y de vuelta.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, cx| {
                            if event.click_count >= 2 {
                                this.zoom_viewer(Some(event.position), |state, frame, at| state.toggle(frame, at), cx);
                            } else if let Some(viewer) = this.viewer_slot().as_mut() {
                                viewer.drag = Some(event.position);
                            }
                            cx.stop_propagation();
                        }),
                    )
                    .test_support()
                    .into_any_element()
            }
            _ if unavailable => {
                let said = tr(cx, "errors:attachment-unavailable");
                div().id("picture-viewer-unavailable").text_color(white.opacity(0.7)).aria_label(said.clone()).child(said).test_support().into_any_element()
            }
            _ if failed => div()
                .id("picture-viewer-missing")
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .text_color(white.opacity(0.7))
                .child(Icon::new(Lucide::Image).size_8())
                .child(name.clone())
                .test_support()
                .into_any_element(),
            _ => div().id("picture-viewer-loading").child(Spinner::new().color(white)).test_support().into_any_element(),
        };

        let notice = self.viewer_notice().map(|said| {
            div().absolute().bottom_6().left_0().right_0().flex().justify_center().child(
                div()
                    .id("picture-viewer-notice")
                    .rounded(px(8.))
                    .bg(white.opacity(0.16))
                    .px_3()
                    .py_1()
                    .leading_xs()
                    .text_color(white)
                    .aria_label(said.clone())
                    .child(said)
                    .test_support(),
            )
        });

        let (save, outside) = (image.clone(), image.clone());
        let zoom_button = |id: &'static str, icon: Lucide, said: String, cx: &mut Context<Self>, change: fn(&mut ImageZoom, &Frame)| {
            Button::new(id).ghost().small().icon(Icon::new(icon)).tooltip(said).on_click(cx.listener(move |this, _, _, cx| this.zoom_viewer(None, |state, frame, _| change(state, frame), cx)))
        };
        let zoom_bar = percent.map(|percent| {
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .child(zoom_button("picture-viewer-zoom-out", Lucide::Minus, tr(cx, "chat:zoomOut"), cx, |state, frame| drop(state.key(frame, ZoomKey::Out))))
                .child(
                    div()
                        .id("picture-viewer-zoom")
                        .min_w(px(48.))
                        .flex()
                        .justify_center()
                        .text_color(white.opacity(0.85))
                        .aria_label(format!("{percent}%"))
                        .child(format!("{percent}%"))
                        .test_support(),
                )
                .child(zoom_button("picture-viewer-zoom-in", Lucide::Plus, tr(cx, "chat:zoomIn"), cx, |state, frame| drop(state.key(frame, ZoomKey::In))))
                .child(
                    Button::new("picture-viewer-zoom-fit")
                        .ghost()
                        .small()
                        .label(tr(cx, "chat:zoomFit"))
                        .on_click(cx.listener(|this, _, _, cx| this.zoom_viewer(None, |state, frame, _| drop(state.key(frame, ZoomKey::Fit)), cx))),
                )
        });
        let bar = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(MARGIN_Y - 16.))
            .px_4()
            .flex()
            .items_center()
            .gap_3()
            .text_color(white)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .leading_sm()
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).child(name))
                    .child(div().truncate().text_color(white.opacity(0.7)).child(image.author.clone())),
            )
            .children(zoom_bar)
            .child(div().id("picture-viewer-count").flex_none().text_color(white.opacity(0.7)).aria_label(count.clone()).child(count).test_support())
            .when(self.viewer_can_copy(), |this| {
                this.child(
                    Button::new("picture-viewer-copy")
                        .ghost()
                        .small()
                        .icon(Icon::new(Lucide::Copy))
                        .tooltip(tr(cx, "common:admin.copy"))
                        .on_click(cx.listener(|this, _, window, cx| this.copy_viewed(window, cx))),
                )
            })
            .child(
                Button::new("picture-viewer-save")
                    .ghost()
                    .small()
                    .icon(Icon::new(Lucide::Download))
                    .tooltip(tr(cx, "work:task.saveFile"))
                    .on_click(cx.listener(move |this, _, window, cx| this.viewer_save(&save, window, cx))),
            )
            .child(
                Button::new("picture-viewer-open")
                    .ghost()
                    .small()
                    .icon(Icon::new(Lucide::ExternalLink))
                    .tooltip(tr(cx, "common:last.openWithSystem"))
                    .on_click(cx.listener(move |this, _, window, cx| this.viewer_open_outside(&outside, window, cx))),
            )
            .child(
                Button::new("picture-viewer-close")
                    .ghost()
                    .small()
                    .icon(Icon::new(Lucide::X))
                    .tooltip(tr(cx, "common:action.close"))
                    .on_click(cx.listener(|this, _, window, cx| this.close_viewer(window, cx))),
            );
        let arrow = |id: &'static str, icon: Lucide, said: String, by: i32, cx: &mut Context<Self>| {
            div().absolute().top_0().bottom_0().flex().items_center().map(|this| if by < 0 { this.left_4() } else { this.right_4() }).child(
                Button::new(id)
                    .ghost()
                    .large()
                    .icon(Icon::new(icon).size_6())
                    .tooltip(said)
                    .on_click(cx.listener(move |this, _, _, cx| this.step_viewer(by, cx))),
            )
        };
        let previous = has_previous.then(|| arrow("picture-viewer-previous", Lucide::ChevronLeft, tr(cx, "chat:previousPicture"), -1, cx));
        let next = has_next.then(|| arrow("picture-viewer-next", Lucide::ChevronRight, tr(cx, "chat:nextPicture"), 1, cx));

        Some(
            deferred(
                anchored().position(Point::default()).child(
                    div()
                        .id("picture-viewer")
                        .track_focus(&focus)
                        .relative()
                        .overflow_hidden()
                        .w(size.width)
                        .h(size.height)
                        .occlude()
                        .bg(gpui_kit::black().opacity(0.96))
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                            if this.viewer_key(event, window, cx) {
                                cx.stop_propagation();
                            }
                        }))
                        // La rueda, y el pellizco del touchpad (que en Linux y
                        // Windows llega como rueda con Ctrl), acercan y alejan
                        // hacia donde está el cursor.
                        .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                            let pixels: f32 = event.delta.pixel_delta(px(cac_core::WHEEL_LINE_PIXELS)).y.into();
                            this.zoom_viewer(Some(event.position), |state, frame, at| state.wheel(frame, pixels, at), cx);
                            cx.stop_propagation();
                        }))
                        .on_pinch(cx.listener(|this, event: &PinchEvent, _, cx| {
                            let delta = event.delta;
                            this.zoom_viewer(Some(event.position), |state, frame, at| state.pinch(frame, delta, at), cx);
                            cx.stop_propagation();
                        }))
                        // Arrastrar mueve la imagen ampliada.
                        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                            let Some(viewer) = this.viewer_slot().as_mut() else { return };
                            let Some(from) = viewer.drag else { return };
                            if event.pressed_button != Some(MouseButton::Left) {
                                viewer.drag = None;
                                return;
                            }
                            viewer.drag = Some(event.position);
                            let (dx, dy) = (f32::from(event.position.x - from.x), f32::from(event.position.y - from.y));
                            this.zoom_viewer(None, |state, frame, _| state.drag(frame, dx, dy), cx);
                        }))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _, _, _| {
                                if let Some(viewer) = this.viewer_slot().as_mut() {
                                    viewer.drag = None;
                                }
                            }),
                        )
                        // Pulsar fuera de la imagen cierra.
                        .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.close_viewer(window, cx)))
                        .child(shown)
                        .child(bar)
                        .children(notice)
                        .children(previous.map(|this| this.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())))
                        .children(next.map(|this| this.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())))
                        .test_support(),
                ),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}
