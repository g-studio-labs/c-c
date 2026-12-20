import { isTauri } from "@/lib/platform";
import { apiUrl } from "@/lib/api";
import { currentMediaTicket } from "@/lib/url-ticket";

const inTauri = isTauri;

/**
 * Si la app de escritorio carga los adjuntos por su esquema propio.
 *
 * Siempre, salvo cuando la sirve el servidor de desarrollo de Vite: ahí la
 * página es `http://localhost:1420`, y WebKitGTK no deja cargar `cacmedia://`
 * desde un origen http («Unsafe attempt to load URL … Domains, protocols and
 * ports must match»). La petición ni llegaba a Rust, y en `bun tauri dev`
 * ninguna imagen subida se veía (20-oct-2026). En desarrollo va como la web:
 * del backend, con el pase de adjuntos en la URL.
 *
 * Por el modo de Vite y no por el protocolo de la página: la app instalada en
 * Windows también se sirve por http (`http://tauri.localhost`), y ahí el
 * esquema sí carga.
 */
export function viaMediaScheme(tauri: boolean = inTauri, mode: string = import.meta.env.MODE): boolean {
  return tauri && mode !== "development";
}

/** Must match media::SCHEME in the Rust core. */
const MEDIA_SCHEME = "cacmedia";

/**
 * Tauri's own helper, imported lazily-ish: it builds the platform-correct URL
 * (`cacmedia://localhost/…` on Linux and macOS, `http://cacmedia.localhost/…`
 * on Windows), which is not something to hand-roll.
 */
export function convertFileSrc(path: string, scheme: string): string {
  const w = window as unknown as { __TAURI_INTERNALS__?: { convertFileSrc?: (p: string, s: string) => string } };
  const convert = w.__TAURI_INTERNALS__?.convertFileSrc;
  return convert ? convert(path, scheme) : path;
}

/**
 * Canonical form of an attachment reference: the backend path, no origin and no
 * credentials. This is what gets stored in markdown, so a description written
 * against production still resolves in a local build — and so a token can never
 * end up persisted in the database.
 *
 * Returns null for anything that isn't one of our attachment references.
 */
export function attachmentPath(src: string | undefined): string | null {
  if (!src) return null;

  let path = src;
  // The editor renders images through mediaSrc(), and a DOM round-trip (paste,
  // undo, re-parse) can feed that rendered value back into the node's own attrs.
  // Absolute forms therefore have to be accepted and normalized, not ignored.
  const base = apiUrl("");
  if (path.startsWith(base)) path = path.slice(base.length);
  else if (/^https?:\/\//.test(path)) {
    try {
      const u = new URL(path);
      path = u.pathname + u.search;
    } catch {
      return null;
    }
  }
  if (!path.startsWith("/api/")) return null;

  // Drop any credential that rode along; it's re-added at render time.
  const [p, query = ""] = path.split("?");
  const params = new URLSearchParams(query);
  params.delete("token");
  const rest = params.toString();
  return rest ? `${p}?${rest}` : p;
}

/**
 * Resolves a stored media reference into something the webview can actually
 * load.
 *
 * Attachments live in a private bucket, so they are served by our own proxy.
 * Two things are missing from the stored path at render time: the backend
 * origin, and credentials — an `<img>`/`<a>` cannot set an Authorization
 * header, so the token rides the query string (the proxy accepts it there, same
 * as the report image proxy and the SSE stream).
 *
 * Anything that isn't ours (an external URL someone pasted) is returned as-is.
 */
export function mediaSrc(src: string | undefined): string | undefined {
  const path = attachmentPath(src);
  if (!path) return src;

  // In the app the bytes come through our own URI scheme, whose handler adds the
  // Authorization header in Rust — an <img> can't, which is why the token used
  // to ride the query string and end up in the server's access log.
  if (viaMediaScheme()) return convertFileSrc(path, MEDIA_SCHEME);

  // En el navegador no hay esquema propio: la credencial va en la URL, y por eso
  // es un pase de adjuntos y no el token de acceso (ver lib/url-ticket.ts). Un
  // pase que acabe en un log sólo abre adjuntos, y media hora.
  const ticket = currentMediaTicket();
  if (!ticket) return apiUrl(path);
  const sep = path.includes("?") ? "&" : "?";
  return apiUrl(path) + `${sep}token=${encodeURIComponent(ticket)}`;
}

