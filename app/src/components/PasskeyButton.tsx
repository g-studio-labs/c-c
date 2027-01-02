import { KeyRound } from "lucide-react";

import { Button } from "@/components/ui/button";
import { useT } from "@/lib/i18n";

/** «Sign in with a passkey», under the password form. */
export function PasskeyButton({ busy, label, onClick }: { busy: boolean; label?: string; onClick: () => void }) {
  const { t } = useT();
  return (
    <>
      <div className="mt-4 flex items-center gap-2">
        <div className="h-px flex-1 bg-border" />
        <span className="text-xs text-muted-foreground">{t("common:misc.orElse")}</span>
        <div className="h-px flex-1 bg-border" />
      </div>
      <Button type="button" variant="outline" className="mt-4 w-full" disabled={busy} onClick={onClick}>
        <KeyRound className="mr-1.5 size-4" />
        {label ?? t("common:passkey.signIn")}
      </Button>
    </>
  );
}
