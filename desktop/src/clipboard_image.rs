//! Copiar una imagen al portapapeles del sistema (command-and-control-592).
//!
//! GPUI sólo la escribe en macOS y en Windows: en Linux, tanto en X11
//! (`x11/client.rs`) como en Wayland (`wayland/clipboard.rs`), su
//! `write_to_clipboard` manda el texto del item y nada más, y una imagen
//! sale como texto vacío. Allí sale por `arboard`. Siempre PNG: es lo que
//! todo lo que pega entiende.

use std::io::Cursor;

use cac_core::Picture;
use gpui_kit::{App, Image, ImageFormat, SvgRenderer};

/// La imagen como PNG, o `None` si esta app no sabe leerla (un AVIF, un
/// HEIC) o está rota. Un PNG pasa tal cual; lo demás se decodifica con lo
/// mismo que lo pinta en el visor (que ya aplica su orientación) y se
/// vuelve a codificar.
pub(crate) fn png_of(picture: Picture, svg: SvgRenderer) -> Option<Vec<u8>> {
    if picture.mime == "image/png" {
        return Some(picture.bytes);
    }
    let format = ImageFormat::from_mime_type(&picture.mime)?;
    let decoded = Image::from_bytes(format, picture.bytes).to_image_data(svg).ok()?;
    let size = decoded.size(0);
    let mut pixels = decoded.as_bytes(0)?.to_vec();
    // GPUI las guarda en BGRA.
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let buffer = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, pixels)?;
    let mut png = Vec::new();
    buffer.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    Some(png)
}

/// Pone el PNG en el portapapeles del sistema. `false` si no pudo.
pub(crate) fn put_image(cx: &mut App, png: &[u8]) -> bool {
    // En las pruebas el portapapeles es el de GPUI, que sí guarda la
    // imagen, y se puede mirar qué se escribió.
    #[cfg(all(target_os = "linux", not(test)))]
    {
        let _ = &cx;
        linux::put(png)
    }
    #[cfg(not(all(target_os = "linux", not(test))))]
    {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, png.to_vec())));
        true
    }
}

#[cfg(all(target_os = "linux", not(test)))]
mod linux {
    use std::sync::Mutex;

    /// En X11 quien copia sirve el contenido mientras sea el dueño: el
    /// `Clipboard` tiene que seguir vivo, o lo copiado se pierde al soltarlo.
    static HELD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);

    pub(super) fn put(png: &[u8]) -> bool {
        let Ok(decoded) = image::load_from_memory_with_format(png, image::ImageFormat::Png) else { return false };
        let rgba = decoded.into_rgba8();
        let data = arboard::ImageData { width: rgba.width() as usize, height: rgba.height() as usize, bytes: rgba.into_raw().into() };
        let mut held = HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if held.is_none() {
            *held = arboard::Clipboard::new().ok();
        }
        held.as_mut().is_some_and(|clipboard| clipboard.set_image(data).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::png_of;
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

    #[gpui_kit::test]
    fn what_this_app_cannot_read_is_none(cx: &mut gpui_kit::TestAppContext) {
        let svg = cx.update(|cx| cx.svg_renderer());
        assert_eq!(png_of(Picture { mime: "image/avif".into(), bytes: vec![1, 2, 3] }, svg.clone()), None);
        assert_eq!(png_of(Picture { mime: "image/jpeg".into(), bytes: vec![1, 2, 3] }, svg), None);
    }
}
