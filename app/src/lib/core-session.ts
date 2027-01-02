import { create } from "zustand";

import { core, type SessionView } from "@/lib/core/bridge";
import { connectLibraryToCore } from "@/lib/core/library";
import { connectCommsToCore } from "@/lib/core/comms";
import { connectCallsToCore } from "@/lib/core/calls";
import { sit } from "@/lib/core/seat";
import "@/store/comms-mirror";
import { legacySession, useAuthStore } from "@/store/auth.store";
import { useConnectionStore } from "@/store/connection.store";
import { connectActivityToCore } from "@/store/activity.store";
import { connectMyWorkToCore } from "@/store/mywork.store";
import { connectInvitationsToCore } from "@/store/invitations.store";
import { connectOrgSkillsToCore } from "@/store/org-skills.store";
import { connectOrgsToCore } from "@/store/orgs.store";
import { connectTasksToCore } from "@/store/tasks.store";
import { connectUsersToCore } from "@/store/users.store";

const BASE_URL = import.meta.env.VITE_API_URL ?? "https://cac.guz-studio.dev";

/** A download that never ends has to end up being told, too. */
const START_TIMEOUT_MS = 45_000;

function mirror(view: SessionView) {
  // The page of someone else shows nothing of whoever came in.
  if (!sit(view.session?.id ?? null)) return;
  useAuthStore.setState({ session: view.session, accessToken: view.accessToken });
}

/**
 * Arranca el core y pone su sesión en el store, **antes de pintar** lo que la
 * necesita. En el escritorio y en la web, en este orden:
 *
 * 1. El core lee la sesión que tenga guardada.
 * 2. Si una versión anterior del escritorio dejó una en `localStorage`, se le
 *    ofrece. El core la toma sólo si no tiene ninguna —la suya es más nueva
 *    por definición—. Sin este paso, actualizar la app mandaría a todo el
 *    mundo al login. En la web no hace falta: el core lee ese mismo registro.
 * 3. Se copia al store lo que el core diga, y se escucha lo que cambie después
 *    (entrar, salir, renovar).
 *
 * Si el core no arranca, el escritorio se queda sin sesión y enseña el login:
 * es mejor que pintar con una sesión que nadie va a poder renovar.
 */
export async function startCoreSession(): Promise<void> {
  await core.on("session", mirror);
  await core.init(BASE_URL);

  if (legacySession && core.adoptSession) {
    // Adopte o no, la copia vieja ya no hace falta: el `mirror` de abajo
    // reescribe lo guardado sin tokens. Un fallo aquí no puede dejar la app
    // sin pintar; lo peor que pasa es que esta persona vuelve a entrar.
    const { session, accessToken, refreshToken } = legacySession;
    await core.adoptSession(session, accessToken, refreshToken).catch(() => {});
    localStorage.removeItem("access_token");
  }

  mirror(await core.session());

  await core.on("connection", ({ status, failures, lastError }) =>
    useConnectionStore.setState({ stream: status, failures, lastError }),
  );
  await connectUsersToCore();
  await connectInvitationsToCore();
  await connectOrgSkillsToCore();
  await connectOrgsToCore();
  // «Mi trabajo» también vive en el core. Si esto falla la app arranca igual:
  // la pantalla se queda sin lista, no sin sesión.
  await connectMyWorkToCore().catch(() => {});
  await connectLibraryToCore().catch(() => {});
  await Promise.all([connectTasksToCore(), connectActivityToCore()]).catch(() => {});
  await connectCommsToCore().catch(() => {});
  await connectCallsToCore().catch(() => {});
}

export const useCoreStart = create<{ status: "starting" | "ready" | "failed" }>(() => ({ status: "starting" }));

let starting: Promise<void> | null = null;

/** Starts it once for the whole page, and says how it went. */
export function startCore(): Promise<void> {
  starting ??= Promise.race([
    startCoreSession(),
    new Promise<never>((_, reject) => setTimeout(() => reject(new Error("core-timeout")), START_TIMEOUT_MS)),
  ]).then(
    () => useCoreStart.setState({ status: "ready" }),
    (error) => {
      // Whoever asks again gets another try.
      starting = null;
      useCoreStart.setState({ status: "failed" });
      throw error;
    },
  );
  return starting;
}
