import { useEffect } from "react";

import { useOrgsStore } from "@/store/orgs.store";
import { usePeopleStore } from "@/store/people.store";
import { watchOccupancy } from "@/store/voice-occupancy";

/**
 * Lo que necesita la lista de Comunicación mientras está en pantalla: la
 * gente de la org (para «Nueva conversación») y quién anda por la voz de cada
 * canal.
 *
 * Una vez por org: depende de `orgId`, no sólo de las acciones de zustand, que
 * nunca cambian de identidad. Con sólo ellas, cambiar de organización no volvía
 * a pedir nada y la única forma de ver a los colegas de la nueva era recargar
 * la app («click derecho y reload», el reporte que lo destapó en `DMSwitcher`).
 *
 * El hilo abierto **no** se cierra aquí al cambiar de org: eso lo hace
 * `store/org-switch.ts`, que ve todos los cambios y no sólo los que pasan con
 * esta lista montada.
 *
 * Las conversaciones y lo no leído no van aquí: los pide `useNavData` para todo
 * el sidebar, porque el contador del riel se ve desde cualquier módulo.
 */
export function useCommsData() {
  const orgId = useOrgsStore((s) => s.currentOrgId);
  const fetchPeople = usePeopleStore((s) => s.fetchPeople);

  useEffect(() => {
    if (!orgId) return;
    fetchPeople(orgId).catch(() => {});
  }, [orgId, fetchPeople]);

  useEffect(() => watchOccupancy(orgId), [orgId]);
}
