//! HEIC → JPEG con ImageIO, el del sistema (command-and-control-631).
//!
//! El backend no decodifica HEIC: cada cliente convierte antes de subir. En
//! macOS el decodificador ya está en el sistema, así que no entra ninguna
//! dependencia (ni AGPL) en el binario: se enlaza con los frameworks por FFI.
//! La orientación del fichero se aplica al decodificar
//! (`kCGImageSourceCreateThumbnailWithTransform`) y el resultado sale como JPEG
//! de calidad 0,92, igual que en la web y en Tauri (command-and-control-629).

use std::ffi::{c_char, c_void, CStr};
use std::ptr;

type Ref = *const c_void;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFBooleanTrue: Ref;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
    fn CFRelease(item: Ref);
    fn CFDataCreate(alloc: Ref, bytes: *const u8, len: isize) -> Ref;
    fn CFDataCreateMutable(alloc: Ref, capacity: isize) -> Ref;
    fn CFDataGetLength(data: Ref) -> isize;
    fn CFDataGetBytePtr(data: Ref) -> *const u8;
    fn CFDictionaryCreate(alloc: Ref, keys: *const Ref, values: *const Ref, count: isize, key_cb: *const u8, value_cb: *const u8) -> Ref;
    fn CFDictionaryGetValue(dict: Ref, key: Ref) -> Ref;
    fn CFNumberCreate(alloc: Ref, kind: isize, value: *const c_void) -> Ref;
    fn CFNumberGetValue(number: Ref, kind: isize, value: *mut c_void) -> bool;
    fn CFStringCreateWithCString(alloc: Ref, text: *const c_char, encoding: u32) -> Ref;
}

#[link(name = "ImageIO", kind = "framework")]
extern "C" {
    static kCGImageSourceCreateThumbnailFromImageAlways: Ref;
    static kCGImageSourceCreateThumbnailWithTransform: Ref;
    static kCGImageSourceThumbnailMaxPixelSize: Ref;
    static kCGImagePropertyPixelWidth: Ref;
    static kCGImagePropertyPixelHeight: Ref;
    static kCGImageDestinationLossyCompressionQuality: Ref;
    fn CGImageSourceCreateWithData(data: Ref, options: Ref) -> Ref;
    fn CGImageSourceGetStatus(source: Ref) -> i32;
    fn CGImageSourceGetCount(source: Ref) -> usize;
    fn CGImageSourceCopyPropertiesAtIndex(source: Ref, index: usize, options: Ref) -> Ref;
    fn CGImageSourceCreateThumbnailAtIndex(source: Ref, index: usize, options: Ref) -> Ref;
    fn CGImageDestinationCreateWithData(data: Ref, kind: Ref, count: usize, options: Ref) -> Ref;
    fn CGImageDestinationAddImage(dest: Ref, image: Ref, properties: Ref);
    fn CGImageDestinationFinalize(dest: Ref) -> bool;
}

const UTF8: u32 = 0x0800_0100;
const SINT64: isize = 4;
const FLOAT64: isize = 6;
/// `kCGImageStatusComplete`.
const IMAGE_STATUS_COMPLETE: i32 = 0;
const QUALITY: f64 = 0.92;

/// Un objeto de Core Foundation que se suelta al salir, también si algo falla
/// a medio camino.
struct Owned(Ref);

impl Owned {
    /// `None` si ImageIO devolvió nulo (no sabe leerlo).
    fn new(raw: Ref) -> Option<Self> {
        (!raw.is_null()).then_some(Self(raw))
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: lo creó una función `Create`/`Copy` y sólo se suelta aquí.
        unsafe { CFRelease(self.0) }
    }
}

fn dictionary(entries: &[(Ref, Ref)]) -> Option<Owned> {
    let keys: Vec<Ref> = entries.iter().map(|entry| entry.0).collect();
    let values: Vec<Ref> = entries.iter().map(|entry| entry.1).collect();
    // SAFETY: las dos tablas miden lo mismo y viven durante la llamada; el
    // diccionario retiene claves y valores.
    Owned::new(unsafe {
        CFDictionaryCreate(
            ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            keys.len() as isize,
            ptr::addr_of!(kCFTypeDictionaryKeyCallBacks),
            ptr::addr_of!(kCFTypeDictionaryValueCallBacks),
        )
    })
}

fn number<T>(kind: isize, value: &T) -> Option<Owned> {
    // SAFETY: `value` es del tamaño que dice `kind` (i64 o f64) y vive durante la llamada.
    Owned::new(unsafe { CFNumberCreate(ptr::null(), kind, (value as *const T).cast()) })
}

