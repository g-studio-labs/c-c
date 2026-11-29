//! Copiar una imagen al portapapeles del sistema (command-and-control-592).
//!
//! GPUI sólo la escribe en macOS y en Windows: en Linux, tanto en X11
//! (`x11/client.rs`) como en Wayland (`wayland/clipboard.rs`), su
//! `write_to_clipboard` manda el texto del item y nada más, y una imagen
//! sale como texto vacío. Allí sale por `arboard`. Siempre PNG: es lo que
//! todo lo que pega entiende.

use std::io::Cursor;

use cac_core::Picture;
use gpui_kit::{App, Image, ImageFormat, SvgRenderer, Task};

/// Lo que se va a copiar, ya listo para el sistema donde se copia.
pub(crate) enum Clip {
    #[cfg_attr(all(target_os = "linux", not(test)), allow(dead_code))]
    Png(Vec<u8>),
    #[cfg_attr(not(all(target_os = "linux", not(test))), allow(dead_code))]
    Rgba { width: usize, height: usize, bytes: Vec<u8> },
}

/// Los píxeles RGBA de la imagen, o `None` si esta app no sabe leerla (un
/// AVIF, un HEIC) o está rota. Lo que no es PNG se decodifica con lo mismo
/// que lo pinta en el visor (que ya aplica su orientación).
pub(crate) fn rgba_of(picture: &Picture, svg: SvgRenderer) -> Option<(usize, usize, Vec<u8>)> {
    if picture.mime == "image/png" {
        let rgba = image::load_from_memory_with_format(&picture.bytes, image::ImageFormat::Png).ok()?.into_rgba8();
        return Some((rgba.width() as usize, rgba.height() as usize, rgba.into_raw()));
    }
    let format = ImageFormat::from_mime_type(&picture.mime)?;
    let decoded = Image::from_bytes(format, picture.bytes.clone()).to_image_data(svg).ok()?;
    let size = decoded.size(0);
    let mut pixels = decoded.as_bytes(0)?.to_vec();
    // GPUI las guarda en BGRA.
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Some((size.width.0 as usize, size.height.0 as usize, pixels))
}

/// La imagen como PNG, o `None` si no se sabe leer. Un PNG pasa tal cual.
#[cfg_attr(all(target_os = "linux", not(test)), allow(dead_code))]
pub(crate) fn png_of(picture: Picture, svg: SvgRenderer) -> Option<Vec<u8>> {
    if picture.mime == "image/png" {
        return Some(picture.bytes);
    }
    let (width, height, pixels) = rgba_of(&picture, svg)?;
    let buffer = image::RgbaImage::from_raw(width as u32, height as u32, pixels)?;
    let mut png = Vec::new();
    buffer.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    Some(png)
}

/// Lo pesado de preparar la copia, para correr fuera del hilo de la
/// interfaz: en Linux va directo a píxeles (arboard no quiere PNG); en el
/// resto, PNG para GPUI.
pub(crate) fn prepare(picture: Picture, svg: SvgRenderer) -> Option<Clip> {
    #[cfg(all(target_os = "linux", not(test)))]
    {
        let (width, height, bytes) = rgba_of(&picture, svg)?;
        Some(Clip::Rgba { width, height, bytes })
    }
    #[cfg(not(all(target_os = "linux", not(test))))]
    {
        png_of(picture, svg).map(Clip::Png)
    }
}

/// En las pruebas, un portapapeles que rechaza la imagen (el sistema que
/// no la admite).
#[cfg(test)]
pub(crate) struct Rejecting;
#[cfg(test)]
impl gpui_kit::Global for Rejecting {}

/// Pone la copia en el portapapeles del sistema; el booleano es si pudo.
/// En Linux escribe en un hilo aparte (arboard bloquea).
pub(crate) fn put(cx: &mut App, clip: Clip) -> Task<bool> {
    #[cfg(test)]
    if cx.has_global::<Rejecting>() {
        return Task::ready(false);
    }
    // En las pruebas el portapapeles es el de GPUI, que sí guarda la
    // imagen, y se puede mirar qué se escribió.
    #[cfg(all(target_os = "linux", not(test)))]
    {
        cx.background_executor().spawn(async move { linux::put(clip) })
    }
    #[cfg(not(all(target_os = "linux", not(test))))]
    {
        let Clip::Png(png) = clip else { return Task::ready(false) };
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, png)));
        Task::ready(true)
    }
}

#[cfg(target_os = "linux")]
#[cfg_attr(test, allow(dead_code))]
mod linux {
    use std::sync::Mutex;

    use super::Clip;

