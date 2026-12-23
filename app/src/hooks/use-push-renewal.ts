import { useEffect } from "react";
import { isWebBuild } from "@/lib/platform";
import { renewPush } from "@/lib/push";
import { useAuthStore } from "@/store/auth.store";

/** On the web, ties this browser's push subscription to whoever is signed in. */
export function usePushRenewal() {
  const userId = useAuthStore((s) => s.session?.id);
  useEffect(() => {
    if (isWebBuild && userId) void renewPush(userId);
  }, [userId]);
}
