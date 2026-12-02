/**
 * Las fotos HEIC (las de un iPhone o un Mac) se pasan a JPEG aquí, antes de
 * subirlas (command-and-control-629, decisión adc0b687). El servidor no
 * decodifica HEIC: uno dentro del API se tumbaba con una secuencia de 8 KB.
 * Una decodificación que explota se queda en el navegador de quien sube.
 *
 * Primero el decodificador del navegador (Safari sabe); si no sabe, libheif
 * (WASM, LGPL-3.0), que se carga sólo entonces. Lo que no se pueda convertir
 * se sube crudo, y el servidor lo guarda como un fichero, igual que un PDF.
 */

/** Los topes antes de decodificar: más que esto se sube crudo. */
export const HEIC_LIMITS = {
  // El de un fichero de una respuesta (ANSWER_FILES.maxBytes).
  maxBytes: 30 << 20,
  // Un iPhone saca 48 MP como mucho; el lienzo de 4 bytes por píxel ya son 200 MB.
  maxPixels: 50_000_000,
};

export const JPEG_QUALITY = 0.92;

/** Una imagen decodificada, todavía sin pasar a JPEG. */
export interface DecodedImage {
  width: number;
  height: number;
  toJpeg(quality: number): Promise<Blob>;
  release(): void;
}

/** Un decodificador: `null` (o un error) si no sabe leer el fichero. */
export type HeicDecoder = (file: File) => Promise<DecodedImage | null>;

const HEVC_BRANDS = new Set(["heic", "heix", "hevc", "hevx", "heim", "heis"]);

/**
 * HEIC por sus bytes, como el servidor (`domain.SniffImage`): la caja `ftyp`
 * con una marca de HEVC. `mif1` o `msf1` solas no bastan: también las lleva
 * un AVIF, que no se toca.
 */
export function isHeicHeader(head: Uint8Array): boolean {
  if (head.length < 16) return false;
  const text = (at: number) => String.fromCharCode(head[at], head[at + 1], head[at + 2], head[at + 3]);
  if (text(4) !== "ftyp") return false;
  const major = text(8);
  if (HEVC_BRANDS.has(major)) return true;
  if (major !== "mif1" && major !== "msf1") return false;
  const size = Math.min(((head[0] << 24) | (head[1] << 16) | (head[2] << 8) | head[3]) >>> 0, head.length);
  for (let at = 16; at + 4 <= size; at += 4) {
    if (HEVC_BRANDS.has(text(at))) return true;
  }
  return false;
}

export type HeicStep = "keep" | "raw" | "convert";

/**
 * Qué se hace con un fichero antes de decodificar nada: `keep` si no es HEIC
 * (se sube como está), `raw` si lo es pero pasa del tope (se sube crudo, y el
 * servidor lo guarda como fichero), `convert` si se intenta pasar a JPEG.
 */
export function heicStep(isHeic: boolean, bytes: number): HeicStep {
  if (!isHeic) return "keep";
  if (bytes > HEIC_LIMITS.maxBytes) return "raw";
  return "convert";
}

/** Si caben los píxeles de una imagen ya leída, antes de pintarla en un lienzo. */
export function pixelsFit(width: number, height: number): boolean {
  return width > 0 && height > 0 && width * height <= HEIC_LIMITS.maxPixels;
}

/** `foto.HEIC` → `foto.jpg`. */
export function jpegName(name: string): string {
  const stem = name.replace(/\.[^./\\]*$/, "").trim();
  return `${stem || "photo"}.jpg`;
}

async function readHead(file: File): Promise<Uint8Array> {
  return new Uint8Array(await file.slice(0, 64).arrayBuffer());
}

const defaultDecoders: HeicDecoder[] = [
  (file) => import("./heic-decode").then((m) => m.decodeWithBrowser(file)),
  (file) => import("./heic-decode").then((m) => m.decodeWithLibheif(file)),
];

/**
 * El fichero que se sube: el mismo si no es HEIC; un JPEG si lo era y se pudo
 * convertir; el HEIC crudo si no. Nunca falla: lo peor es subir el original.
 */
export async function convertHeic(file: File, decoders: HeicDecoder[] = defaultDecoders): Promise<File> {
  let head: Uint8Array;
  try {
    head = await readHead(file);
  } catch {
    return file;
  }
  if (heicStep(isHeicHeader(head), file.size) !== "convert") return file;
  for (const decode of decoders) {
    let image: DecodedImage | null = null;
    try {
      image = await decode(file);
    } catch {
      image = null;
    }
    if (!image) continue;
    try {
      if (!pixelsFit(image.width, image.height)) return file;
      const jpeg = await image.toJpeg(JPEG_QUALITY);
      return new File([jpeg], jpegName(file.name), { type: "image/jpeg", lastModified: file.lastModified });
    } catch {
      // Lo leyó pero no lo pudo pintar: que pruebe el siguiente.
    } finally {
      image.release();
    }
  }
  return file;
}

/**
 * Un formulario con sus HEIC ya en JPEG. El mismo objeto si no lleva ninguno
 * que convertir, para no copiar ficheros grandes porque sí.
 */
export async function convertHeicInForm(form: FormData, decoders?: HeicDecoder[]): Promise<FormData> {
  const entries = [...form.entries()];
  // De uno en uno: ocho fotos en píxeles a la vez son más de un giga.
  const converted: FormDataEntryValue[] = [];
  for (const [, value] of entries) {
    converted.push(typeof value === "string" ? value : await convertHeic(value, decoders));
  }
  if (converted.every((v, i) => v === entries[i][1])) return form;
  const out = new FormData();
  entries.forEach(([key], i) => {
    const value = converted[i];
    if (typeof value === "string") out.append(key, value);
    else out.append(key, value, value.name);
  });
  return out;
}
