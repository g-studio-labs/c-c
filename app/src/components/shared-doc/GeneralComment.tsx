import { AnswerForm } from "@/components/shared-doc/AnswerForm";
import { NameForm } from "@/components/shared-doc/NameForm";
import { Thread } from "@/components/shared-doc/Thread";
import { useT } from "@/lib/i18n";
import type { PublicMessage } from "@/lib/shared-doc";
import { isNamed } from "@/lib/shared-points";

/** El comentario general al final de la página: el hilo que no es de ningún punto. */
export function GeneralComment({
  token,
  pageId,
  baseHash,
  thread,
  name,
  roster,
  onName,
  onSent,
}: {
  token: string;
  pageId: string;
  baseHash: string;
  thread: PublicMessage[];
  name: string;
  roster: string[];
  onName: (name: string) => void;
  onSent: (m: PublicMessage) => void;
}) {
  const { t } = useT();
  const named = isNamed(name, roster);
  return (
    <section aria-label={t("work:sharedDoc.respond.generalTitle")} className="mt-10 flex flex-col gap-3 border-t pt-6">
      <h2 className="text-base font-semibold">{t("work:sharedDoc.respond.generalTitle")}</h2>
      <Thread token={token} messages={thread} />
      {named ? (
        <AnswerForm key={pageId} token={token} pageId={pageId} baseHash={baseHash} point="" kind="general" options={[]} name={name} onSent={onSent} />
      ) : (
        <NameForm roster={roster} initial={name} onSave={onName} />
      )}
    </section>
  );
}
