import { useEffect, useRef, useState } from "react";
import { X } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { useT } from "@/lib/i18n";
import {
  ANSWER_FILES,
  clearDraft,
  filesProblem,
  loadDraft,
  postSharedMessage,
  saveDraft,
  SharedDocGone,
  SharedDocRefused,
  type Answer,
  type Draft,
  type PointKindWire,
  type PublicMessage,
} from "@/lib/shared-doc";
import { cn } from "@/lib/utils";

const ERRORS = [
  "share-read-only",
  "point-unknown",
  "field-not-allowed",
  "answer-empty",
  "too-long",
  "name-required",
  "rate-limited",
  "share-full",
  "too-large",
  "file-rejected",
  "bad-request",
  "share-invalid",
  "too-many-files",
  "file-type",
  "upload-rate",
  "files-too-large",
] as const;
type ErrorCode = (typeof ERRORS)[number];
const isKnown = (code: string): code is ErrorCode => (ERRORS as readonly string[]).includes(code);

const isEmpty = (d: Draft) => !d.verdict && !d.choice && !d.amended?.trim() && !d.body?.trim() && !d.fileName;

/**
 * Contestar a un punto, según lo que pide su tipo: Sí / No, una opción, o un
 * dato. En cualquier punto se pueden adjuntar fotos o PDF (hasta 8): «súbanla
 * aquí» tiene que ser cierto en un punto de aprobar igual que en uno de dato. «Sí, con este texto» manda
 * `amendedText`, no `body`: el servidor lo guarda aparte y el agente lo aplica
 * en el destino del punto, nunca como instrucción.
 *
 * Lo que se va escribiendo se guarda en el navegador bajo el **id del punto**,
 * no bajo su posición: si la página cambia mientras se escribe, el borrador
 * sigue ahí.
 */
