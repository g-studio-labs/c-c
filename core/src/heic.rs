//! Las fotos HEIC (las de un iPhone o un Mac) se pasan a JPEG antes de
//! subirlas (command-and-control-629): el servidor no decodifica HEIC, y uno
//! dentro del API se tumbó con una secuencia de 8 KB. Es `lib/heic.ts` de la
//! app de siempre.
//!
//! Quien decodifica es de cada sistema (ImageIO en macOS, command-and-control-631);
//! aquí vive lo que decide: si un fichero es HEIC, si se intenta convertir y
//! cómo se llama el resultado. Lo que no se pueda convertir se sube crudo y el
//! servidor lo guarda como un fichero, igual que un PDF.

/// Los topes antes de decodificar: más que esto se sube crudo.
pub const HEIC_MAX_BYTES: usize = 30 << 20;
/// Un iPhone saca 48 MP como mucho; el lienzo de 4 bytes por píxel ya son 200 MB.
pub const HEIC_MAX_PIXELS: u64 = 50_000_000;
pub const JPEG_QUALITY: f32 = 0.92;

const HEVC_BRANDS: [&[u8; 4]; 6] = [b"heic", b"heix", b"hevc", b"hevx", b"heim", b"heis"];

/// HEIC por sus bytes, como el servidor (`domain.SniffImage`): la caja `ftyp`
/// con una marca de HEVC. `mif1` o `msf1` solas no bastan: también las lleva
/// un AVIF, que no se toca.
pub fn is_heic(head: &[u8]) -> bool {
    if head.len() < 16 || &head[4..8] != b"ftyp" {
        return false;
    }
    let brand = |at: usize| -> &[u8] { &head[at..at + 4] };
    let hevc = |at: usize| HEVC_BRANDS.iter().any(|known| known.as_slice() == brand(at));
    let major = brand(8);
    if hevc(8) {
        return true;
    }
    if major != b"mif1" && major != b"msf1" {
        return false;
    }
    let size = (u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize).min(head.len());
    (16..).step_by(4).take_while(|at| at + 4 <= size).any(hevc)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeicStep {
    /// No es HEIC: se sube como está.
    Keep,
    /// Lo es pero pasa del tope: se sube crudo.
    Raw,
    /// Se intenta pasar a JPEG.
    Convert,
}

/// Qué se hace con un fichero antes de decodificar nada.
pub fn heic_step(is_heic: bool, bytes: usize) -> HeicStep {
    if !is_heic {
        HeicStep::Keep
    } else if bytes > HEIC_MAX_BYTES {
        HeicStep::Raw
    } else {
        HeicStep::Convert
    }
}

/// Si caben los píxeles de una imagen ya leída, antes de pintarla.
pub fn pixels_fit(width: u32, height: u32) -> bool {
    width > 0 && height > 0 && u64::from(width) * u64::from(height) <= HEIC_MAX_PIXELS
}

/// `foto.HEIC` → `foto.jpg`.
pub fn jpeg_name(name: &str) -> String {
    let stem = match name.rfind('.') {
        Some(at) if !name[at..].contains(['/', '\\']) => &name[..at],
        _ => name,
    };
    let stem = stem.trim();
    format!("{}.jpg", if stem.is_empty() { "photo" } else { stem })
}

/// Un decodificador del sistema: los bytes de un JPEG, o `None` si no sabe
/// leer el fichero.
pub type HeicDecoder = fn(&[u8]) -> Option<Vec<u8>>;

/// Lo que se sube: el nombre y los bytes, ya convertidos si se pudo.
pub fn prepare_upload(name: String, bytes: Vec<u8>, decoder: Option<HeicDecoder>) -> (String, Vec<u8>) {
    let head = &bytes[..bytes.len().min(64)];
    if heic_step(is_heic(head), bytes.len()) != HeicStep::Convert {
        return (name, bytes);
    }
    match decoder.and_then(|decode| decode(&bytes)).filter(|jpeg| crate::task::image_type(jpeg) == Some("image/jpeg")) {
        Some(jpeg) => (jpeg_name(&name), jpeg),
        None => (name, bytes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ftyp(major: &[u8; 4], compatible: &[&[u8; 4]]) -> Vec<u8> {
        let size = (16 + compatible.len() * 4) as u32;
        let mut out = size.to_be_bytes().to_vec();
        out.extend_from_slice(b"ftyp");
        out.extend_from_slice(major);
        out.extend_from_slice(&[0; 4]);
        for brand in compatible {
            out.extend_from_slice(*brand);
        }
        out
    }

    /// HEIC se reconoce por la marca de HEVC, y un AVIF (que también lleva
    /// `mif1`) no se toca.
    ///
    /// Roturas que atrapa: dar un AVIF por HEIC y estropearlo; no ver un
    /// HEIC cuya marca de HEVC viene sólo entre las compatibles.
    #[test]
    fn heic_is_told_by_its_hevc_brand_and_avif_is_left_alone() {
        assert!(is_heic(&ftyp(b"heic", &[])));
        assert!(is_heic(&ftyp(b"mif1", &[b"miaf", b"heic"])));
        assert!(!is_heic(&ftyp(b"mif1", &[b"miaf", b"avif"])));
        assert!(!is_heic(&ftyp(b"avif", &[])));
        assert!(!is_heic(b"\x89PNG\r\n\x1a\n\0\0\0\0\0\0\0\0"));
        assert!(!is_heic(b"short"));
    }

    /// Un HEIC que pasa del tope se sube crudo, y uno que cabe se convierte.
    ///
    /// Roturas que atrapa: decodificar un fichero de cientos de MB; dejar
    /// sin convertir uno que sí cabe; tocar lo que no es HEIC.
    #[test]
    fn a_heic_over_the_cap_goes_raw() {
        assert_eq!(heic_step(false, 10), HeicStep::Keep);
        assert_eq!(heic_step(true, HEIC_MAX_BYTES), HeicStep::Convert);
        assert_eq!(heic_step(true, HEIC_MAX_BYTES + 1), HeicStep::Raw);
        assert!(pixels_fit(8000, 6000));
        assert!(!pixels_fit(10_000, 10_000));
        assert!(!pixels_fit(0, 10));
    }

    #[test]
    fn the_jpeg_takes_the_stem_of_the_photo() {
        assert_eq!(jpeg_name("foto.HEIC"), "foto.jpg");
        assert_eq!(jpeg_name("IMG.1234.heic"), "IMG.1234.jpg");
        assert_eq!(jpeg_name("sin-extension"), "sin-extension.jpg");
        assert_eq!(jpeg_name(".heic"), "photo.jpg");
    }

    fn fake_jpeg(_: &[u8]) -> Option<Vec<u8>> {
        Some(b"\xff\xd8\xff\xe0jpeg".to_vec())
    }
    fn fake_garbage(_: &[u8]) -> Option<Vec<u8>> {
        Some(b"no es una imagen".to_vec())
    }
    fn none(_: &[u8]) -> Option<Vec<u8>> {
        None
    }

    /// Se sube el JPEG si el decodificador lo dio; si no sabe, o devuelve
    /// algo que no es un JPEG, se sube el fichero crudo con su nombre.
    ///
    /// Roturas que atrapa: perder la foto cuando no se pudo convertir; subir
    /// como «.jpg» algo que no lo es; convertir lo que no es HEIC.
    #[test]
    fn what_cannot_be_converted_is_uploaded_as_it_came() {
        let heic = ftyp(b"heic", &[]);
        let (name, bytes) = prepare_upload("a.heic".into(), heic.clone(), Some(fake_jpeg));
        assert_eq!((name.as_str(), &bytes[..3]), ("a.jpg", &b"\xff\xd8\xff"[..]));
        for decoder in [None, Some(none as HeicDecoder), Some(fake_garbage as HeicDecoder)] {
            assert_eq!(prepare_upload("a.heic".into(), heic.clone(), decoder), ("a.heic".to_string(), heic.clone()));
        }
        let png = b"\x89PNG\r\n\x1a\n and more".to_vec();
        assert_eq!(prepare_upload("a.png".into(), png.clone(), Some(fake_jpeg)), ("a.png".to_string(), png));
    }
}
