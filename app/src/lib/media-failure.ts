import { useCallback, useEffect, useState } from "react";
import { currentMediaTicket, onMediaTicket } from "@/lib/url-ticket";
import { useAuthStore } from "@/store/auth.store";
import { useConnectionStore } from "@/store/connection.store";

/**
 * What an attachment is asked for with: the ticket in the web and, in the
 * desktop app, the access token that Rust puts on it (`cacmedia://`), which it
 * sends as it is, expired or not.
 */
export function mediaCredential(): string {
  return JSON.stringify([currentMediaTicket(), useAuthStore.getState().accessToken]);
}

/**
 * Whether an attachment could not be loaded, and when it is worth asking again:
 * with another credential (the one it was asked with had expired, or there was
 * none), or when the network or the server are back. It asks by itself: nobody
 * has to draw the text again. `fail` takes the credential it was asked with.
 */
export function useMediaFailure(url: string | undefined): [failed: boolean, fail: (credential: string) => void] {
  const [failure, setFailure] = useState<{ url?: string; credential: string } | null>(null);
  useEffect(() => {
    if (!failure) return;
    const again = () => setFailure(null);
    const ifAnother = () => mediaCredential() !== failure.credential && again();
    // It can have been renewed while this one was on its way.
    ifAnother();
    const stops = [
      onMediaTicket(ifAnother),
      useAuthStore.subscribe(ifAnother),
      useConnectionStore.subscribe((now, before) => before.failures > 0 && now.failures === 0 && again()),
    ];
    window.addEventListener("online", again);
    return () => {
      stops.forEach((stop) => stop());
      window.removeEventListener("online", again);
    };
  }, [failure]);
  const fail = useCallback((credential: string) => setFailure({ url, credential }), [url]);
  return [failure !== null && failure.url === url, fail];
}
