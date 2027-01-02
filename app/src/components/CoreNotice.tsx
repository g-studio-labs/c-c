import { CloudOff } from "lucide-react";

import { Brand } from "@/components/brand/Brand";
import { Button } from "@/components/ui/button";
import type { Unfit } from "@/lib/core/fits";
import { useT } from "@/lib/i18n";

const BODY = { noWasm: "common:start.noWasmBody", old: "common:start.oldBody", failed: "common:start.failedBody" } as const;

/** Why there is no core here, and what can be done about it. */
export function CoreNotice({ unfit }: { unfit: Unfit | null }) {
  const { t } = useT();
  return (
    <div className="flex min-h-screen flex-col items-center justify-center gap-4 bg-background p-6 text-center" role="alert">
      <Brand />
      <CloudOff className="h-8 w-8 text-muted-foreground" />
      <div className="max-w-sm space-y-1">
        <p className="font-medium">{t(unfit === "old" ? "common:start.oldTitle" : "common:start.failedTitle")}</p>
        <p className="text-sm text-muted-foreground">{t(BODY[unfit ?? "failed"])}</p>
      </div>
      {unfit === "old" && <p className="max-w-sm text-sm text-muted-foreground">{t("common:start.oldPhone")}</p>}
      {/* The whole page: after a publication it may be asking for a file that
          is not there any more. An old browser is as old the second time. */}
      {unfit !== "old" && <Button onClick={() => window.location.reload()}>{t("common:start.retry")}</Button>}
    </div>
  );
}
