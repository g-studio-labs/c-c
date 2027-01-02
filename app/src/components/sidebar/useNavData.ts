import { useEffect } from "react";

import { act } from "@/lib/core/comms";
import { useAuthStore } from "@/store/auth.store";
import { useOrgsStore } from "@/store/orgs.store";
import { useTasksStore } from "@/store/tasks.store";

/**
 * Lo que la navegación necesita tener cargado desde que entras: el árbol de
 * espacios, el índice de documentos, lo no leído de los canales y la bandeja.
 *
 * Lo pedía `SpacesNavigator` al montarse, y funcionaba porque el árbol estaba
 * siempre en pantalla. Con un panel por módulo ya no: en Documentación o en
 * Comunicación el árbol no está montado, y los dos leen de él (los canales
 * **son** los espacios). Así que lo pide el sidebar, que sí está siempre —en
 * el móvil también, aunque sus hijos no se pinten—, y se vuelve a pedir al
 * cambiar de org: los espacios son de una, y un árbol viejo es el trabajo de
 * otro.
 */
export function useNavData() {
  const authed = useAuthStore((s) => !!s.accessToken);
  const currentOrgId = useOrgsStore((s) => s.currentOrgId);
  const fetchTree = useTasksStore((s) => s.fetchTree);
  const fetchDocIndex = useTasksStore((s) => s.fetchDocIndex);

  useEffect(() => {
    if (!authed) return;
    fetchTree();
    fetchDocIndex();
    // The bell, what is unread and the requests: the core asks for them.
    act({ do: "followOrg", orgId: currentOrgId }).catch(() => {});
  }, [authed, currentOrgId, fetchTree, fetchDocIndex]);
}
