import i18next from "i18next";

/** Los rechazos del motor de Ansible, que Rust escribe en inglés, dichos a quien lee. */
export function enginePhrase(error: unknown): string {
  const message = error instanceof Error ? error.message : String(error);
  if (/is not what the package says|carries files its list does not name|does not match the hash/.test(message))
    return i18next.t("common:provisionSource.copyChanged");
  const folder = message.match(/^(.+) is not a folder$/);
  return folder ? i18next.t("common:provision.notAFolder", { path: folder[1] }) : message;
}
