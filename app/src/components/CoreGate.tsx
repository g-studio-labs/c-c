import { useEffect } from "react";
import { CloudOff, Loader2 } from "lucide-react";

import { Brand } from "@/components/brand/Brand";
import { Button } from "@/components/ui/button";
import { startCore, useCoreStart } from "@/lib/core-session";
import { whyCoreCannotRun } from "@/lib/core/fits";
import { useT } from "@/lib/i18n";
import { isTauri } from "@/lib/platform";

const BODY = { noWasm: "common:start.noWasmBody", old: "common:start.oldBody", failed: "common:start.failedBody" } as const;

/**
 * Nothing that needs to know who is in is painted before the core says so. In
 * a browser it has to be downloaded, and that can fail: then it is said, with
 * a way to try again. The public pages stay out of here. On the desktop the
 * core is up before the first paint (`main.tsx`).
 */
export default function CoreGate({ children }: { children: React.ReactNode }) {
  const { t } = useT();
  const status = useCoreStart((s) => s.status);
  const unfit = isTauri ? null : whyCoreCannotRun();
  useEffect(() => {
    if (!isTauri && !unfit) startCore().catch(() => {});
  }, [unfit]);

  if (isTauri || (status === "ready" && !unfit)) return <>{children}</>;
  if (status === "starting" && !unfit) {
    return (
      <div className="flex min-h-screen items-center justify-center bg-background" role="status" aria-label={t("common:start.loading")}>
        <Loader2 className="h-6 w-6 animate-spin text-muted-foreground" />
      </div>
    );
  }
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
