import { useEffect, useState } from "react";
import { Dialog as DialogPrimitive } from "@base-ui/react/dialog";
import { Button } from "@/components/ui/button";
import { Dialog, DialogDescription, DialogPortal, DialogTitle } from "@/components/ui/dialog";
import { useT } from "@/lib/i18n";

export interface TourStep {
  /** El `data-guide` del control que señala. */
  target: string;
  title: string;
  body: string;
}

const find = (target: string) => document.querySelector<HTMLElement>(`[data-guide="${target}"]`);

/** La tarjeta, debajo del control; si no cabe, encima o al lado, sin salirse de la ventana ni taparlo si hay sitio. */
export function cardPosition(rect: { top: number; bottom: number; left: number; right: number }, view: { width: number; height: number }) {
  const width = Math.min(352, view.width - 16);
  const left = Math.max(8, Math.min(rect.left, view.width - width - 8));
  const below = rect.bottom + 12;
  if (below + 200 <= view.height) return { width, left, top: below };
  if (rect.top - 212 >= 0) return { width, left, bottom: view.height - rect.top + 12 };
  if (rect.right + 12 + width + 8 <= view.width) return { width, left: rect.right + 12, bottom: 8 };
  if (rect.left - 12 - width >= 8) return { width, left: rect.left - 12 - width, bottom: 8 };
  return { width, left, bottom: 8 };
}

/**
 * El recorrido sobre la pantalla real: señala cada control en orden. Es modal a
 * propósito, para que desde él no se pueda pulsar nada que corra o confirme.
 */
export default function Tour({ steps, onClose }: { steps: TourStep[]; onClose: () => void }) {
  const { t } = useT();
  // Sólo los que están en pantalla al empezar: señalar lo que no existe confunde.
  // Uno vacío (la bandeja sin pedidos) tampoco: sería señalar una franja en blanco.
  const [present] = useState(() => steps.filter((s) => find(s.target)?.hasChildNodes()));
  const [index, setIndex] = useState(0);
  const [rect, setRect] = useState<DOMRect | null>(null);
  const step = present[index];

  useEffect(() => {
    if (!step) {
      onClose();
      return;
    }
    const el = find(step.target);
    if (!el) return;
    el.scrollIntoView?.({ block: "center", inline: "nearest" });
    const measure = () => setRect(el.getBoundingClientRect());
    measure();
    window.addEventListener("resize", measure);
    window.addEventListener("scroll", measure, true);
    return () => {
      window.removeEventListener("resize", measure);
      window.removeEventListener("scroll", measure, true);
    };
  }, [step, onClose]);

  if (!step || !rect) return null;
  const last = index >= present.length - 1;
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogPortal>
        <div
          aria-hidden
          data-testid="tour-spotlight"
          className="pointer-events-none fixed z-50 rounded-lg ring-2 ring-ring"
          style={{
            top: rect.top - 4,
            left: rect.left - 4,
            width: rect.width + 8,
            height: rect.height + 8,
            boxShadow: "0 0 0 100vmax rgb(0 0 0 / 0.45)",
          }}
        />
        <DialogPrimitive.Popup
          data-slot="tour-card"
          className="motion-fade-in fixed z-50 space-y-3 rounded-xl bg-background p-4 text-sm shadow-2xl ring-1 ring-foreground/10 outline-none"
          style={cardPosition(rect, { width: window.innerWidth, height: window.innerHeight })}
        >
          <p className="text-xs text-muted-foreground" aria-live="polite">
            {t("common:guide.step", { current: index + 1, total: present.length })}
          </p>
          <DialogTitle>{step.title}</DialogTitle>
          <DialogDescription>{step.body}</DialogDescription>
          <div className="flex flex-wrap items-center justify-end gap-2">
            <Button variant="ghost" size="sm" onClick={onClose}>
              {t("common:guide.close")}
            </Button>
            <Button variant="outline" size="sm" disabled={index === 0} onClick={() => setIndex(index - 1)}>
              {t("common:guide.back")}
            </Button>
            <Button size="sm" autoFocus onClick={() => (last ? onClose() : setIndex(index + 1))}>
              {t(last ? "common:guide.done" : "common:guide.next")}
            </Button>
          </div>
        </DialogPrimitive.Popup>
      </DialogPortal>
    </Dialog>
  );
}
