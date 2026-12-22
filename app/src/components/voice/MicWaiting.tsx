import { Mic } from "lucide-react";
import { useEffect, useState } from "react";

import { useT } from "@/lib/i18n";
import { useVoice } from "@/store/voice.store";

/** Lo que tarda en decirse. Con el permiso ya dado se abre antes y no parpadea. */
const DELAY_MS = 700;

/** Dentro, con el micrófono pedido y sin abrir: nadie te oye todavía. */
export default function MicWaiting() {
  const { t } = useT();
  const waiting = useVoice((s) => s.estado === "dentro" && s.mic && !s.micLive);
  const [shown, setShown] = useState(false);
  useEffect(() => {
    if (!waiting) return setShown(false);
    const timer = setTimeout(() => setShown(true), DELAY_MS);
    return () => clearTimeout(timer);
  }, [waiting]);

  if (!waiting || !shown) return null;
  return (
    <p role="status" className="flex shrink-0 items-center justify-center gap-2 border-t bg-primary/5 px-4 py-2 text-center text-xs">
      <Mic className="size-3.5 shrink-0" /> {t("calls:micWaiting")}
    </p>
  );
}
