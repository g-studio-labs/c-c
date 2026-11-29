import { useState } from "react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useT } from "@/lib/i18n";

const MAX_NAME = 60;

/** Quién responde: un nombre libre, o uno de la lista del enlace si la trae. */
export function NameForm({ roster, initial, onSave }: { roster: string[]; initial: string; onSave: (name: string) => void }) {
  const { t } = useT();
  const [draft, setDraft] = useState(initial);
  const name = draft.replace(/\s+/g, " ").trim();
  return (
    <div className="flex flex-col gap-2" role="group" aria-label={t("work:sharedDoc.respond.namePrompt")}>
      <p className="text-sm font-medium">{t("work:sharedDoc.respond.namePrompt")}</p>
      {roster.length > 0 ? (
        <div className="flex flex-wrap gap-1.5">
          {roster.map((n) => (
            <Button key={n} type="button" size="sm" variant="outline" onClick={() => onSave(n)}>
              {n}
            </Button>
          ))}
        </div>
      ) : (
        <form
          className="flex gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            if (name) onSave(name);
          }}
        >
          <Input
            value={draft}
            maxLength={MAX_NAME}
            onChange={(e) => setDraft(e.target.value)}
            aria-label={t("work:sharedDoc.respond.nameLabel")}
            placeholder={t("work:sharedDoc.respond.nameLabel")}
          />
          <Button type="submit" disabled={!name}>
            {t("work:sharedDoc.respond.nameSave")}
          </Button>
        </form>
      )}
      <p className="text-xs text-muted-foreground">{t("work:sharedDoc.respond.nameHint")}</p>
    </div>
  );
}
