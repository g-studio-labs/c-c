import { useCallback, useEffect, useState } from "react";
import { CircleHelp } from "lucide-react";
import { Button } from "@/components/ui/button";
import { useT } from "@/lib/i18n";
import { useGuideStore } from "@/store/guide.store";
import { useAuthStore } from "@/store/auth.store";
import Guide, { type GuideScreen } from "./Guide";
import Tour, { type TourStep } from "./Tour";

/**
 * La guía de una pantalla: sale sola la primera vez de cada persona, se reabre
 * con «Ver guía» y se quita de en medio mientras `blocked` (hay algo corriendo).
 * Cada pantalla sólo pone su contenido.
 */
export default function PageGuide({
  id,
  screens,
  steps,
  blocked,
}: {
  id: string;
  screens: GuideScreen[];
  steps: TourStep[];
  blocked: boolean;
}) {
  const { t } = useT();
  const userId = useAuthStore((s) => s.session?.id);
  const key = userId ? `${userId}:${id}` : "";
  const seen = useGuideStore((s) => !!s.seen[key]);
  const [open, setOpen] = useState<"guide" | "tour" | null>(null);
  const close = useCallback(() => setOpen(null), []);

  useEffect(() => {
    // Tampoco encima de una confirmación que esperaba a quien la mira.
    if (!key || seen || blocked || document.querySelector('[role="dialog"], [role="alertdialog"]')) return;
    // Se apunta al salir, no al cerrarla: cambiar de pestaña a media guía no la hace volver.
    useGuideStore.getState().markSeen(key);
    setOpen("guide");
  }, [key, seen, blocked]);

  // Al pintar y no en un efecto: ni un fotograma encima de una corrida, y no vuelve al acabar.
  if (blocked && open) setOpen(null);

  return (
    <div className="flex flex-wrap items-center justify-end gap-2">
      {blocked && <span className="text-xs text-muted-foreground">{t("common:guide.blocked")}</span>}
      <Button variant="ghost" size="sm" disabled={blocked} onClick={() => setOpen("guide")}>
        <CircleHelp className="mr-1 size-4" />
        {t("common:guide.open")}
      </Button>
      {open === "guide" && <Guide screens={screens} onClose={close} onTour={steps.length ? () => setOpen("tour") : undefined} />}
      {open === "tour" && <Tour steps={steps} onClose={close} />}
    </div>
  );
}
