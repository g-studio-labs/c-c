import { useCallback, useEffect, useRef, useState } from "react";

import {
  autofillSupported,
  getPasskey,
  passkeysSupported,
  type PasskeyAnswer,
  type PasskeyChallenge,
} from "@/lib/passkeys";

/** A challenge lives five minutes on the server; the suggestion in the username
 *  field is re-armed before that. */
const REARM_MS = 4 * 60_000;

interface Ceremony {
  enabled: boolean;
  begin: () => Promise<PasskeyChallenge>;
  finish: (answer: PasskeyAnswer) => Promise<void>;
  onError: (error: unknown) => void;
}

/**
 * Signing in with a passkey, both ways: the button, and the suggestion the
 * browser offers in the username field (conditional mediation). Only one
 * `navigator.credentials.get` may be pending, so each start aborts the last.
 */
export function usePasskeySignIn(ceremony: Ceremony) {
  const supported = ceremony.enabled && passkeysSupported();
  const latest = useRef(ceremony);
  latest.current = ceremony;
  const pending = useRef<AbortController | null>(null);
  const [busy, setBusy] = useState(false);
  const [round, setRound] = useState(0);

  const next = () => {
    pending.current?.abort();
    pending.current = new AbortController();
    return pending.current;
  };

  useEffect(() => {
    if (!supported) return;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    void (async () => {
      if (!(await autofillSupported()) || stopped) return;
      const controller = next();
      try {
        const challenge = await latest.current.begin();
        if (controller.signal.aborted) return;
        timer = setTimeout(() => {
          controller.abort();
          setRound((r) => r + 1);
        }, REARM_MS);
        const answer = await getPasskey(challenge, { signal: controller.signal, mediation: "conditional" });
        await latest.current.finish(answer);
      } catch (error) {
        // Dismissed or replaced by the button: nothing to say.
        if (!controller.signal.aborted && !isDismissal(error)) latest.current.onError(error);
      }
    })();
    return () => {
      stopped = true;
      clearTimeout(timer);
      pending.current?.abort();
    };
  }, [supported, round]);

  const start = useCallback(async () => {
    const controller = next();
    setBusy(true);
    try {
      const challenge = await latest.current.begin();
      const answer = await getPasskey(challenge, { signal: controller.signal });
      await latest.current.finish(answer);
    } catch (error) {
      if (!controller.signal.aborted) latest.current.onError(error);
      setRound((r) => r + 1);
    } finally {
      setBusy(false);
    }
  }, []);

  return { supported, busy, start };
}

function isDismissal(error: unknown): boolean {
  const name = (error as { name?: string })?.name;
  return name === "AbortError" || name === "NotAllowedError";
}
