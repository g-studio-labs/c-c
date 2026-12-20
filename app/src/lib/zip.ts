import { attachmentPath } from "@/lib/media";

export type ZipEntryKind = "image" | "pdf" | "text" | "binary";

export interface ZipEntry {
  index: number;
  rawPath: string;
  folder: string;
  name: string;
  uncompressedBytes: number;
  compressedBytes: number;
  kind: ZipEntryKind;
  activeBlocked?: boolean;
  contentType: string;
}

export interface ZipListing {
  fileName: string;
  compressedBytes: number;
  uncompressedBytes: number;
  entryCount: number;
  entries: ZipEntry[];
}

export const ZIP_TEXT_PREVIEW_LIMIT_BYTES = 256 * 1024;

const RASTER_IMAGE_EXT = /\.(png|jpe?g|webp|gif)$/i;
const PDF_EXT = /\.pdf$/i;
const ACTIVE_SOURCE_EXT = /\.(html?|svg|mjs|cjs|jsx?|xhtml|xml|xsl|xslt)$/i;
const PLAIN_TEXT_EXT = /\.(md|markdown|txt|csv|tsv|json|log|ya?ml|toml|ini|conf|env|css|sql|go|tsx?|py|rs|sh|rb|java|c|cpp|h)$/i;

export function isZipFile(fileName: string): boolean {
  return /\.zip$/i.test(fileName.trim());
}

export function isZipAttachment(href: string | undefined, label: string): boolean {
  if (!href || !attachmentPath(href)) return false;
  const zip = /\.zip(\?|#|$)/i;
  return zip.test(label.trim()) || zip.test(href);
}

/**
 * Rewrites an attachment `/raw` path into its `/zip` inspection path, keeping
 * literal relative attachment paths only.
 */
export function zipListPath(url: string): string | null {
  const path = attachmentPath(url);
  if (!path) return null;
  const [cleanPath, query = ""] = path.split("?");
  if (!cleanPath.endsWith("/raw")) return null;
  const next = cleanPath.slice(0, -"/raw".length) + "/zip";
  return query ? `${next}?${query}` : next;
}

export function zipEntryPath(
  url: string,
  index: number,
  options?: { download?: boolean; preview?: boolean },
): string | null {
  const path = attachmentPath(url);
  if (!path) return null;
  const [cleanPath] = path.split("?");
  if (!cleanPath.endsWith("/raw")) return null;
  const base = cleanPath.slice(0, -"/raw".length) + "/zip/entry";
  const params = new URLSearchParams({ index: String(index) });
  if (options?.download) params.set("download", "1");
  if (options?.preview) params.set("preview", "1");
  return `${base}?${params.toString()}`;
}

// Shared normalization ensures extension classification and disk download names agree on replaced control chars and trailing Unicode whitespace/dots.
function normalizeZipEntryName(rawName: string): string {
  const slashIdx = Math.max(rawName.lastIndexOf("/"), rawName.lastIndexOf("\\"));
  const base = slashIdx >= 0 ? rawName.slice(slashIdx + 1) : rawName;
  return base.replaceAll(/["\r\n\0]/g, "_").replace(/[.\s]+$/u, "");
}

/**
 * Client-side defense in depth: active files (.html, .svg, .js, .xml) must
 * never be treated as renderable images or documents even if metadata says so.
 */
export function safeZipEntryKind(entry: Pick<ZipEntry, "name" | "rawPath" | "kind" | "activeBlocked">): {
  kind: ZipEntryKind;
  activeBlocked: boolean;
} {
  const target = normalizeZipEntryName(entry.name || entry.rawPath);
  if (ACTIVE_SOURCE_EXT.test(target)) {
    return { kind: "text", activeBlocked: true };
  }
  if (entry.kind === "image" && RASTER_IMAGE_EXT.test(target)) {
    return { kind: "image", activeBlocked: false };
  }
  if (entry.kind === "pdf" && PDF_EXT.test(target)) {
    return { kind: "pdf", activeBlocked: false };
  }
  if (entry.kind === "text" || PLAIN_TEXT_EXT.test(target)) {
    return { kind: "text", activeBlocked: Boolean(entry.activeBlocked) };
  }
  return { kind: "binary", activeBlocked: false };
}

/**
 * Extracts a safe basename only when saving to disk; UI tables always show the
 * raw entry path verbatim without resolving `..` or leading slashes.
 */
export function safeZipDownloadName(rawName: string): string {
  const base = normalizeZipEntryName(rawName).replace(/^[.\s]+/u, "");
  return base || "file";
}

export function formatZipBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "0 B";
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(bytes < 10 * 1024 ? 1 : 0)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}
