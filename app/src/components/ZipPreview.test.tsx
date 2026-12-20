import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

const { apiGet, apiGetText, saveAttachment, openAttachment } = vi.hoisted(() => ({
  apiGet: vi.fn(),
  apiGetText: vi.fn(),
  saveAttachment: vi.fn(async () => null),
  openAttachment: vi.fn(async () => {}),
}));

vi.mock("@/lib/api", () => ({
  api: {
    get: apiGet,
    getText: apiGetText,
  },
  apiUrl: (p: string) => `https://cac.example${p}`,
}));

vi.mock("@/lib/media", async (orig) => {
  const actual = await orig<typeof import("@/lib/media")>();
  return {
    ...actual,
    mediaSrc: (u?: string) => (u ? `https://cac.example${u}` : undefined),
    saveAttachment,
    openAttachment,
  };
});

vi.mock("@/components/PdfPreview", () => ({
  default: ({ url, fileName, onClose }: { url: string; fileName: string; onClose: () => void }) => (
    <div data-testid="nested-pdf-preview" data-url={url}>
      <span>{fileName}</span>
      <button type="button" onClick={onClose}>
        Close PDF
      </button>
    </div>
  ),
}));

const { default: ZipPreview } = await import("./ZipPreview");
const { default: Markdown } = await import("@/components/markdown/Markdown");
const { initI18n } = await import("@/lib/i18n");

initI18n("en");

beforeEach(() => {
  apiGet.mockReset();
  apiGetText.mockReset();
  saveAttachment.mockClear();
  openAttachment.mockClear();
});

afterEach(() => {
  cleanup();
});

