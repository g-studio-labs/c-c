import { useState } from "react";

import { NameForm } from "@/components/shared-doc/NameForm";
import { Button } from "@/components/ui/button";
import { useT } from "@/lib/i18n";
import { isNamed } from "@/lib/shared-points";

/** La barra de quien responde: para qué es la página, como quién contesta y cuánto falta. */
export function ResponseBar({
  audience,
  name,
  roster,
  pending,
  onName,
  onNext,
}: {
  audience?: string;
  name: string;
  roster: string[];
  pending: number;
  onName: (name: string) => void;
  onNext: () => void;
}) {
  const { t } = useT();
  const [editing, setEditing] = useState(false);
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-2 border-b bg-muted/40 px-4 py-2 text-sm">
      <span className="font-medium">
        {t("work:sharedDoc.respond.toAnswer")}
        {audience ? ` · ${audience}` : ""}
      </span>
      {isNamed(name, roster) && !editing ? (
        <span className="flex items-center gap-1.5 text-muted-foreground">
          {t("work:sharedDoc.respond.youAre", { name })}
          <Button type="button" size="xs" variant="ghost" onClick={() => setEditing(true)}>
            {t("work:sharedDoc.respond.nameChange")}
          </Button>
        </span>
      ) : editing ? (
        <NameForm
          roster={roster}
          initial={name}
          onSave={(n) => {
            onName(n);
            setEditing(false);
          }}
        />
      ) : null}
      <span className="ml-auto flex items-center gap-2">
        {pending > 0 ? (
          <>
            <span>{t("work:sharedDoc.respond.pending", { count: pending })}</span>
            <Button type="button" size="sm" variant="outline" onClick={onNext}>
              {t("work:sharedDoc.respond.next")}
            </Button>
          </>
        ) : (
          <span className="text-muted-foreground">{t("work:sharedDoc.respond.allDone")}</span>
        )}
      </span>
    </div>
  );
}
