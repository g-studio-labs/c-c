import { Button } from "@/components/ui/button";
import { useT } from "@/lib/i18n";

/**
 * What is being written did not go in, and why. The draft stays in the editor:
 * the way out is to copy it, or to say that it can go.
 */
export default function NotSaved({ title, why, busy, onDiscard }: { title: string; why: string; busy?: boolean; onDiscard: () => void }) {
  const { t } = useT();
  return (
    <div role="alert" className="rounded-md border border-destructive/40 bg-destructive/[.07] px-3 py-2 text-xs">
      <p className="font-medium text-foreground">{title}</p>
      <p className="mt-0.5 text-muted-foreground">{why}</p>
      <Button size="sm" variant="outline" className="mt-2 h-6 text-xs" disabled={busy} onClick={onDiscard}>
        {t("work:docs.discardAndReload")}
      </Button>
    </div>
  );
}