/// Ancho y alto en píxeles del primer fotograma, sin decodificarlo.
fn pixel_size(source: &Owned) -> Option<(u32, u32)> {
    // SAFETY: `source` es válido; las claves son constantes del sistema y
    // los valores que devuelve el diccionario son de él (no se sueltan).
    unsafe {
        let properties = Owned::new(CGImageSourceCopyPropertiesAtIndex(source.0, 0, ptr::null()))?;
        let read = |key: Ref| -> Option<u32> {
            let value = CFDictionaryGetValue(properties.0, key);
            if value.is_null() {
                return None;
            }
            let mut out: i64 = 0;
            CFNumberGetValue(value, SINT64, ptr::addr_of_mut!(out).cast()).then_some(())?;
            u32::try_from(out).ok()
        };
        Some((read(kCGImagePropertyPixelWidth)?, read(kCGImagePropertyPixelHeight)?))
    }
}

/// Los bytes de un JPEG con la foto ya girada, o `None` si ImageIO no sabe
/// leerla o no cabe (`cac_core::heic::pixels_fit`): entonces se sube cruda.
pub fn heic_to_jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
    // SAFETY: todo objeto que ImageIO o Core Foundation crea queda en un
    // `Owned`; los punteros que se les pasan viven durante cada llamada.
    unsafe {
        let data = Owned::new(CFDataCreate(ptr::null(), bytes.as_ptr(), isize::try_from(bytes.len()).ok()?))?;
        eprintln!("T data");
        let source = Owned::new(CGImageSourceCreateWithData(data.0, ptr::null()))?;
        eprintln!("T source");
        // Algo que no es una imagen también da un `source`: pedirle las
        // propiedades revienta ImageIO con SIGTRAP en macOS (visto en los
        // ejecutores de GitHub), así que sólo se sigue con uno completo.
        if CGImageSourceGetStatus(source.0) != IMAGE_STATUS_COMPLETE || CGImageSourceGetCount(source.0) == 0 {
            return None;
        }
        let (width, height) = pixel_size(&source)?;
        if !cac_core::heic::pixels_fit(width, height) {
            return None;
        }
        // El lado mayor tal cual: con la transformación aplicada es el mismo
        // aunque la foto gire, y no se reduce nada.
        let longest = i64::from(width.max(height));
        let max_pixels = number(SINT64, &longest)?;
        let options = dictionary(&[
            (kCGImageSourceCreateThumbnailFromImageAlways, kCFBooleanTrue),
            (kCGImageSourceCreateThumbnailWithTransform, kCFBooleanTrue),
            (kCGImageSourceThumbnailMaxPixelSize, max_pixels.0),
        ])?;
        eprintln!("T size {width}x{height}");
        let image = Owned::new(CGImageSourceCreateThumbnailAtIndex(source.0, 0, options.0))?;

        eprintln!("T decoded");
        let jpeg_type = Owned::new(CFStringCreateWithCString(ptr::null(), CStr::from_bytes_with_nul_unchecked(b"public.jpeg\0").as_ptr(), UTF8))?;
        let out = Owned::new(CFDataCreateMutable(ptr::null(), 0))?;
        let destination = Owned::new(CGImageDestinationCreateWithData(out.0, jpeg_type.0, 1, ptr::null()))?;
        let quality = number(FLOAT64, &QUALITY)?;
        let properties = dictionary(&[(kCGImageDestinationLossyCompressionQuality, quality.0)])?;
        CGImageDestinationAddImage(destination.0, image.0, properties.0);
        eprintln!("T added");
        if !CGImageDestinationFinalize(destination.0) {
            return None;
        }
        let len = usize::try_from(CFDataGetLength(out.0)).ok()?;
        let jpeg = std::slice::from_raw_parts(CFDataGetBytePtr(out.0), len).to_vec();
        (!jpeg.is_empty()).then_some(jpeg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Una muestra HEIC pequeña (la misma del backend) sale como JPEG con sus
    /// medidas, y algo que no es una imagen no se convierte.
    ///
    /// Roturas que atrapa: no enlazar ImageIO, devolver bytes que no son JPEG,
    /// perder la imagen al volcarla, convertir basura.
    #[test]
    fn a_sample_heic_becomes_a_jpeg() {
        let heic = include_bytes!("../tests/fixtures/tiny.heic");
        let jpeg = heic_to_jpeg(heic).expect("ImageIO reads the sample");
        assert_eq!(cac_core::image_type(&jpeg), Some("image/jpeg"));
        let data = Owned::new(unsafe { CFDataCreate(ptr::null(), jpeg.as_ptr(), jpeg.len() as isize) }).unwrap();
        let source = Owned::new(unsafe { CGImageSourceCreateWithData(data.0, ptr::null()) }).unwrap();
        assert!(pixel_size(&source).is_some_and(|(w, h)| w > 0 && h > 0));
        assert_eq!(heic_to_jpeg(b"not an image at all"), None);
    }
}
