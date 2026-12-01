import { useEffect, useState } from "react";
import { Paperclip } from "lucide-react";

import { fechaYHora } from "@/lib/fechas";
import { useT } from "@/lib/i18n";
import { fetchMessageAttachment, messageFiles, type PointAttachment, type PublicMessage } from "@/lib/shared-doc";

/**
 * Todo lo que escribe alguien de fuera se pinta **como texto**: nada de
 * `Markdown` ni de `dangerouslySetInnerHTML`. Un `<img onerror>` en una
 * respuesta tiene que verse como esas letras.
 */
export function Thread({ token, messages }: { token: string; messages: PublicMessage[] }) {
  const { t } = useT();
  if (!messages.length) return <p className="text-sm text-muted-foreground">{t("work:sharedDoc.respond.noMessages")}</p>;
  return (
    <ul className="flex flex-col gap-3">
      {messages.map((m) => (
        <li key={m.id}>{m.kind === "status" ? <StatusLine m={m} /> : <MessageItem token={token} m={m} />}</li>
      ))}
    </ul>
  );
}

function StatusLine({ m }: { m: PublicMessage }) {
  const { t } = useT();
  const word = m.status === "applied" ? "applied" : m.status === "discarded" ? "discarded" : "reopened";
  return (
    <p className="text-xs text-muted-foreground">
      {t(`work:sharedDoc.respond.status.${word}`)}
      {m.body ? ` · ${m.body}` : ""} · {fechaYHora(m.createdAt)}
    </p>
  );
}

function MessageItem({ token, m }: { token: string; m: PublicMessage }) {
  const { t } = useT();
  const who = m.mine ? t("work:sharedDoc.respond.you", { name: m.name }) : m.name;
  return (
    <div className="rounded-lg border bg-card p-2.5 text-sm">
      <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-xs">
        <span className="font-medium">{who}</span>
        {m.team ? (
          <span className="rounded bg-primary/10 px-1 text-primary">{t("work:sharedDoc.respond.team")}</span>
        ) : (
          !m.verified && <span className="text-muted-foreground">{t("work:sharedDoc.respond.unverified")}</span>
        )}
        {m.viaAgent && <span className="text-muted-foreground">{t("work:sharedDoc.respond.viaAgent")}</span>}
        <span className="text-muted-foreground">{fechaYHora(m.createdAt)}</span>
        {m.stale && <span className="rounded bg-amber-500/15 px-1 text-amber-700 dark:text-amber-300">{t("work:sharedDoc.respond.stale")}</span>}
      </div>
      {(m.verdict || m.choice) && (
        <p className="mt-1 font-medium">
          {m.choice ?? (m.verdict === "approve" ? t("work:sharedDoc.respond.yes") : t("work:sharedDoc.respond.no"))}
        </p>
      )}
      {m.amendedText && (
        <p className="mt-1 whitespace-pre-wrap break-words rounded bg-muted px-2 py-1">
          <span className="text-xs text-muted-foreground">{t("work:sharedDoc.respond.withThisText")}: </span>
          {m.amendedText}
        </p>
      )}
      {m.body && <p className="mt-1 whitespace-pre-wrap break-words">{m.body}</p>}
      {messageFiles(m).length > 0 && (
        <div className="flex flex-wrap items-end gap-2">
          {messageFiles(m).map((att, n) => (
            <MessageFile key={n} token={token} id={m.id} n={n} att={att} />
          ))}
        </div>
      )}
    </div>
  );
}

/** Un fichero de una respuesta, bajado con la cabecera y pintado desde un blob. */
function MessageFile({ token, id, n, att }: { token: string; id: string; n: number; att: PointAttachment }) {
  const { t } = useT();
  const [url, setUrl] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const isImage = att.contentType.startsWith("image/");

  useEffect(() => {
    if (!isImage) return;
    let alive = true;
    let made: string | null = null;
    fetchMessageAttachment(token, id, n)
      .then((blob) => {
        made = URL.createObjectURL(blob);
        if (alive) setUrl(made);
        else URL.revokeObjectURL(made);
      })
      .catch(() => alive && setFailed(true));
    return () => {
      alive = false;
      if (made) URL.revokeObjectURL(made);
    };
  }, [isImage, token, id, n]);

  if (isImage && url) return <img src={url} alt={att.fileName} className="mt-2 max-h-40 rounded-md border object-contain" />;
  const download = () =>
    fetchMessageAttachment(token, id, n)
      .then((blob) => {
        const href = URL.createObjectURL(blob);
        const a = document.createElement("a");
        a.href = href;
        a.download = att.fileName;
        a.click();
        setTimeout(() => URL.revokeObjectURL(href), 1000);
      })
      .catch(() => setFailed(true));
  return (
    <button type="button" onClick={download} className="mt-2 inline-flex items-center gap-1 text-xs text-primary underline">
      <Paperclip className="size-3" />
      {att.fileName}
      {failed && <span className="text-destructive"> · {t("work:sharedDoc.respond.fileFailed")}</span>}
    </button>
  );
}
