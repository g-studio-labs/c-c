import { describe, expect, it, vi } from "vitest";
import { HEIC_LIMITS, convertHeic, convertHeicInForm, heicStep, isHeicHeader, jpegName, pixelsFit, type DecodedImage, type HeicDecoder } from "./heic";

/**
 * La decisión de pasar un HEIC a JPEG antes de subirlo (command-and-control-629,
 * decisión adc0b687). La decodificación de verdad no se prueba aquí (jsdom no
 * tiene lienzo ni decodificador): los decodificadores son de mentira, y lo que
 * se prueba es qué se sube.
 */

function ftyp(major: string, ...compatible: string[]): Uint8Array {
  const size = 16 + 4 * compatible.length;
  const text = `ftyp${major}\0\0\0\0${compatible.join("")}`;
  const out = new Uint8Array(size + 8);
  out.set([0, 0, 0, size]);
  for (let i = 0; i < text.length; i++) out[4 + i] = text.charCodeAt(i);
  return out;
}

const heicFile = (name = "IMG_0042.HEIC", size?: number) => {
  const head = ftyp("heic", "mif1", "heic");
  const file = new File([head], name, { type: "" });
  if (size !== undefined) Object.defineProperty(file, "size", { value: size });
  return file;
};

function decoded(width = 4032, height = 3024, jpeg = new Blob(["jpeg-bytes"], { type: "image/jpeg" })) {
  const image: DecodedImage & { released: boolean } = {
    width,
    height,
    released: false,
    toJpeg: vi.fn(async () => jpeg),
    release() {
      image.released = true;
    },
  };
  return image;
}

describe("qué es un HEIC", () => {
  // Roturas que atrapa: aceptar AVIF (la marca genérica `mif1` sola); no
  // mirar las marcas compatibles.
  it("lo dicen los bytes de su caja ftyp, como en el servidor", () => {
    expect(isHeicHeader(ftyp("heic"))).toBe(true);
    expect(isHeicHeader(ftyp("hevc", "msf1"))).toBe(true);
    expect(isHeicHeader(ftyp("mif1", "miaf", "heic"))).toBe(true);
    expect(isHeicHeader(ftyp("msf1", "hevc"))).toBe(true);
    expect(isHeicHeader(ftyp("avif", "mif1"))).toBe(false);
    expect(isHeicHeader(ftyp("mif1", "avif", "miaf"))).toBe(false);
    expect(isHeicHeader(ftyp("isom", "mp41"))).toBe(false);
    expect(isHeicHeader(new TextEncoder().encode("\x89PNG\r\n\x1a\n-png-and-more"))).toBe(false);
  });
});

describe("la decisión antes de decodificar", () => {
  // Roturas que atrapa: convertir lo que no es HEIC; quitar el tope de
  // tamaño; dejar de convertir uno que cabe.
  it("convierte un HEIC que cabe, sube crudo uno que no, y deja lo demás", () => {
    expect(heicStep(false, 10)).toBe("keep");
    expect(heicStep(true, HEIC_LIMITS.maxBytes)).toBe("convert");
    expect(heicStep(true, HEIC_LIMITS.maxBytes + 1)).toBe("raw");
  });

  // Rotura que atrapa: quitar o correr el tope de píxeles.
  it("no pinta más píxeles que el tope", () => {
    expect(pixelsFit(8064, 6048)).toBe(true); // 48 MP de un iPhone
    expect(pixelsFit(HEIC_LIMITS.maxPixels, 1)).toBe(true);
    expect(pixelsFit(HEIC_LIMITS.maxPixels + 1, 1)).toBe(false);
    expect(pixelsFit(0, 100)).toBe(false);
  });

  it("foto.HEIC se sube como foto.jpg", () => {
    expect(jpegName("foto.HEIC")).toBe("foto.jpg");
    expect(jpegName("IMG_0042.heif")).toBe("IMG_0042.jpg");
    expect(jpegName("sin extension")).toBe("sin extension.jpg");
    expect(jpegName(".heic")).toBe("photo.jpg");
  });
});

