import { create } from "zustand";

import { ask } from "@/lib/core/tasks";
import { useOrgsStore } from "@/store/orgs.store";
import type { ReportProject, TransitionsMap } from "@/types/report";
import type { TelemetryConfig } from "@/types/telemetry";

/**
 * Las integraciones de la organización —los proyectos que mandan reportes— y
 * las dos máquinas de estados, que lleva el core: aquí sólo se guarda lo que
 * contestó.
 */
interface ReportsState {
  projects: ReportProject[];
  /** La máquina estricta, la de lo que ve un cliente. Null hasta que llega. */
  transitions: TransitionsMap | null;
  /** La de las tareas internas: un tablero corriente. Ver `ItemFlow`. */
  internalTransitions: TransitionsMap | null;

  fetchProjects: () => Promise<void>;
  /** Devuelve la llave de ingesta, que se ve una sola vez. */
  createProject: (payload: { name: string }) => Promise<string>;
  rotateProjectKey: (id: string) => Promise<string>;
  /**
   * Un PATCH de verdad: **lo que no viaja se queda como está**. Ausente es «no
   * lo toques», un valor es «ponlo», y el vacío es «bórralo» para los que se
   * pueden borrar.
   */
  updateProject: (
    id: string,
    patch: {
      name?: string;
      rateLimitPerHour?: number;
      rateLimitPerReporterPerHour?: number;
      webhookUrl?: string;
      webhookSecret?: string;
      defaultAssigneeUserId?: string;
      isActive?: boolean;
      listId?: string;
      telemetryConfig?: TelemetryConfig;
    },
  ) => Promise<void>;
  setProjectActive: (id: string, isActive: boolean) => Promise<void>;
  deleteProject: (id: string) => Promise<void>;
  fetchTransitions: () => Promise<void>;
}

export const useReportsStore = create<ReportsState>((set, get) => ({
  projects: [],
  transitions: null,
  internalTransitions: null,

  fetchProjects: async () => {
    const orgId = useOrgsStore.getState().currentOrgId;
    if (orgId) set({ projects: await ask<ReportProject[]>({ ask: "projects", orgId }) });
  },

  createProject: async ({ name }) => {
    const orgId = useOrgsStore.getState().currentOrgId ?? "";
    const key = await ask<string>({ ask: "createProject", orgId, name });
    await get().fetchProjects();
    return key;
  },

  rotateProjectKey: (id) => ask<string>({ ask: "rotateProjectKey", id }),

  updateProject: async (id, patch) => {
    await ask({ ask: "updateProject", id, patch });
    await get().fetchProjects();
  },

  // Pausar y reanudar mandan sólo la bandera.
  setProjectActive: (id, isActive) => get().updateProject(id, { isActive }),

  deleteProject: async (id) => {
    await ask({ ask: "deleteProject", id });
    await get().fetchProjects();
  },

  fetchTransitions: async () => {
    if (get().transitions) return;
    const { client, internal } = await ask<Record<"client" | "internal", TransitionsMap>>({ ask: "transitions" });
    set({ transitions: client, internalTransitions: internal });
  },
}));
