// Las piezas de Aprovisionar que también enseña la guía con datos de ejemplo:
// la misma fila, la misma salida y el mismo selector que la pantalla.
import { useMemo, type ComponentProps, type Ref } from "react";
import AnsiToHtml from "ansi-to-html";
import { useT } from "@/lib/i18n";
import { desde } from "@/lib/desde";
import { cn } from "@/lib/utils";
import { Badge } from "@/components/ui/badge";
import Picker from "@/components/ui/picker";
import { stableJson } from "@/pages/servers/ServerConfigPanel";
import type { ProvisioningRun } from "@/types/ansible";

const STATUS_VARIANT: Record<ProvisioningRun["status"], "default" | "secondary" | "destructive" | "outline"> = {
  running: "secondary",
  succeeded: "default",
  failed: "destructive",
  cancelled: "outline",
  interrupted: "outline",
};

export function HistoryRow({ run: r, open, onToggle }: { run: ProvisioningRun & { applied?: unknown }; open?: boolean; onToggle?: () => void }) {
  const { t } = useT();
  return (
    <li className="space-y-1 px-3 py-2 text-sm">
      <div className="flex items-center gap-2">
        <Badge variant={STATUS_VARIANT[r.status] ?? "outline"}>{t(`common:provision.status.${r.status}`)}</Badge>
        <span className="font-mono text-xs">{r.playbook}</span>
        {r.target && <span className="text-xs text-muted-foreground">→ {r.target}</span>}
        {!!r.configSeq && (
          <button type="button" className="text-xs text-muted-foreground hover:underline" onClick={onToggle}>
            {t("common:provision.configVersion", { seq: r.configSeq })}
          </button>
        )}
        {r.source === "cli" && <Badge variant="outline">{t("common:provision.fromTerminal")}</Badge>}
        <span className="flex-1" />
        <span className="text-xs text-muted-foreground">
          {[r.startedByName, desde(r.startedAt)].filter(Boolean).join(" · ")}
        </span>
      </div>
      {r.status === "cancelled" && <p className="text-xs text-muted-foreground">{t("common:provision.cancelledHelp")}</p>}
      {r.summary && <pre className="overflow-x-auto font-mono text-[11px] text-muted-foreground">{r.summary}</pre>}
      {open && r.applied && (
        <pre className="max-h-64 overflow-auto rounded bg-muted p-2 font-mono text-[11px]" aria-label={t("common:provision.applied")}>
          {stableJson(r.applied)}
        </pre>
      )}
    </li>
  );
}

export function RunOutput({ lines, className, ref, ...props }: { lines: string[]; ref?: Ref<HTMLPreElement> } & Omit<ComponentProps<"pre">, "ref">) {
  const { t } = useT();
  const converter = useMemo(() => new AnsiToHtml({ escapeXML: true }), []);
  return (
    <pre
      ref={ref}
      aria-label={t("common:provision.output")}
      className={cn("max-h-[28rem] min-h-40 overflow-auto rounded-md bg-zinc-900 p-3 font-mono text-xs whitespace-pre text-zinc-100", className)}
      {...props}
    >
      {lines.length === 0 ? (
        <span className="text-zinc-400">{t("common:provision.noOutput")}</span>
      ) : (
        lines.map((l, i) => <div key={i} dangerouslySetInnerHTML={{ __html: converter.toHtml(l) }} />)
      )}
    </pre>
  );
}

export function PlaybookPicker({
  playbooks,
  chosen,
  onChange,
}: {
  playbooks: { id: string; name: string; description?: string; risk?: string | null }[];
  chosen: { id: string; description?: string; risk?: string | null };
  onChange: (id: string) => void;
}) {
  const { t } = useT();
  return (
    <>
      <Picker
        aria-label={t("common:provision.playbook")}
        value={chosen.id}
        onChange={onChange}
        options={playbooks.map((p) => ({ value: p.id, label: p.name }))}
        className="w-full"
      />
      {chosen.description && <p className="text-xs text-muted-foreground">{chosen.description}</p>}
      {(chosen.risk === "read" || chosen.risk === "change" || chosen.risk === "destructive") && (
        <p className="text-xs text-muted-foreground">{t(`common:provision.riskHelp.${chosen.risk}`)}</p>
      )}
    </>
  );
}
