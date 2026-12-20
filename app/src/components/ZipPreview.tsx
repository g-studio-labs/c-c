import { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import {
  AlertTriangle,
  ArrowLeft,
  ChevronLeft,
  ChevronRight,
  Download,
  Eye,
  FileArchive,
  FileCode2,
  FileText,
  Image as ImageIcon,
  ShieldAlert,
  X,
} from "lucide-react";
import { toast } from "sonner";

import PdfPreview from "@/components/PdfPreview";
import { Button } from "@/components/ui/button";
import { RowsSkeleton } from "@/components/ui/skeletons";
import { api } from "@/lib/api";
import { useT } from "@/lib/i18n";
import { mediaSrc, openAttachment, saveAttachment } from "@/lib/media";
import { originRef } from "@/lib/motion-origin";
import { useExitThen } from "@/lib/use-presence";
import {
  ZIP_TEXT_PREVIEW_LIMIT_BYTES,
  formatZipBytes,
  safeZipDownloadName,
  safeZipEntryKind,
  zipEntryPath,
  zipListPath,
  type ZipEntry,
  type ZipListing,
} from "@/lib/zip";
import type { APIResponse } from "@/types/auth";

type ViewerTab = "files" | "gallery";

export default function ZipPreview({
  url,
  fileName,
  onClose,
}: {
  url: string;
  fileName: string;
  onClose: () => void;
}) {
  const { t } = useT();
  const exit = useExitThen(onClose);

  const [listing, setListing] = useState<ZipListing | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<ViewerTab>("files");
  const [galleryIndex, setGalleryIndex] = useState(0);

  const [pdfEntry, setPdfEntry] = useState<{ url: string; fileName: string } | null>(null);
  const [textEntry, setTextEntry] = useState<ZipEntry | null>(null);
  const [textBody, setTextBody] = useState<string>("");
  const [textLoading, setTextLoading] = useState(false);
  const [textError, setTextError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    const listUrl = zipListPath(url);
    if (!listUrl) {
      setError(t("errors:zip-corrupt"));
      setLoading(false);
      return;
    }

    setLoading(true);
    setError(null);
    setListing(null);
    setTab("files");
    setGalleryIndex(0);
    setPdfEntry(null);
    setTextEntry(null);

    void api
      .get<APIResponse<ZipListing>>(listUrl)
      .then((res) => {
        if (cancelled) return;
        if (!res.success || !res.data) {
          setError(res.error ?? t("errors:zip-corrupt"));
          return;
        }
        setListing(res.data);
      })
      .catch((err) => {
        if (cancelled) return;
        setError(err instanceof Error ? err.message : String(err));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [url, t]);

  const entries = useMemo(() => listing?.entries ?? [], [listing]);
  const images = useMemo(
    () => entries.filter((entry) => safeZipEntryKind(entry).kind === "image"),
    [entries],
  );

  useEffect(() => {
    if (galleryIndex >= images.length && images.length > 0) {
      setGalleryIndex(0);
    }
  }, [galleryIndex, images.length]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        // Close nested previews one layer at a time so Escape never dismisses the whole modal prematurely.
        if (pdfEntry) return;
        e.stopPropagation();
        if (textEntry) {
          setTextEntry(null);
          return;
        }
        exit.leave();
        return;
      }
      if (tab === "gallery" && !pdfEntry && !textEntry && images.length > 1) {
        if (e.key === "ArrowLeft") {
          e.preventDefault();
          setGalleryIndex((prev) => Math.max(0, prev - 1));
        } else if (e.key === "ArrowRight") {
          e.preventDefault();
          setGalleryIndex((prev) => Math.min(images.length - 1, prev + 1));
        }
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [exit, pdfEntry, textEntry, tab, images.length]);

  const downloadWholeZip = () => {
    const safeName = safeZipDownloadName(fileName);
    saveAttachment(url, safeName).catch(() => {
      openAttachment(url, safeName).catch((err) => toast.error(String(err)));
    });
  };

  const downloadEntry = (entry: ZipEntry) => {
    const entryDownloadUrl = zipEntryPath(url, entry.index, { download: true });
    if (!entryDownloadUrl) return;
    const safeName = safeZipDownloadName(entry.name || entry.rawPath);
    saveAttachment(entryDownloadUrl, safeName).catch((err) => toast.error(String(err)));
  };

  const openEntry = (entry: ZipEntry) => {
    const classified = safeZipEntryKind(entry);
    if (classified.kind === "image") {
      const idx = images.findIndex((img) => img.index === entry.index);
      if (idx >= 0) {
        setGalleryIndex(idx);
        setTab("gallery");
      }
      return;
    }
    if (classified.kind === "pdf") {
      const pdfUrl = zipEntryPath(url, entry.index);
      if (pdfUrl) setPdfEntry({ url: pdfUrl, fileName: safeZipDownloadName(entry.name || entry.rawPath) });
      return;
    }
    if (classified.kind === "text") {
      const previewUrl = zipEntryPath(url, entry.index, { preview: true });
      if (!previewUrl) return;
      setTextEntry(entry);
      setTextBody("");
      setTextError(null);
      setTextLoading(true);
      void api
        .getText(previewUrl)
        .then((content) => setTextBody(content))
        .catch((err) => setTextError(err instanceof Error ? err.message : String(err)))
        .finally(() => setTextLoading(false));
      return;
    }
    downloadEntry(entry);
  };

  const activeImage = images[galleryIndex] ?? null;
  const activeImageUrl = activeImage ? zipEntryPath(url, activeImage.index) : null;
  const activeImageSrc = activeImageUrl ? mediaSrc(activeImageUrl) : undefined;

  return createPortal(
    <div
      ref={originRef("viewport")}
      data-closing={exit.leaving || undefined}
      role="dialog"
      aria-modal="true"
      aria-label={fileName}
      className="motion-open fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-3 sm:p-6"
      onClick={(e) => {
        if (e.target === e.currentTarget) exit.leave();
      }}
    >
      <div className="flex h-[min(88vh,760px)] w-full max-w-5xl flex-col overflow-hidden rounded-xl border bg-background shadow-2xl">
        <header className="flex flex-wrap items-center gap-2 border-b px-4 py-3">
          <FileArchive className="size-4 shrink-0 text-amber-600" />
          <div className="min-w-0 flex-1">
            <h2 className="truncate text-sm font-semibold">{fileName}</h2>
            {listing && (
              <p className="text-xs text-muted-foreground">
                {t("common:zip.filesCount", { count: listing.entryCount })} ·{" "}
                {formatZipBytes(listing.uncompressedBytes)}
                {images.length > 0 && ` · ${t("common:zip.imagesCount", { count: images.length })}`}
              </p>
            )}
          </div>

          {listing && !error && (
            <div className="flex items-center gap-1 rounded-lg bg-muted/60 p-0.5">
              <Button
                type="button"
                size="xs"
                variant={tab === "files" && !textEntry ? "secondary" : "ghost"}
                onClick={() => {
                  setTextEntry(null);
                  setTab("files");
                }}
              >
                {t("common:zip.tabFiles")}
              </Button>
              <Button
                type="button"
                size="xs"
                variant={tab === "gallery" && !textEntry ? "secondary" : "ghost"}
                disabled={images.length === 0}
                onClick={() => {
                  setTextEntry(null);
                  setTab("gallery");
                }}
              >
                {t("common:zip.tabGallery", { count: images.length })}
              </Button>
            </div>
          )}

          <Button type="button" size="sm" variant="outline" onClick={downloadWholeZip}>
            <Download className="mr-1.5 size-3.5" />
            {t("common:zip.downloadZip")}
          </Button>
          <Button
            type="button"
            size="icon-sm"
            variant="ghost"
            onClick={exit.leave}
            aria-label={t("common:zip.close")}
          >
            <X className="size-4" />
          </Button>
        </header>

        <div className="min-h-0 flex-1 overflow-auto">
          {loading ? (
            <div className="p-4">
              <RowsSkeleton label={t("common:servers.loading")} rows={6} />
            </div>
          ) : error ? (
            <div className="flex h-full flex-col items-center justify-center gap-4 p-6 text-center">
              <div className="flex size-12 items-center justify-center rounded-full bg-destructive/10 text-destructive">
                <AlertTriangle className="size-6" />
              </div>
              <div className="max-w-md space-y-1">
                <p className="text-sm font-medium">{t("common:zip.cannotOpen")}</p>
                <p className="text-xs text-muted-foreground">{error}</p>
              </div>
              <Button type="button" onClick={downloadWholeZip}>
                <Download className="mr-1.5 size-4" />
                {t("common:zip.downloadZip")}
              </Button>
            </div>
          ) : textEntry ? (
            <div className="flex h-full flex-col">
              <div className="flex flex-wrap items-center gap-2 border-b bg-muted/30 px-4 py-2 text-xs">
                <Button
                  type="button"
                  size="xs"
                  variant="ghost"
                  onClick={() => setTextEntry(null)}
                >
                  <ArrowLeft className="mr-1 size-3.5" />
                  {t("common:zip.backToList")}
                </Button>
                <span className="min-w-0 flex-1 truncate font-mono text-foreground" title={textEntry.rawPath}>
                  {textEntry.rawPath}
                </span>
                <span className="text-muted-foreground">{formatZipBytes(textEntry.uncompressedBytes)}</span>
                <Button
                  type="button"
                  size="xs"
                  variant="outline"
                  onClick={() => downloadEntry(textEntry)}
                >
                  <Download className="mr-1 size-3" />
                  {t("common:zip.downloadFile")}
                </Button>
              </div>

              {safeZipEntryKind(textEntry).activeBlocked && (
                <div className="flex items-center gap-2 border-b bg-amber-500/10 px-4 py-2 text-xs text-amber-800 dark:text-amber-200">
                  <ShieldAlert className="size-4 shrink-0" />
                  <span>{t("common:zip.activeBlockedNotice")}</span>
                </div>
              )}

              {textEntry.uncompressedBytes > ZIP_TEXT_PREVIEW_LIMIT_BYTES && (
                <div className="border-b bg-muted/40 px-4 py-1.5 text-xs text-muted-foreground">
                  {t("common:zip.truncatedNotice")}
                </div>
              )}

              <div className="min-h-0 flex-1 overflow-auto p-4">
                {textLoading ? (
                  <RowsSkeleton label={t("common:servers.loading")} rows={5} />
                ) : textError ? (
                  <p className="text-sm text-destructive">{textError}</p>
                ) : (
                  <pre className="whitespace-pre-wrap break-words rounded-lg border bg-muted/30 p-3 font-mono text-xs leading-relaxed">
                    <code>{textBody}</code>
                  </pre>
                )}
              </div>
            </div>
          ) : tab === "gallery" ? (
            images.length === 0 || !activeImage ? (
              <div className="flex h-full items-center justify-center p-6 text-sm text-muted-foreground">
                {t("common:zip.noImages")}
              </div>
            ) : (
              <div className="flex h-full flex-col bg-neutral-950 text-white">
                <div className="relative flex min-h-0 flex-1 items-center justify-center p-4">
                  <button
                    type="button"
                    aria-label={t("common:zip.previousImage")}
                    disabled={galleryIndex <= 0}
                    onClick={() => setGalleryIndex((i) => Math.max(0, i - 1))}
                    className="motion-press absolute left-3 top-1/2 z-10 -translate-y-1/2 rounded-full bg-black/60 p-2 text-white hover:bg-black/80 disabled:opacity-30"
                  >
                    <ChevronLeft className="size-5" />
                  </button>

                  {activeImageSrc && (
                    <img
                      key={activeImage.index}
                      src={activeImageSrc}
                      alt={activeImage.name}
                      className="max-h-full max-w-full rounded object-contain shadow-xl"
                    />
                  )}

                  <button
                    type="button"
                    aria-label={t("common:zip.nextImage")}
                    disabled={galleryIndex >= images.length - 1}
                    onClick={() => setGalleryIndex((i) => Math.min(images.length - 1, i + 1))}
                    className="motion-press absolute right-3 top-1/2 z-10 -translate-y-1/2 rounded-full bg-black/60 p-2 text-white hover:bg-black/80 disabled:opacity-30"
                  >
                    <ChevronRight className="size-5" />
                  </button>
                </div>

                <footer className="flex flex-wrap items-center gap-3 border-t border-white/10 bg-black/50 px-4 py-2 text-xs">
                  <span className="font-medium" data-testid="zip-gallery-counter">
                    {t("common:zip.imageCounter", {
                      current: galleryIndex + 1,
                      total: images.length,
                    })}
                  </span>
                  <span className="min-w-0 flex-1 truncate font-mono text-white/80" title={activeImage.rawPath}>
                    {activeImage.rawPath}
                  </span>
                  <span className="text-white/60">{formatZipBytes(activeImage.uncompressedBytes)}</span>
                  <Button
                    type="button"
                    size="xs"
                    variant="secondary"
                    onClick={() => downloadEntry(activeImage)}
                  >
                    <Download className="mr-1 size-3" />
                    {t("common:zip.downloadFile")}
                  </Button>
                </footer>
              </div>
            )
          ) : entries.length === 0 ? (
            <div className="flex h-full items-center justify-center p-6 text-sm text-muted-foreground">
              {t("common:zip.empty")}
            </div>
          ) : (
            <table className="w-full border-collapse text-left text-xs">
              <thead className="sticky top-0 z-10 border-b bg-muted/80 text-muted-foreground">
                <tr>
                  <th className="px-4 py-2 font-medium">{t("common:zip.folder")}</th>
                  <th className="px-4 py-2 font-medium">{t("common:zip.name")}</th>
                  <th className="px-4 py-2 text-right font-medium">{t("common:zip.size")}</th>
                  <th className="px-4 py-2 text-right font-medium">{t("common:zip.actions")}</th>
                </tr>
              </thead>
              <tbody className="divide-y">
                {entries.map((entry) => {
                  const classified = safeZipEntryKind(entry);
                  const canPreview = classified.kind !== "binary";
                  return (
                    <tr key={entry.index} className="hover:bg-muted/30">
                      <td className="max-w-52 truncate px-4 py-2 font-mono text-muted-foreground" title={entry.folder || ""}>
                        {entry.folder || t("common:zip.rootFolder")}
                      </td>
                      <td className="max-w-72 px-4 py-2">
                        <div className="flex items-center gap-2">
                          <EntryIcon kind={classified.kind} activeBlocked={classified.activeBlocked} />
                          <span className="truncate font-medium" title={entry.rawPath}>
                            {entry.name}
                          </span>
                        </div>
                      </td>
                      <td className="whitespace-nowrap px-4 py-2 text-right text-muted-foreground">
                        {formatZipBytes(entry.uncompressedBytes)}
                      </td>
                      <td className="whitespace-nowrap px-4 py-2 text-right">
                        <div className="inline-flex items-center gap-1">
                          {canPreview && (
                            <Button
                              type="button"
                              size="xs"
                              variant="ghost"
                              onClick={() => openEntry(entry)}
                            >
                              <Eye className="mr-1 size-3" />
                              {t("common:zip.preview")}
                            </Button>
                          )}
                          <Button
                            type="button"
                            size="xs"
                            variant="ghost"
                            aria-label={`${t("common:zip.downloadFile")}: ${entry.name}`}
                            onClick={() => downloadEntry(entry)}
                          >
                            <Download className="size-3.5" />
                          </Button>
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          )}
        </div>
      </div>

      {pdfEntry && (
        <PdfPreview
          url={pdfEntry.url}
          fileName={pdfEntry.fileName}
          onClose={() => setPdfEntry(null)}
        />
      )}
    </div>,
    document.body,
  );
}

function EntryIcon({ kind, activeBlocked }: { kind: ZipEntry["kind"]; activeBlocked: boolean }) {
  if (activeBlocked) return <FileCode2 className="size-3.5 shrink-0 text-amber-600" />;
  if (kind === "image") return <ImageIcon className="size-3.5 shrink-0 text-sky-600" />;
  if (kind === "pdf") return <FileText className="size-3.5 shrink-0 text-red-600" />;
  if (kind === "text") return <FileText className="size-3.5 shrink-0 text-muted-foreground" />;
  return <FileArchive className="size-3.5 shrink-0 text-muted-foreground" />;
}
