import { useState } from "react";
import type { LucideIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/components/ui/dialog";
import { useT } from "@/lib/i18n";

export interface GuideScreen {
  id: string;
  icon: LucideIcon;
  title: string;
  body: string;
}

/**
 * La presentación a pantalla completa: una idea por pantalla. Se sale con
 * Escape o «Saltar», y del último paso se pasa al recorrido si lo hay.
 */
export default function Guide({ screens, onClose, onTour }: { screens: GuideScreen[]; onClose: () => void; onTour?: () => void }) {
  const { t } = useT();
  const [index, setIndex] = useState(0);
  const screen = screens[Math.min(index, screens.length - 1)];
  const last = index >= screens.length - 1;
  const Icon = screen.icon;
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent
        showCloseButton={false}
        className="top-0 left-0 flex h-dvh w-screen max-w-none translate-x-0 translate-y-0 flex-col rounded-none p-0"
      >
        <div className="flex items-center justify-between gap-2 px-4 pt-4">
          <span className="text-xs text-muted-foreground" aria-live="polite">
            {t("common:guide.step", { current: index + 1, total: screens.length })}
          </span>
          <Button variant="ghost" size="sm" onClick={onClose}>
            {t("common:guide.skip")}
          </Button>
        </div>
        <div className="flex min-h-0 flex-1 flex-col overflow-auto px-6 py-4">
          {/* `key`: cada pantalla entra de nuevo; con movimiento reducido no se mueve nada. */}
          <div key={screen.id} className="motion-page m-auto flex max-w-lg flex-col items-center gap-4 text-center">
            <span className="rounded-full bg-muted p-4">
              <Icon className="size-8" aria-hidden />
            </span>
            <DialogTitle className="text-2xl leading-tight font-semibold text-balance">{screen.title}</DialogTitle>
            <DialogDescription className="text-base whitespace-pre-line text-pretty">{screen.body}</DialogDescription>
          </div>
        </div>
        <div className="flex items-center justify-between gap-2 border-t bg-muted/50 p-4">
          <Button variant="outline" disabled={index === 0} onClick={() => setIndex(index - 1)}>
            {t("common:guide.back")}
          </Button>
          {!last ? (
            <Button autoFocus onClick={() => setIndex(index + 1)}>
              {t("common:guide.next")}
            </Button>
          ) : (
            <Button autoFocus onClick={onTour ?? onClose}>
              {t(onTour ? "common:guide.show" : "common:guide.done")}
            </Button>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}