describe("convertHeic", () => {
  // Rotura que atrapa: decodificar (o renombrar) un fichero que no es HEIC.
  it("no toca lo que no es HEIC, ni le pregunta a ningún decodificador", async () => {
    const decode = vi.fn<HeicDecoder>();
    const pdf = new File(["%PDF-1.7"], "cotizacion.pdf", { type: "application/pdf" });
    const disguised = new File([ftyp("avif", "mif1")], "foto.heic");
    expect(await convertHeic(pdf, [decode])).toBe(pdf);
    expect(await convertHeic(disguised, [decode])).toBe(disguised);
    expect(decode).not.toHaveBeenCalled();
  });

  // Roturas que atrapa: no convertir; perder el nombre; otra calidad; no
  // soltar la imagen.
  it("pasa un HEIC a JPEG con el navegador, calidad 0.92 y nombre .jpg", async () => {
    const image = decoded();
    const libheif = vi.fn<HeicDecoder>();
    const out = await convertHeic(heicFile(), [async () => image, libheif]);
    expect(out.name).toBe("IMG_0042.jpg");
    expect(out.type).toBe("image/jpeg");
    expect(await out.text()).toBe("jpeg-bytes");
    expect(image.toJpeg).toHaveBeenCalledWith(0.92);
    expect(image.released).toBe(true);
    expect(libheif).not.toHaveBeenCalled();
  });

  // Rotura que atrapa: no caer a libheif cuando el navegador no sabe.
  it("si el navegador no sabe, prueba libheif", async () => {
    const image = decoded();
    const out = await convertHeic(heicFile(), [async () => Promise.reject(new Error("no heic")), async () => image]);
    expect(out.name).toBe("IMG_0042.jpg");
  });

  // Rotura que atrapa: perder la subida cuando nadie lo sabe leer.
  it("si nadie lo sabe leer, se sube crudo", async () => {
    const file = heicFile();
    expect(await convertHeic(file, [async () => null, async () => Promise.reject(new Error("broken"))])).toBe(file);
  });

  // Rotura que atrapa: decodificar un fichero por encima del tope.
  it("uno por encima del tope de tamaño se sube crudo sin decodificar", async () => {
    const decode = vi.fn<HeicDecoder>();
    const file = heicFile("big.heic", HEIC_LIMITS.maxBytes + 1);
    expect(await convertHeic(file, [decode])).toBe(file);
    expect(decode).not.toHaveBeenCalled();
  });

  // Rotura que atrapa: pintar en el lienzo una imagen por encima del tope de
  // píxeles.
  it("uno por encima del tope de píxeles se sube crudo sin pintarlo", async () => {
    const image = decoded(10_000, 10_000);
    const file = heicFile();
    expect(await convertHeic(file, [async () => image])).toBe(file);
    expect(image.toJpeg).not.toHaveBeenCalled();
    expect(image.released).toBe(true);
  });
});

describe("convertHeicInForm", () => {
  // Roturas que atrapa: no convertir los ficheros del formulario; perder los
  // campos de texto o su orden.
  it("cambia sólo los HEIC, y deja los demás campos como estaban", async () => {
    const form = new FormData();
    form.set("body", "hola");
    form.append("images", heicFile("a.heic"));
    form.append("images", new File(["%PDF"], "b.pdf"));
    const out = await convertHeicInForm(form, [async () => decoded()]);
    const entries = [...out.entries()];
    expect(entries.map(([k]) => k)).toEqual(["body", "images", "images"]);
    expect(entries[0][1]).toBe("hola");
    expect((entries[1][1] as File).name).toBe("a.jpg");
    expect((entries[2][1] as File).name).toBe("b.pdf");
  });

  it("sin HEIC devuelve el mismo formulario", async () => {
    const form = new FormData();
    form.append("file", new File(["%PDF"], "b.pdf"));
    expect(await convertHeicInForm(form, [])).toBe(form);
  });
});
