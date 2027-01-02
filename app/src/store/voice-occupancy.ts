import { tellCall } from "@/lib/core/calls";

/**
 * Empieza a mirar quién anda por la voz de los canales de `orgId`; lo que
 * devuelve deja de hacerlo. El core pregunta cada tanto mientras alguien mire,
 * y los cuenta: lo miran a la vez el panel de Comunicación y la pantalla.
 */
export function watchOccupancy(orgId: string | null | undefined): () => void {
  if (!orgId) return () => {};
  tellCall({ ask: "watchOccupancy", orgId });
  let released = false;
  return () => {
    if (released) return;
    released = true;
    tellCall({ ask: "unwatchOccupancy" });
  };
}
