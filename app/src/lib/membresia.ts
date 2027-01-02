import { askOrg } from "@/lib/core/org";
import { useTasksStore } from "@/store/tasks.store";

/**
 * Adopts a change of membership without signing in again. Renewing the token
 * and then reading the organizations is of the core (`reload_membership`).
 *
 * It is asked also where the event stream is the core's and has already
 * started it: the tree is read with the token, so it has to wait for the new
 * one, and that end is only known by asking.
 */
export async function adoptarMembresia(): Promise<void> {
  await askOrg({ ask: "reloadMembership" });
  await useTasksStore.getState().fetchTree();
}
