import { toast } from "sonner";

import { copyText } from "@/lib/clipboard";
import type { useT } from "@/lib/i18n";

/** The mail did not go out: the link is offered to hand it over, without a
 *  place of its own on the screen. */
export function offerAccountLink(t: ReturnType<typeof useT>["t"], link: string, name: string) {
  toast.info(t("common:account.linkTitle"), {
    description: t("common:account.linkLead", { name }),
    duration: 30000,
    action: { label: t("common:account.copyLink"), onClick: () => void copyText(link) },
  });
}
