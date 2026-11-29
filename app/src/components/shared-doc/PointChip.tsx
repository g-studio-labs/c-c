import { useT } from "@/lib/i18n";
import type { PublicMessage, PublicPoint } from "@/lib/shared-doc";
import { chipState, type ChipState } from "@/lib/shared-points";
import { cn } from "@/lib/utils";

const TONE: Record<ChipState, string> = {
  pending: "border-amber-500/50 bg-amber-500/10 text-amber-700 dark:text-amber-300",
  answered: "border-primary/40 bg-primary/10 text-primary",
  disagreement: "border-destructive/50 bg-destructive/10 text-destructive",
  applied: "border-emerald-500/50 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300",
  discarded: "border-border bg-muted text-muted-foreground line-through",
};

/**
 * La ficha de un punto: su id y su estado de un vistazo. Con un enlace de
 * leer no es un botón: sólo dice cuál es.
 */
export function PointChip({
  id,
  point,
  thread,
  interactive,
  active,
  onOpen,
}: {
  id: string;
  point?: PublicPoint;
  thread: PublicMessage[];
  interactive: boolean;
  active?: boolean;
  onOpen?: () => void;
}) {
  const { t } = useT();
  const { state, answers } = chipState(point, thread);
  const label = state === "answered" ? t("work:sharedDoc.chip.answered", { count: answers }) : t(`work:sharedDoc.chip.${state}`);
  const cls = cn(
    "mx-0.5 inline-flex items-center gap-1 rounded-md border px-1.5 text-xs font-medium tabular-nums",
    TONE[state],
    active && "ring-2 ring-ring",
  );
  const body = `${id} · ${label}`;
  if (!interactive) return <span className={cls}>{body}</span>;
  return (
    <button type="button" onClick={onOpen} aria-pressed={active} aria-label={t("work:sharedDoc.respond.openPoint", { id })} className={cn(cls, "cursor-pointer hover:brightness-95")}>
      {body}
    </button>
  );
}
