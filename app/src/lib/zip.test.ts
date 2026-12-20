import { describe, expect, it, vi } from "vitest";

vi.mock("@/lib/api", () => ({ apiUrl: (p: string) => `https://cac.example${p}` }));

const {
  formatZipBytes,
  isZipAttachment,
  isZipFile,
  safeZipDownloadName,
  safeZipEntryKind,
  zipEntryPath,
  zipListPath,
} = await import("./zip");

describe("zip helpers", () => {
  it("detects zip attachments across surfaces without matching compound extensions", () => {
    expect(isZipFile("captures.zip")).toBe(true);
    expect(isZipFile("captures.ZIP ")).toBe(true);
    expect(isZipFile("captures.zip.exe")).toBe(false);

    expect(isZipAttachment("/api/v1/dm/c1/attachments/a1/raw", "captures.zip")).toBe(true);
    expect(isZipAttachment("/api/v1/notes/n1/attachments/a1/raw", "archive.ZIP")).toBe(true);
    expect(isZipAttachment("/api/v1/tasks/t1/attachments/a1/captures.zip", "download")).toBe(true);
    expect(isZipAttachment("/api/v1/tasks/t1/attachments/a1/raw", "captures.zip.pdf")).toBe(false);
    expect(isZipAttachment("https://example.com/archive.zip", "archive.zip")).toBe(false);
  });

  it("derives zip inspection and single-entry paths from /raw attachment URLs", () => {
    expect(zipListPath("https://cac.example/api/v1/dm/c1/attachments/a1/raw?token=secret")).toBe(
      "/api/v1/dm/c1/attachments/a1/zip",
    );
    expect(zipEntryPath("/api/v1/task-spaces/s1/chat/attachments/a2/raw", 4)).toBe(
      "/api/v1/task-spaces/s1/chat/attachments/a2/zip/entry?index=4",
    );
    expect(zipEntryPath("/api/v1/notes/n1/attachments/a3/raw", 7, { download: true })).toBe(
      "/api/v1/notes/n1/attachments/a3/zip/entry?index=7&download=1",
    );
    expect(zipEntryPath("/api/v1/tasks/t1/attachments/a4/raw", 2, { preview: true })).toBe(
      "/api/v1/tasks/t1/attachments/a4/zip/entry?index=2&preview=1",
    );
    expect(zipListPath("https://evil.example/api/v1/dm/c1/attachments/a1/not-raw")).toBeNull();
  });

  it("never classifies active content as an image even if server metadata claims image", () => {
    for (const file of [
      "index.html",
      "page.htm",
      "icon.svg",
      "app.js",
      "mod.mjs",
      "feed.xml",
      "view.xhtml",
      "evil.html ",
      "evil.SVG.",
      "evil.html\u00a0",
      "evil.SVG.\u00a0",
    ]) {
      const classified = safeZipEntryKind({
        name: file,
        rawPath: file,
        kind: "image",
        activeBlocked: false,
      });
      expect(classified).toEqual({ kind: "text", activeBlocked: true });
    }

    // Replaced control chars/quotes break the extension identically for classification and download, never collapsing into .html.
    for (const obfuscated of ['evil.html"', "evil.ht\x00ml"]) {
      expect(
        safeZipEntryKind({ name: obfuscated, rawPath: obfuscated, kind: "binary", activeBlocked: false }),
      ).toEqual({ kind: "binary", activeBlocked: false });
      expect(safeZipDownloadName(obfuscated)).not.toMatch(/\.html$/i);
    }

    expect(
      safeZipEntryKind({ name: "shot.png", rawPath: "screenshots/shot.png", kind: "image", activeBlocked: false }),
    ).toEqual({ kind: "image", activeBlocked: false });
    expect(
      safeZipEntryKind({ name: "report.pdf", rawPath: "report.pdf", kind: "pdf", activeBlocked: false }),
    ).toEqual({ kind: "pdf", activeBlocked: false });
  });

  it("sanitizes only disk download filenames while preserving byte formatting", () => {
    expect(safeZipDownloadName("../../etc/passwd")).toBe("passwd");
    expect(safeZipDownloadName("/abs/path/..hidden.txt")).toBe("hidden.txt");
    expect(safeZipDownloadName("evil.html ")).toBe("evil.html");
    expect(safeZipDownloadName("evil.SVG.")).toBe("evil.SVG");
    expect(safeZipDownloadName("evil.html\u00a0")).toBe("evil.html");
    expect(safeZipDownloadName("evil.SVG.\u00a0")).toBe("evil.SVG");
    expect(safeZipDownloadName('evil.html"')).toBe("evil.html_");
    expect(safeZipDownloadName("evil.ht\x00ml")).toBe("evil.ht_ml");
    expect(safeZipDownloadName("shot-01.png")).toBe("shot-01.png");
    expect(formatZipBytes(512)).toBe("512 B");
    expect(formatZipBytes(1536)).toBe("1.5 KB");
    expect(formatZipBytes(2 * 1024 * 1024)).toBe("2.0 MB");
  });
});
