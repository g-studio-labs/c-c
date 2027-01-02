import { create } from "zustand";

import { core } from "@/lib/core/bridge";
import { ask, failureOf } from "@/lib/core/tasks";
import type { ActivityFilter, ActivityRow } from "@/types/activity";

/**
 * La actividad de CI de la org (R9), que lleva el core (`core/src/activity.rs`):
 * las páginas, lo que llega por el stream fundido encima sin volver a pedir, y
 * los intentos de un run en una sola fila. Aquí sólo se refleja.
 */
interface ActivityState {
  rows: ActivityRow[];
  /** El nombre del servicio del filtro, si alguna fila lo dice. */
  deployableName: string;
  hasMore: boolean;
  loading: boolean;
  error: string | null;

  load: (orgId: string, filter: ActivityFilter) => Promise<void>;
  loadMore: () => Promise<void>;
}

const NOTHING = { rows: [], deployableName: "", hasMore: false, loading: false, error: null };

export const useActivityStore = create<ActivityState>(() => ({
  ...NOTHING,
  // Un fallo queda en `error`, que es lo que pinta la pantalla.
  load: (orgId, filter) => ask({ ask: "openActivity", orgId, filter }).catch(() => {}),
  loadMore: () => ask({ ask: "moreActivity" }).catch(() => {}),
}));

export const connectActivityToCore = () =>
  core.on("activity", (view) =>
    useActivityStore.setState(
      view
        ? {
            rows: view.rows as ActivityRow[],
            deployableName: view.deployableName,
            hasMore: view.hasMore,
            loading: view.loading,
            error: failureOf(view),
          }
        : NOTHING,
    ),
  );