    /// En X11 quien copia sirve el contenido mientras sea el dueño: el
    /// `Clipboard` tiene que seguir vivo, o lo copiado se pierde al soltarlo.
    static HELD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);

    pub(super) fn put(clip: Clip) -> bool {
        let Clip::Rgba { width, height, bytes } = clip else { return false };
        write(arboard::ImageData { width, height, bytes: bytes.into() })
    }

    pub(super) fn write(data: arboard::ImageData<'_>) -> bool {
        let mut held = HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if held.is_none() {
            *held = arboard::Clipboard::new().ok();
        }
        held.as_mut().is_some_and(|clipboard| clipboard.set_image(data).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::{png_of, rgba_of};
    use cac_core::Picture;

    /// Un PNG de 2×1: un píxel rojo opaco y uno verde con medio alfa.
    fn two_pixels() -> Vec<u8> {
        let buffer = image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 128]).unwrap();
        let mut png = Vec::new();
        buffer.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        png
    }

    fn pixels(png: &[u8]) -> Vec<u8> {
        image::load_from_memory_with_format(png, image::ImageFormat::Png).unwrap().into_rgba8().into_raw()
    }

    #[gpui_kit::test]
    fn a_png_goes_through_untouched(cx: &mut gpui_kit::TestAppContext) {
        let png = two_pixels();
        let svg = cx.update(|cx| cx.svg_renderer());
        assert_eq!(png_of(Picture { mime: "image/png".into(), bytes: png.clone() }, svg), Some(png));
    }

    /// Roturas que atrapa: dejar los canales en BGRA (el rojo saldría azul);
    /// perder el alfa; devolver los bytes del GIF como si fueran un PNG.
    #[gpui_kit::test]
    fn another_format_becomes_a_png_with_the_same_pixels(cx: &mut gpui_kit::TestAppContext) {
        let buffer = image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 128]).unwrap();
        let mut bmp = Vec::new();
        buffer.write_to(&mut std::io::Cursor::new(&mut bmp), image::ImageFormat::Bmp).unwrap();
        let svg = cx.update(|cx| cx.svg_renderer());
        let png = png_of(Picture { mime: "image/bmp".into(), bytes: bmp }, svg).expect("a BMP converts");
        assert_eq!(&png[..4], b"\x89PNG", "no es un PNG");
        assert_eq!(&pixels(&png)[..4], &[255, 0, 0, 255], "el rojo cambió de canal");
        assert_eq!(pixels(&png).len(), 8);
    }

    /// Roturas que atrapa: dejar BGRA sin cambiar a RGBA en Linux (el rojo
    /// saldría azul); perder el alfa; dar el PNG sin decodificar.
    #[gpui_kit::test]
    fn the_linux_clipboard_gets_rgba_pixels_without_a_png_round_trip(cx: &mut gpui_kit::TestAppContext) {
        let svg = cx.update(|cx| cx.svg_renderer());
        let (width, height, bytes) = rgba_of(&Picture { mime: "image/png".into(), bytes: two_pixels() }, svg.clone()).unwrap();
        assert_eq!((width, height), (2, 1));
        assert_eq!(bytes, vec![255, 0, 0, 255, 0, 255, 0, 128]);
        let buffer = image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 128]).unwrap();
        let mut bmp = Vec::new();
        buffer.write_to(&mut std::io::Cursor::new(&mut bmp), image::ImageFormat::Bmp).unwrap();
        let (_, _, from_bmp) = rgba_of(&Picture { mime: "image/bmp".into(), bytes: bmp }, svg.clone()).unwrap();
        assert_eq!(&from_bmp[..4], &[255, 0, 0, 255], "el rojo cambió de canal");
        assert_eq!(from_bmp.len(), 8);
        assert!(rgba_of(&Picture { mime: "image/avif".into(), bytes: vec![1] }, svg).is_none());
    }

    /// Ida y vuelta con arboard contra una pantalla virtual; a mano:
    /// `DISPLAY=:99 cargo test --locked -- --ignored arboard_round_trip`.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore]
    fn arboard_round_trip() {
        let bytes = vec![255, 0, 0, 255, 0, 255, 0, 255];
        assert!(super::linux::write(arboard::ImageData { width: 2, height: 1, bytes: bytes.clone().into() }));
        let got = arboard::Clipboard::new().unwrap().get_image().unwrap();
        assert_eq!((got.width, got.height, got.bytes.to_vec()), (2, 1, bytes));
    }

    #[gpui_kit::test]
    fn what_this_app_cannot_read_is_none(cx: &mut gpui_kit::TestAppContext) {
        let svg = cx.update(|cx| cx.svg_renderer());
        assert_eq!(png_of(Picture { mime: "image/avif".into(), bytes: vec![1, 2, 3] }, svg.clone()), None);
        assert_eq!(png_of(Picture { mime: "image/jpeg".into(), bytes: vec![1, 2, 3] }, svg), None);
    }
}