/**
 * Opens a non-image attachment.
 *
 * A `cacmedia://` URL only means something inside this webview, so a download
 * can't just be handed to the OS browser: Rust fetches it with the header,
 * writes a temp file and lets the system open it with the right app.
 */
export async function openAttachment(url: string, fileName: string): Promise<void> {
  const path = attachmentPath(url);
  if (!path) {
    // An external link someone pasted: hand it to the browser as-is.
    const { openExternal } = await import("@/lib/platform");
    await openExternal(url);
    return;
  }
  if (!inTauri) {
    window.open(mediaSrc(url), "_blank");
    return;
  }
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke("open_attachment", { path, fileName });
}

/**
 * Guarda un adjunto en el disco. En el escritorio, en Descargas, y devuelve
 * dónde quedó (lo baja Rust con la cabecera, ver `save_attachment`); en la web
 * lo baja el navegador y no hay ruta que devolver.
 */
export async function saveAttachment(url: string, fileName: string): Promise<string | null> {
  const path = attachmentPath(url);
  if (!path) throw new Error("Not an attachment path");
  const base = fileName.slice(Math.max(fileName.lastIndexOf("/"), fileName.lastIndexOf("\\")) + 1)
    .replaceAll(/["\r\n\0]/g, "_")
    .replace(/[.\s]+$/u, "")
    .replace(/^[.\s]+/u, "") || "file";
  if (!inTauri) {
    const a = document.createElement("a");
    a.href = mediaSrc(url) ?? url;
    a.download = base;
    a.click();
    return null;
  }
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<string>("save_attachment", { path, fileName: base });
}

/**
 * Si un enlace es un PDF adjunto, que se enseña en el visor de la app y no se
 * manda fuera. La URL de un adjunto acaba en `/raw` y no dice su tipo, así que
 * también cuenta el texto del enlace, que es el nombre del fichero.
 */
export function isPdfAttachment(href: string | undefined, label: string): boolean {
  if (!href || !attachmentPath(href)) return false;
  const pdf = /\.pdf(\?|#|$)/i;
  return pdf.test(label.trim()) || pdf.test(href);
}

export function isZipAttachmentPath(href: string | undefined, label: string): boolean {
  if (!href || !attachmentPath(href)) return false;
  const zip = /\.zip(\?|#|$)/i;
  return zip.test(label.trim()) || zip.test(href);
}

export type LinkClick = "preview-pdf" | "preview-zip" | "open-file" | "follow";

/**
 * Qué hace un clic en un enlace dentro del editor: **abrirlo**, como en Notion.
 *
 * - Un **adjunto**: un PDF en el visor de la app, lo demás con el programa del
 *   sistema.
 * - Cualquier otro enlace se sigue (una página dentro de la app, uno de fuera
 *   en el navegador).
 *
 * Hasta el 27-oct-2026 un clic normal ponía el cursor y había que abrir con
 * Ctrl/⌘ (como Obsidian). jose no lo encontraba: el enlace no parecía un
 * enlace. Ahora el texto de un enlace se edita desde la burbuja que sale al
 * pasar por encima (`LinkBubble`), o llegando con el teclado.
 *
 * Y en ningún caso navega la ventana: eso lo hace quien llama, siempre.
 */
export function linkClickAction(href: string, label: string): LinkClick {
  if (attachmentPath(href)) {
    if (isPdfAttachment(href, label)) return "preview-pdf";
    if (isZipAttachmentPath(href, label)) return "preview-zip";
    return "open-file";
  }
  return "follow";
}

