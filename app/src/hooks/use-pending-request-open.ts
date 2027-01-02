import { useEffect } from "react";
import { useNavigate } from "react-router-dom";

import { act } from "@/lib/core/comms";
import { enterOrg } from "@/lib/ir-en-org";
import { useAgentRequestsStore } from "@/store/agent-requests.store";

/**
 * Un agente pidió abrir un pedido (`request:open`): se pasa a la organización
 * del pedido, se navega a «Por atender» con él resaltado y se le dice al
 * servidor que se enseñó, que es lo que el MCP espera para contestar
 * `delivered: true`. De uno que no se encuentra no se dice que se enseñó.
 */
export function usePendingRequestOpen(): void {
  const pending = useAgentRequestsStore((s) => s.pendingOpen);
  const navigate = useNavigate();
  useEffect(() => {
    if (!pending) return;
    useAgentRequestsStore.getState().clearPendingOpen();
    void (async () => {
      const { code, nonce } = pending;
      const orgId = await act<string | null>({ do: "placeOfRequest", code }).catch(() => null);
      if (orgId && !enterOrg(orgId)) return;
      navigate(`/requests?open=${encodeURIComponent(code)}`);
      if (orgId) await act({ do: "requestShown", code, nonce }).catch(() => {});
    })();
  }, [pending, navigate]);
}
