import { useEffect } from "react";
import { Loader2 } from "lucide-react";

import { CoreNotice } from "@/components/CoreNotice";
import { startCore, useCoreStart } from "@/lib/core-session";
import { unfitBrowser } from "@/lib/core/fits";
import { useT } from "@/lib/i18n";
import { isTauri } from "@/lib/platform";

/**
 * Nothing that needs to know who is in is painted before the core says so. In
 * a browser it has to be downloaded, and that can fail: then it is said, with
 * a way to try again. The public pages stay out of here, and the one that does
 * need the core, the door of a call, shows `CoreNotice` by itself. On the
 * desktop the core is up before the first paint (`main.tsx`).
 */
export default function CoreGate({ children }: { children: React.ReactNode }) {
  const { t } = useT();
  const status = useCoreStart((s) => s.status);
  const unfit = unfitBrowser();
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
  return <CoreNotice unfit={unfit} />;
}