describe("ZipPreview", () => {
  it("opens a 90-image zip from a DM markdown attachment and navigates the gallery without downloading the archive", async () => {
    const entries = Array.from({ length: 90 }, (_, i) => ({
      index: i,
      rawPath: `screenshots/shot-${String(i + 1).padStart(2, "0")}.png`,
      folder: "screenshots",
      name: `shot-${String(i + 1).padStart(2, "0")}.png`,
      uncompressedBytes: 120_000,
      compressedBytes: 80_000,
      kind: "image" as const,
      contentType: "image/png",
    }));

    apiGet.mockResolvedValue({
      success: true,
      data: {
        fileName: "crossfire-ux.zip",
        compressedBytes: 7_200_000,
        uncompressedBytes: 10_800_000,
        entryCount: 90,
        entries,
      },
    });

    render(<Markdown>{"Here are the captures: [crossfire-ux.zip](/api/v1/dm/c1/attachments/att-90/raw)"}</Markdown>);

    const card = screen.getByRole("button", { name: /crossfire-ux\.zip/i });
    fireEvent.click(card);

    await waitFor(() => {
      expect(apiGet).toHaveBeenCalledWith("/api/v1/dm/c1/attachments/att-90/zip");
    });

    expect(await screen.findByText("shot-01.png")).toBeTruthy();
    expect(screen.getByText("shot-90.png")).toBeTruthy();
    expect(saveAttachment).not.toHaveBeenCalled();

    // Switch to the interactive gallery and walk through screenshots.
    fireEvent.click(screen.getByRole("button", { name: /Gallery \(90\)/i }));

    expect(screen.getByTestId("zip-gallery-counter").textContent).toBe("1 / 90");
    let imgs = document.querySelectorAll("img");
    expect(imgs).toHaveLength(1);
    expect(imgs[0].getAttribute("src")).toBe(
      "https://cac.example/api/v1/dm/c1/attachments/att-90/zip/entry?index=0",
    );

    fireEvent.click(screen.getByRole("button", { name: "Next image" }));
    expect(screen.getByTestId("zip-gallery-counter").textContent).toBe("2 / 90");
    imgs = document.querySelectorAll("img");
    expect(imgs).toHaveLength(1);
    expect(imgs[0].getAttribute("src")).toBe(
      "https://cac.example/api/v1/dm/c1/attachments/att-90/zip/entry?index=1",
    );

    fireEvent.keyDown(window, { key: "ArrowRight" });
    expect(screen.getByTestId("zip-gallery-counter").textContent).toBe("3 / 90");

    fireEvent.click(screen.getByRole("button", { name: "Previous image" }));
    expect(screen.getByTestId("zip-gallery-counter").textContent).toBe("2 / 90");

    fireEvent.keyDown(window, { key: "ArrowLeft" });
    expect(screen.getByTestId("zip-gallery-counter").textContent).toBe("1 / 90");
    expect(saveAttachment).not.toHaveBeenCalled();
  });

  it("never renders html or svg entries as HTML or <img>, showing escaped plain text source instead", async () => {
    apiGet.mockResolvedValue({
      success: true,
      data: {
        fileName: "bundle.zip",
        compressedBytes: 2048,
        uncompressedBytes: 4096,
        entryCount: 4,
        entries: [
          {
            index: 0,
            rawPath: "web/index.html",
            folder: "web",
            name: "index.html",
            uncompressedBytes: 512,
            compressedBytes: 256,
            kind: "text",
            activeBlocked: true,
            contentType: "text/plain; charset=utf-8",
          },
          {
            index: 1,
            rawPath: "web/icon.svg",
            folder: "web",
            name: "icon.svg",
            uncompressedBytes: 256,
            compressedBytes: 128,
            // Even if metadata falsely claims image, client guard blocks SVG from gallery.
            kind: "image",
            activeBlocked: false,
            contentType: "image/svg+xml",
          },
          {
            index: 2,
            rawPath: "img/photo.png",
            folder: "img",
            name: "photo.png",
            uncompressedBytes: 1024,
            compressedBytes: 800,
            kind: "image",
            contentType: "image/png",
          },
          {
            index: 3,
            rawPath: "spec.pdf",
            folder: "",
            name: "spec.pdf",
            uncompressedBytes: 1500,
            compressedBytes: 900,
            kind: "pdf",
            contentType: "application/pdf",
          },
        ],
      },
    });

    const evilHtml = '<html><body><script data-evil="1">alert("xss")</script><h1>Hello</h1></body></html>';
    const evilSvg = '<svg data-evil-svg="1" onload="alert(1)"><circle r="10"/></svg>';
    apiGetText.mockImplementation(async (path: string) => {
      if (path.includes("index=0")) return evilHtml;
      if (path.includes("index=1")) return evilSvg;
      return "";
    });

    render(<ZipPreview url="/api/v1/task-spaces/s1/chat/attachments/a1/raw" fileName="bundle.zip" onClose={() => {}} />);

    await screen.findByText("index.html");

    // Gallery must count only raster image photo.png (1), never icon.svg.
    expect(screen.getByRole("button", { name: "Gallery (1)" })).toBeTruthy();

    const previewButtons = screen.getAllByRole("button", { name: "Preview" });
    fireEvent.click(previewButtons[0]);

    await waitFor(() => {
      expect(apiGetText).toHaveBeenCalledWith("/api/v1/task-spaces/s1/chat/attachments/a1/zip/entry?index=0&preview=1");
    });

    expect(
      await screen.findByText("Plain text preview only — HTML, SVG, XML, and scripts are never executed or rendered inside cac."),
    ).toBeTruthy();
    expect(document.querySelector("script[data-evil]")).toBeNull();
    expect(document.querySelector("iframe")).toBeNull();
    expect(document.body.textContent).toContain(evilHtml);

    fireEvent.click(screen.getByRole("button", { name: "Back to files" }));
    const nextPreviewButtons = await screen.findAllByRole("button", { name: "Preview" });
    fireEvent.click(nextPreviewButtons[1]);

    await waitFor(() => {
      expect(apiGetText).toHaveBeenCalledWith("/api/v1/task-spaces/s1/chat/attachments/a1/zip/entry?index=1&preview=1");
    });
    expect(document.querySelector("svg[data-evil-svg]")).toBeNull();
    expect(document.querySelector('img[src*="index=1"]')).toBeNull();
    expect(document.body.textContent).toContain(evilSvg);

    // Nested PDF preview opens via zip entry endpoint.
    fireEvent.click(screen.getByRole("button", { name: "Back to files" }));
    const allPreviewButtons = await screen.findAllByRole("button", { name: "Preview" });
    fireEvent.click(allPreviewButtons[3]);
    const nestedPdf = await screen.findByTestId("nested-pdf-preview");
    expect(nestedPdf.getAttribute("data-url")).toBe("/api/v1/task-spaces/s1/chat/attachments/a1/zip/entry?index=3");
  });

  it("displays literal traversal paths without resolving them and sanitizes single-file download names", async () => {
    apiGet.mockResolvedValue({
      success: true,
      data: {
        fileName: "paths.zip",
        compressedBytes: 512,
        uncompressedBytes: 1024,
        entryCount: 2,
        entries: [
          {
            index: 0,
            rawPath: "../../etc/passwd",
            folder: "../../etc",
            name: "passwd",
            uncompressedBytes: 120,
            compressedBytes: 90,
            kind: "binary",
            contentType: "application/octet-stream",
          },
          {
            index: 1,
            rawPath: "/abs/notes.txt",
            folder: "/abs",
            name: "notes.txt",
            uncompressedBytes: 64,
            compressedBytes: 50,
            kind: "text",
            contentType: "text/plain; charset=utf-8",
          },
        ],
      },
    });

    render(<ZipPreview url="/api/v1/notes/n1/attachments/a1/raw" fileName="paths.zip" onClose={() => {}} />);

    expect(await screen.findByText("../../etc")).toBeTruthy();
    expect(screen.getByText("passwd")).toBeTruthy();
    expect(screen.getByText("/abs")).toBeTruthy();
    expect(screen.getByText("notes.txt")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Download file: passwd" }));
    expect(saveAttachment).toHaveBeenCalledWith(
      "/api/v1/notes/n1/attachments/a1/zip/entry?index=0&download=1",
      "passwd",
    );
  });

  it("shows a clear refusal explanation and offers full-zip download when limits or zip-bomb caps fail", async () => {
    apiGet.mockRejectedValue(
      new Error("This ZIP archive has an unsafe compression ratio (possible zip bomb) and cannot be opened inside cac."),
    );

    render(<ZipPreview url="/api/v1/tasks/t1/attachments/a9/raw" fileName="bomb.zip" onClose={() => {}} />);

    expect(await screen.findByText("Cannot open archive in-app")).toBeTruthy();
    expect(screen.getByText(/possible zip bomb/i)).toBeTruthy();

    const downloadButtons = screen.getAllByRole("button", { name: /Download \.zip/i });
    expect(downloadButtons.length).toBeGreaterThanOrEqual(1);
    fireEvent.click(downloadButtons[downloadButtons.length - 1]);
    expect(saveAttachment).toHaveBeenCalledWith("/api/v1/tasks/t1/attachments/a9/raw", "bomb.zip");
  });
});
