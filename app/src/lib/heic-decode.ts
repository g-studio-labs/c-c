/**
 * Los decodificadores de verdad de `heic.ts`. En un módulo aparte para que
 * se cargue sólo cuando llega un HEIC, y libheif (1,4 MB de WASM) más tarde
 * todavía, sólo si el navegador no sabe. No se prueban en jsdom: no hay
 * lienzo ni decodificador; la decisión está probada en `heic.test.ts`.
 */
import type { DecodedImage } from "./heic";

function canvasToJpeg(canvas: HTMLCanvasElement, quality: number): Promise<Blob> {
  return new Promise((resolve, reject) => {
    canvas.toBlob((blob) => (blob ? resolve(blob) : reject(new Error("toBlob"))), "image/jpeg", quality);
  });
}

function canvasOf(width: number, height: number): [HTMLCanvasElement, CanvasRenderingContext2D] {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("no 2d context");
  return [canvas, ctx];
}

/** El del navegador (Safari, WebKit en macOS). Aplica la orientación del fichero. */
export async function decodeWithBrowser(file: File): Promise<DecodedImage | null> {
  if (typeof createImageBitmap !== "function") return null;
  const bitmap = await createImageBitmap(file, { imageOrientation: "from-image" });
  return {
    width: bitmap.width,
    height: bitmap.height,
    async toJpeg(quality) {
      const [canvas, ctx] = canvasOf(bitmap.width, bitmap.height);
      ctx.drawImage(bitmap, 0, 0);
      try {
        return await canvasToJpeg(canvas, quality);
      } finally {
        canvas.width = canvas.height = 0;
      }
    },
    release: () => bitmap.close(),
  };
}

interface HeifImage {
  get_width(): number;
  get_height(): number;
  is_primary(): boolean;
  display(target: ImageData, done: (data: ImageData | null) => void): void;
  free(): void;
}

interface Libheif {
  HeifDecoder: new () => { decode(data: Uint8Array): HeifImage[] };
}

let libheif: Promise<Libheif> | null = null;

/**
 * libheif-js tal como se publica: su `libheif.wasm` va como fichero aparte
 * (Vite lo copia sin tocar) y se compila en asíncrono, que compilar en el
 * hilo principal lo frenan los navegadores. Necesita `'wasm-unsafe-eval'` en
 * la CSP (desktop-csp.test.ts, web-csp.test.ts).
 */
function loadLibheif(): Promise<Libheif> {
  libheif ??= (async () => {
    const [{ default: factory }, { default: wasmUrl }] = await Promise.all([
      import("libheif-js/libheif-wasm/libheif.js"),
      import("libheif-js/libheif-wasm/libheif.wasm?url"),
    ]);
    const res = await fetch(wasmUrl);
    if (!res.ok) throw new Error(`libheif.wasm ${res.status}`);
    const bytes = await res.arrayBuffer();
    return new Promise<Libheif>((resolve, reject) => {
      (factory as (opts: object) => unknown)({
        instantiateWasm(imports: WebAssembly.Imports, done: (i: WebAssembly.Instance, m: WebAssembly.Module) => void) {
          WebAssembly.instantiate(bytes, imports).then((r) => done(r.instance, r.module), reject);
          return {};
        },
        onRuntimeInitialized(this: Libheif) {
          resolve(this);
        },
        onAbort: reject,
      });
    });
  })().catch((e) => {
    libheif = null;
    throw e;
  });
  return libheif;
}

/** libheif en WASM: para Chrome, Firefox y el WebKitGTK de Linux. */
export async function decodeWithLibheif(file: File): Promise<DecodedImage | null> {
  const lib = await loadLibheif();
  const images = new lib.HeifDecoder().decode(new Uint8Array(await file.arrayBuffer()));
  const image = images.find((i) => i.is_primary()) ?? images[0];
  for (const other of images) if (other !== image) other.free();
  if (!image) return null;
  const width = image.get_width();
  const height = image.get_height();
  return {
    width,
    height,
    async toJpeg(quality) {
      const [canvas, ctx] = canvasOf(width, height);
      const data = ctx.createImageData(width, height);
      await new Promise<void>((resolve, reject) => {
        image.display(data, (shown) => (shown ? resolve() : reject(new Error("libheif display"))));
      });
      ctx.putImageData(data, 0, 0);
      try {
        return await canvasToJpeg(canvas, quality);
      } finally {
        canvas.width = canvas.height = 0;
      }
    },
    release: () => image.free(),
  };
}
