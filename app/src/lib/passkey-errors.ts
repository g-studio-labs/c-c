import i18next from "i18next";

import { codigoDe } from "@/lib/api";
import { phraseFor } from "@/lib/server-errors";

/** What to tell the person when a passkey ceremony failed, on either side. */
export function passkeyErrorText(error: unknown): string {
  const name = (error as { name?: string })?.name;
  if (name === "NotAllowedError") return i18next.t("common:passkey.cancelled");
  if (name === "InvalidStateError") return i18next.t("errors:passkey-exists");
  const code = codigoDe(error) || (error instanceof Error ? error.message : "");
  return phraseFor(code, i18next.t("errors:passkey-error"));
}