export function AnswerForm({
  token,
  pageId,
  baseHash,
  point,
  kind,
  options,
  name,
  onSent,
}: {
  token: string;
  pageId: string;
  baseHash: string;
  /** `""` es el comentario general de la página. */
  point: string;
  kind: PointKindWire | "general";
  options: string[];
  name: string;
  onSent: (m: PublicMessage) => void;
}) {
  const { t } = useT();
  const [draft, setDraft] = useState<Draft>(() => loadDraft(token, pageId, point));
  const [files, setFiles] = useState<File[]>([]);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const latest = useRef(draft);
  const sent = useRef(false);
  latest.current = draft;

  const persist = (d: Draft) => (isEmpty(d) ? clearDraft(token, pageId, point) : saveDraft(token, pageId, point, d));
  // Con cada tecla, con un respiro de 300 ms; y al desmontar, lo último.
  useEffect(() => {
    const id = setTimeout(() => persist(draft), 300);
    return () => clearTimeout(id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [draft]);
  useEffect(
    () => () => {
      if (!sent.current) persist(latest.current);
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [],
  );

  const patch = (p: Partial<Draft>) => setDraft((d) => ({ ...d, ...p }));
  const amendable = kind === "aprobar" ? draft.verdict === "approve" : kind === "elegir" ? !!draft.choice : false;
  const takesFiles = kind !== "general";
  // Un nombre de fichero recordado no se puede mandar: hace falta el fichero.
  const canSend = !sending && !isEmpty({ ...draft, fileName: files.length ? "x" : undefined });
  const pick = (next: File[]) => {
    setFiles(next);
    patch({ fileName: next.length ? next.map((f) => f.name).join(", ") : undefined });
    const problem = filesProblem(next);
    setError(problem ? t(`work:sharedDoc.respond.errors.${problem === "too-large" ? "files-too-large" : problem}`) : null);
  };

  const send = async () => {
    const problem = filesProblem(files);
    if (problem) {
      setError(t(`work:sharedDoc.respond.errors.${problem === "too-large" ? "files-too-large" : problem}`));
      return;
    }
    setSending(true);
    setError(null);
    const answer: Answer = {
      pageId,
      point,
      baseHash,
      name,
      ...(kind !== "dato" && kind !== "general" && draft.verdict && !draft.choice ? { verdict: draft.verdict } : {}),
      ...(kind === "elegir" && draft.choice ? { choice: draft.choice } : {}),
      ...(amendable && draft.amended?.trim() ? { amendedText: draft.amended.trim() } : {}),
      ...(draft.body?.trim() ? { body: draft.body.trim() } : {}),
    };
    try {
      const message = await postSharedMessage(token, answer, takesFiles ? files : []);
      sent.current = true;
      clearDraft(token, pageId, point);
      setDraft({});
      setFiles([]);
      onSent(message);
    } catch (e) {
      const raw = e instanceof SharedDocRefused ? e.code : e instanceof SharedDocGone ? "share-invalid" : "";
      const code = raw === "too-large" && files.length ? "files-too-large" : raw;
      // Un «no» nunca es mudo: la frase del servidor si la clave no es conocida.
      setError(isKnown(code) ? t(`work:sharedDoc.respond.errors.${code}`) : e instanceof SharedDocRefused && e.reason ? e.reason : t("work:sharedDoc.respond.errors.generic"));
    } finally {
      setSending(false);
    }
  };

  const choice = (active: boolean) => cn("min-w-14", active && "ring-2 ring-ring");
  return (
    <form
      className="flex flex-col gap-3"
      onSubmit={(e) => {
        e.preventDefault();
        if (canSend) void send();
      }}
    >
      {kind === "aprobar" && (
        <div className="flex flex-wrap gap-2" role="group" aria-label={t("work:sharedDoc.respond.yourVote")}>
          <Button type="button" variant="outline" aria-pressed={draft.verdict === "approve"} className={choice(draft.verdict === "approve")} onClick={() => patch({ verdict: draft.verdict === "approve" ? undefined : "approve" })}>
            {t("work:sharedDoc.respond.yes")}
          </Button>
          <Button type="button" variant="outline" aria-pressed={draft.verdict === "reject"} className={choice(draft.verdict === "reject")} onClick={() => patch({ verdict: draft.verdict === "reject" ? undefined : "reject", showAmended: false })}>
            {t("work:sharedDoc.respond.no")}
          </Button>
          <Button type="button" variant="ghost" aria-expanded={!!draft.showAmended} onClick={() => patch({ verdict: "approve", showAmended: !draft.showAmended })}>
            {t("work:sharedDoc.respond.yesWithText")}
          </Button>
        </div>
      )}
      {kind === "elegir" && (
        <div className="flex flex-wrap gap-2" role="group" aria-label={t("work:sharedDoc.respond.yourChoice")}>
          {options.map((o) => (
            <Button key={o} type="button" variant="outline" aria-pressed={draft.choice === o} className={choice(draft.choice === o)} onClick={() => patch({ choice: draft.choice === o ? undefined : o, verdict: undefined })}>
              {o}
            </Button>
          ))}
          <Button type="button" variant="outline" aria-pressed={draft.verdict === "reject"} className={choice(draft.verdict === "reject")} onClick={() => patch({ verdict: draft.verdict === "reject" ? undefined : "reject", choice: undefined, showAmended: false })}>
            {t("work:sharedDoc.respond.none")}
          </Button>
          {draft.choice && (
            <Button type="button" variant="ghost" aria-expanded={!!draft.showAmended} onClick={() => patch({ showAmended: !draft.showAmended })}>
              {t("work:sharedDoc.respond.withThisText")}
            </Button>
          )}
        </div>
      )}
      {amendable && draft.showAmended && (
        <Textarea
          value={draft.amended ?? ""}
          maxLength={2000}
          onChange={(e) => patch({ amended: e.target.value })}
          aria-label={t("work:sharedDoc.respond.amendedLabel")}
          placeholder={t("work:sharedDoc.respond.amendedLabel")}
        />
      )}
      <Textarea
        value={draft.body ?? ""}
        maxLength={4000}
        onChange={(e) => patch({ body: e.target.value })}
        aria-label={kind === "dato" ? t("work:sharedDoc.respond.dataLabel") : t("work:sharedDoc.respond.commentLabel")}
        placeholder={kind === "dato" ? t("work:sharedDoc.respond.dataLabel") : t("work:sharedDoc.respond.commentLabel")}
      />
      {takesFiles && (
        <div className="flex flex-col gap-1.5 text-xs text-muted-foreground">
          <label className="flex flex-col gap-1">
            <span className="font-medium text-foreground">{t("work:sharedDoc.respond.attachOptional")}</span>
            <input
              type="file"
              multiple
              accept={ANSWER_FILES.accept}
              onChange={(e) => {
                const picked = Array.from(e.target.files ?? []);
                e.target.value = "";
                if (picked.length) pick([...files, ...picked]);
              }}
            />
          </label>
          <span>{t("work:sharedDoc.respond.attachHint")}</span>
          {files.length > 0 && (
            <ul className="flex flex-col gap-1">
              {files.map((f, i) => (
                <li key={`${f.name}-${i}`} className="flex items-center gap-1 text-foreground">
                  <span className="min-w-0 truncate">{f.name}</span>
                  <Button
                    type="button"
                    size="icon-sm"
                    variant="ghost"
                    aria-label={t("work:sharedDoc.respond.removeFile", { name: f.name })}
                    onClick={() => pick(files.filter((_, j) => j !== i))}
                  >
                    <X />
                  </Button>
                </li>
              ))}
            </ul>
          )}
          {!files.length && draft.fileName && <span>{t("work:sharedDoc.respond.pickAgain", { name: draft.fileName })}</span>}
        </div>
      )}
      {error && (
        <p role="alert" className="text-sm text-destructive">
          {error}
        </p>
      )}
      <Button type="submit" disabled={!canSend}>
        {sending ? t("work:sharedDoc.respond.sending") : t("work:sharedDoc.respond.send")}
      </Button>
    </form>
  );
}
