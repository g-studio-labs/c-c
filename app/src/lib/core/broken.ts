import i18next from "i18next";
import { toast } from "sonner";

/**
 * When the core breaks (a `RuntimeError` of WebAssembly), what was waiting for
 * it waits for ever, and it says nothing by itself. The page stays as it is,
 * because there may be something written in it: it is told, with a way out.
 */
export function watchForBreakage(giveBackTurn: () => void): void {
  let told = false;
  const look = (error: unknown) => {
    if (told || !(error instanceof WebAssembly.RuntimeError)) return;
    told = true;
    try {
      // The other tabs may be waiting for this one to renew the session.
      giveBackTurn();
    } catch {
      // Too broken for that too.
    }
    toast.error(i18next.t("common:start.brokeTitle"), {
      description: i18next.t("common:start.brokeBody"),
      duration: Infinity,
      action: { label: i18next.t("common:crash.reload"), onClick: () => window.location.reload() },
    });
  };
  window.addEventListener("error", (event) => look(event.error));
  window.addEventListener("unhandledrejection", (event) => look(event.reason));
}
