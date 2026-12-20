import { ExternalLink, Send } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { fechaYHora } from "@/lib/fechas";
import { useT } from "@/lib/i18n";
import { openExternal } from "@/lib/platform";
import type { OutboundMessage } from "@/types/task";

/** Allow only http:, https:, and mailto: URLs before rendering clickable links. */
export function isSafeExternalUrl(raw?: string): raw is string {
  const trimmed = raw?.trim();
  if (!trimmed) return false;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol === "http:" || parsed.protocol === "https:") {
      return parsed.host.length > 0;
    }
    if (parsed.protocol === "mailto:") {
      return parsed.pathname.trim().length > 0;
    }
    return false;
  } catch {
    return false;
  }
}

/**
 * Read-only record of approved approve_message requests on a task: exact
 * approved text, destination, who approved it, and the sent permalink once
 * published.
 */
export default function TaskOutboundMessages({ messages }: { messages: OutboundMessage[] }) {
  if (messages.length === 0) return null;
  return <OutboundMessageList messages={messages} />;
}

function OutboundMessageList({ messages }: { messages: OutboundMessage[] }) {
  const { t } = useT();
  return (
    <section className="space-y-2" data-testid="task-outbound-messages">
      <h3 className="flex items-center gap-1.5 text-xs font-medium uppercase tracking-wide text-muted-foreground">
        <Send className="size-3.5" aria-hidden />
        {t("work:task.outbound.title")} ({messages.length})
      </h3>
      <ul className="space-y-2">
        {messages.map((m) => {
          const safeDestUrl = isSafeExternalUrl(m.destinationUrl) ? m.destinationUrl.trim() : null;
          const safeSentUrl = isSafeExternalUrl(m.sentUrl) ? m.sentUrl.trim() : null;
          return (
            <li
              key={m.requestCode}
              data-outbound-code={m.requestCode}
              className="space-y-2 rounded-md border bg-card p-3 text-sm"
            >
              <div className="flex flex-wrap items-center gap-2 text-xs">
                <span className="rounded bg-muted px-1.5 py-0.5 font-mono text-[11px] text-muted-foreground">
                  {m.requestCode}
                </span>
                {safeDestUrl ? (
                  <button
                    type="button"
                    onClick={() => void openExternal(safeDestUrl)}
                    className="flex items-center gap-1 text-left font-medium text-primary hover:underline"
                    title={safeDestUrl}
                  >
                    <span>{m.destination}</span>
                    <ExternalLink className="size-3 shrink-0" aria-hidden />
                  </button>
                ) : (
                  <span className="font-medium text-foreground">{m.destination}</span>
                )}
                <span className="ml-auto flex items-center gap-2">
                  {safeSentUrl ? (
                    <button
                      type="button"
                      onClick={() => void openExternal(safeSentUrl)}
                      className="flex items-center gap-1 text-xs font-medium text-primary hover:underline"
                      title={safeSentUrl}
                    >
                      <span>{t("work:task.outbound.sentLink")}</span>
                      <ExternalLink className="size-3 shrink-0" aria-hidden />
                    </button>
                  ) : (
                    <Badge variant="outline" className="text-[11px] font-normal">
                      {t("work:task.outbound.pendingSend")}
                    </Badge>
                  )}
                </span>
              </div>
              <pre className="whitespace-pre-wrap rounded bg-muted/60 p-2.5 font-sans text-xs text-foreground">
                {m.finalText}
              </pre>
              <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
                <span>
                  {m.approvedAt
                    ? t("work:task.outbound.approvedByAt", {
                        name: m.approvedBy,
                        when: fechaYHora(m.approvedAt),
                      })
                    : t("work:task.outbound.approvedBy", { name: m.approvedBy })}
                  {m.edited && ` · ${t("work:task.outbound.edited")}`}
                </span>
                {safeSentUrl && m.sentAt && (
                  <span className="ml-auto">
                    {t("work:task.outbound.sentAt", { when: fechaYHora(m.sentAt) })}
                  </span>
                )}
              </div>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
