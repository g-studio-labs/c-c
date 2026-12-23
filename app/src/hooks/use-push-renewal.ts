import { useEffect } from "react";
import { isWebBuild } from "@/lib/platform";
import { renewPush } from "@/lib/push";
import { useAuthStore } from "@/store/auth.store";

/** On the web, ties this browser's push subscription to the session signed in. */
export function usePushRenewal() {
  const userId = useAuthStore((s) => s.session?.id);
  // Not the token itself, which changes every hour within one session.
  const sessionId = useAuthStore((s) => sessionIdOf(s.accessToken));
  useEffect(() => {
    if (isWebBuild && userId) void renewPush(userId);
  }, [userId, sessionId]);
}

function sessionIdOf(token: string | null): string {
  try {
    const payload = (token ?? "").split(".")[1] ?? "";
    return JSON.parse(atob(payload.replace(/-/g, "+").replace(/_/g, "/"))).sid ?? "";
  } catch {
    return "";
  }
}
