import { FileArchive, X } from "lucide-react";
import { useT } from "@/lib/i18n";

export const ZIP_CARD_WIDTH = 360;

export default function ZipCard({
  fileName,
  onOpen,
  onRemove,
}: {
  fileName: string;
  onOpen: () => void;
  onRemove?: () => void;
}) {
  const { t } = useT();

  return (
    <span
      role="button"
      tabIndex={0}
      data-zip-card={fileName}
      contentEditable={false}
      title={t("common:zip.inspect")}
      onClick={(e) => {
        e.preventDefault();
        e.stopPropagation();
        onOpen();
      }}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          onOpen();
        }
      }}
      className="my-2 block max-w-full cursor-pointer select-none overflow-hidden rounded-xl border bg-card text-left no-underline transition-colors hover:border-primary/50"
      style={{ width: ZIP_CARD_WIDTH }}
    >
      <span className="flex items-center gap-3 px-3 py-2.5">
        <span className="flex size-9 shrink-0 items-center justify-center rounded-lg bg-amber-600 text-white">
          <FileArchive className="size-5" />
        </span>
        <span className="min-w-0 flex-1">
          <span className="block truncate text-sm font-medium text-foreground">{fileName}</span>
          <span className="block text-xs text-muted-foreground">{t("common:zip.badge")}</span>
        </span>
        {onRemove && (
          <span
            role="button"
            tabIndex={0}
            aria-label={t("common:zip.removeZip")}
            title={t("common:zip.removeZip")}
            onClick={(e) => {
              e.preventDefault();
              e.stopPropagation();
              onRemove();
            }}
            className="shrink-0 rounded p-1 text-muted-foreground hover:bg-muted hover:text-foreground"
          >
            <X className="size-4" />
          </span>
        )}
      </span>
    </span>
  );
}
