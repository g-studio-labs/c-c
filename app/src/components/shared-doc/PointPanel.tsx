import { useEffect, type ReactNode } from "react";
import { X } from "lucide-react";

import { AnswerForm } from "@/components/shared-doc/AnswerForm";
import { NameForm } from "@/components/shared-doc/NameForm";
import { Thread } from "@/components/shared-doc/Thread";
import { Button } from "@/components/ui/button";
import { fechaYHora } from "@/lib/fechas";
import { useT } from "@/lib/i18n";
import type { PointConsensus, PublicMessage, PublicPoint } from "@/lib/shared-doc";
import { isNamed } from "@/lib/shared-points";

/**
 * Cómo se lee lo que el servidor calcula como consenso. Nadie lo vuelve
 * «aprobado» solo: con desacuerdo se ve el desacuerdo, con quién dijo qué.
 */
function ConsensusView({ consensus, kind }: { consensus: PointConsensus; kind: PublicPoint["kind"] }) {
  const { t } = useT();
  const word = (v: { verdict?: string; choice?: string }) =>
    v.choice ?? (v.verdict === "approve" ? t("work:sharedDoc.respond.yes") : kind === "elegir" ? t("work:sharedDoc.respond.none") : t("work:sharedDoc.respond.no"));
  const votes = consensus.votes.map((v) => `${v.name}: ${word(v)}`).join(" · ");
  const counts = Object.entries(consensus.counts ?? {})
    .map(([k, n]) => `${k === "reject" ? t("work:sharedDoc.respond.none") : k} ${n}`)
    .join(" · ");
  return (
    <div className="flex flex-col gap-1 text-sm">
      <p className="font-medium">{t(`work:sharedDoc.respond.consensus.${consensus.state}`)}</p>
      {votes && <p>{votes}</p>}
      {kind === "elegir" && counts && <p className="text-xs text-muted-foreground">{counts}</p>}
      {consensus.amended?.map((a) => (
        <p key={a.name + a.text} className="whitespace-pre-wrap break-words rounded bg-muted px-2 py-1">
          <span className="text-xs text-muted-foreground">
            {a.name}: {t("work:sharedDoc.respond.yesWithText")}:{" "}
          </span>
          {a.text}
        </p>
      ))}
    </div>
  );
}

/**
 * La hoja de un punto: lo que pide, lo que ya se dijo y cómo contestar.
 * Lateral en escritorio y desde abajo en móvil, donde deja a la vista la
 * parte de arriba de la página. `detail` es lo que pregunta, ya formateado:
 * en el teléfono una tabla ancha no se lee entera, y el panel sí.
 */
export function PointPanel({
  token,
  pageId,
  baseHash,
  point,
  detail,
  thread,
  name,
  roster,
  onName,
  onSent,
  onClose,
}: {
  token: string;
  pageId: string;
  baseHash: string;
  point: PublicPoint;
  detail: ReactNode;
  thread: PublicMessage[];
  name: string;
  roster: string[];
  onName: (name: string) => void;
  onSent: (m: PublicMessage) => void;
  onClose: () => void;
}) {
  const { t } = useT();
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [onClose]);

  const named = isNamed(name, roster);
  return (
    <aside
      role="dialog"
      aria-label={t("work:sharedDoc.respond.pointTitle", { id: point.id })}
      className="fixed inset-x-0 bottom-0 z-40 flex max-h-[65dvh] flex-col gap-4 overflow-y-auto rounded-t-xl border bg-background p-4 shadow-xl md:inset-y-0 md:right-0 md:left-auto md:max-h-none md:w-[26rem] md:rounded-none"
    >
      <header className="flex items-start justify-between gap-2">
        <h2 className="text-base font-semibold">{t("work:sharedDoc.respond.pointTitle", { id: point.id })}</h2>
        <Button type="button" size="icon-sm" variant="ghost" onClick={onClose} aria-label={t("work:sharedDoc.respond.close")}>
          <X />
        </Button>
      </header>
      <section aria-label={t("work:sharedDoc.respond.pointAsked")} className="break-words">
        {detail}
      </section>
      {point.status === "applied" || point.status === "discarded" ? (
        <p className="text-sm font-medium">
          {t(`work:sharedDoc.respond.status.${point.status}`)}
          {point.statusNote ? ` · ${point.statusNote}` : ""}
          {point.statusAt ? ` · ${fechaYHora(point.statusAt)}` : ""}
        </p>
      ) : null}
      <ConsensusView consensus={point.consensus} kind={point.kind} />
      <Thread token={token} messages={thread} />
      {point.retired ? (
        <p className="rounded-md border border-dashed p-2 text-sm text-muted-foreground">{t("work:sharedDoc.respond.retired")}</p>
      ) : named ? (
        <AnswerForm
          key={`${pageId}:${point.id}`}
          token={token}
          pageId={pageId}
          baseHash={baseHash}
          point={point.id}
          kind={point.kind}
          options={point.options}
          name={name}
          onSent={onSent}
        />
      ) : (
        <div className="flex flex-col gap-2">
          <NameForm roster={roster} initial={name} onSave={onName} />
          <p className="text-xs text-muted-foreground">{t("work:sharedDoc.respond.attachBeforeName")}</p>
        </div>
      )}
    </aside>
  );
}
