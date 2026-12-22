import { core } from "@/lib/core/bridge";
import { emptySeat, reloadApp, startLeaving } from "@/lib/core/seat";
import { disablePush } from "@/lib/push";

/**
 * Salir en la web. Un navegador puede ser compartido, así que no queda nada de
 * la persona: ni el dispositivo suscrito a su campana, ni lo que los stores
 * guardaron para abrir rápido (notas, avisos, mi trabajo…), ni la sesión.
 *
 * El orden importa. La baja del push y la del refresh van **antes** de borrar
 * nada, porque la primera necesita el token; y al final se recarga, porque la
 * memoria de los stores volvería a escribir lo borrado en cuanto cambiaran.
 * Cada paso de red tiene un tope: salir no puede quedarse colgado.
 */
export async function leaveWeb(reload: () => void = reloadApp): Promise<void> {
  startLeaving();
  await bounded(disablePush());
  // El core revoca el refresh en el servidor, y se lo cuenta a las otras pestañas.
  await bounded(core.logout());
  emptySeat();
  reload();
}

function bounded(p: Promise<unknown>, ms = 3000): Promise<unknown> {
  return Promise.race([p.catch(() => {}), new Promise((r) => setTimeout(r, ms))]);
}
