use std::io::Cursor;

use image::{imageops::FilterType, DynamicImage, ImageFormat};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    Webp,
    Jpeg,
    Png,
    Gif,
    Bmp,
    Avif,
}

impl OutputFormat {
    pub fn extension(&self) -> &'static str {
        match self {
            Self::Webp => "webp",
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::Gif => "gif",
            Self::Bmp => "bmp",
            Self::Avif => "avif",
        }
    }

    pub fn mime(&self) -> &'static str {
        match self {
            Self::Webp => "image/webp",
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
            Self::Gif => "image/gif",
            Self::Bmp => "image/bmp",
            Self::Avif => "image/avif",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CompressOptions {
    pub quality: Option<u8>,
    pub max_width: Option<u32>,
    pub format: OutputFormat,
}

#[derive(Debug, Serialize)]
pub struct CompressResult {
    pub data: Vec<u8>,
    pub format: String,
    pub mime: String,
    pub width: u32,
    pub height: u32,
    pub original_bytes: usize,
    pub compressed_bytes: usize,
}

/// La calidad si no se pide otra: la misma con la que el servidor de cac
/// recodifica las fotos adjuntas (`IMAGE_QUALITY`, command-and-control-629).
pub const DEFAULT_QUALITY: u8 = 90;

pub fn compress(raw: &[u8], opts: &CompressOptions) -> Result<CompressResult, String> {
    let original_bytes = raw.len();
    let quality = opts.quality.unwrap_or(DEFAULT_QUALITY).clamp(1, 100);

    let img = image::load_from_memory(raw).map_err(|e| format!("Unsupported format: {e}"))?;

    let img = match opts.max_width {
        Some(max_w) if img.width() > max_w => {
            let ratio = max_w as f64 / img.width() as f64;
            let new_h = (img.height() as f64 * ratio) as u32;
            img.resize_exact(max_w, new_h, FilterType::Lanczos3)
        }
        _ => img,
    };

    let data = encode(&img, &opts.format, quality)?;

    Ok(CompressResult {
        width: img.width(),
        height: img.height(),
        original_bytes,
        compressed_bytes: data.len(),
        format: opts.format.extension().to_string(),
        mime: opts.format.mime().to_string(),
        data,
    })
}

fn encode(img: &DynamicImage, format: &OutputFormat, quality: u8) -> Result<Vec<u8>, String> {
    match format {
        OutputFormat::Webp => {
            // El codificador sólo acepta RGB y RGBA: una PNG en escala de
            // grises fallaba con «Unimplemented». Guardián:
            // `cac_ops::image_tool::tests::the_compressor_never_enlarges_an_image`.
            let converted;
            let img = if matches!(img, DynamicImage::ImageRgb8(_) | DynamicImage::ImageRgba8(_)) {
                img
            } else {
                converted = DynamicImage::ImageRgba8(img.to_rgba8());
                &converted
            };
            let encoder =
                webp::Encoder::from_image(img).map_err(|e| format!("WebP encoder: {e}"))?;
            Ok(encoder.encode(quality as f32).to_vec())
        }
        OutputFormat::Jpeg => {
            let rgb = img.to_rgb8();
            let mut buf = Vec::new();
            let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, quality);
            encoder
                .encode_image(&rgb)
                .map_err(|e| format!("JPEG encoder: {e}"))?;
            Ok(buf)
        }
        OutputFormat::Png => {
            let mut buf = Cursor::new(Vec::new());
            img.write_to(&mut buf, ImageFormat::Png)
                .map_err(|e| format!("PNG encoder: {e}"))?;
            Ok(buf.into_inner())
        }
        OutputFormat::Gif => {
            let mut buf = Cursor::new(Vec::new());
            img.write_to(&mut buf, ImageFormat::Gif)
                .map_err(|e| format!("GIF encoder: {e}"))?;
            Ok(buf.into_inner())
        }
        OutputFormat::Bmp => {
            let mut buf = Cursor::new(Vec::new());
            img.write_to(&mut buf, ImageFormat::Bmp)
                .map_err(|e| format!("BMP encoder: {e}"))?;
            Ok(buf.into_inner())
        }
        OutputFormat::Avif => {
            let mut buf = Cursor::new(Vec::new());
            img.write_to(&mut buf, ImageFormat::Avif)
                .map_err(|e| format!("AVIF encoder: {e}"))?;
            Ok(buf.into_inner())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgb};

    fn photo() -> Vec<u8> {
        let img = ImageBuffer::from_fn(96, 64, |x, y| Rgb([(x * 7 % 256) as u8, (y * 13 % 256) as u8, ((x + y) * 3 % 256) as u8]));
        let mut buf = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(img).write_to(&mut buf, image::ImageFormat::Png).unwrap();
        buf.into_inner()
    }

    fn webp(quality: Option<u8>) -> Vec<u8> {
        compress(&photo(), &CompressOptions { quality, max_width: None, format: OutputFormat::Webp }).unwrap().data
    }

    // Sin calidad pedida, la 90 del servidor. Rotura que atrapa: volver a la 85.
    #[test]
    fn without_a_quality_it_compresses_like_the_server() {
        assert_eq!(DEFAULT_QUALITY, 90);
        assert_eq!(webp(None), webp(Some(90)));
        assert_ne!(webp(None), webp(Some(85)));
    }
}
