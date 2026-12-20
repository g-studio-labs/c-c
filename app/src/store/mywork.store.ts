import { create } from "zustand";
import { persist } from "zustand/middleware";
import { api } from "@/lib/api";
import { isTauri } from "@/lib/platform";
import { useOrgsStore } from "@/store/orgs.store";
import type { APIResponse } from "@/types/auth";
import type { OpenTask, TaskView } from "@/types/task";


/**
 * "My work": everything open across every space, asked one question at a time.
 *
 * Until now the only cross-list view was the dashboard's eight-line summary,
 * and anything more meant opening lists one by one and remembering. The four
 * lenses are the questions people actually ask — what is mine, what did I
 * raise, what am I keeping an eye on, and what came from a client — and each is
 * a server-side filter rather than a slice of a big download, because "all the
 * open work in the organization" is not something a client should be holding.
 */

export type WorkLens = "assigned" | "created" | "watching" | "clients" | "all";

/**
 * What the tree has narrowed this view to, if anything.
 *
 * Picking a list used to take you to its board — a different screen with a
 * different question on it. Narrowing instead keeps the question you were
 * asking ("what is mine", "what am I following") and just points it somewhere
 * smaller, which is what makes the tree a filter rather than a menu.
 */
export interface WorkScope {
  kind: "space" | "list";
  id: string;
  name: string;
  /**
   * De qué organización es esta lista o espacio.
   *
   * Viaja con el filtro, y no aparte, porque la pregunta que hay que contestar
   * al cargar es «¿lo que hay puesto es de aquí?». Antes se contestaba
   * comparando con la organización de la carga anterior, que es otra pregunta:
   * la primera carga de la sesión no tenía anterior y **tiraba el filtro que
   * acababa de poner un clic** — de ahí que hiciesen falta dos.
   *
   * Obligatorio a propósito. Opcional querría decir que un ámbito sin sellar no
   * se tira nunca, que es el fallo de `64cd050` por la puerta de atrás.
   */
  orgId: string | null;
}

/**
 * The query each lens asks. Kept here so the page never builds URLs.
 *
 * Todas mandan `origin=any` menos la de clientes. El servidor, si no le dicen
 * nada, deja fuera lo que entró por un canal de cliente —tiene sentido para el
 * resumen del escritorio, que es de dónde viene ese comportamiento— pero aquí
 * mentía dos veces: una lista de cliente con siete tareas abiertas salía como
 * «0 visible» bajo una lente llamada **All**, y «asignadas a mí» se callaba un
 * ticket asignado a mí sólo porque lo levantó un cliente. Quién lo levantó es
 * otra pregunta, y tiene su propia lente.
 */
const LENS_QUERY: Record<WorkLens, string> = {
  assigned: "assignee=me&origin=any",
  created: "creator=me&origin=any",
  watching: "watcher=me&origin=any",
  clients: "origin=clients",
  all: "origin=any",
};

interface MyWorkState {
  lens: WorkLens;
  scope: WorkScope | null;
  /**
   * De qué organización son las tareas que hay cargadas.
   *
   * Para que un evento pueda pedir la misma lista otra vez sin que nadie se la
   * tenga que recordar. No decide nada sobre el filtro: eso lo contesta el
   * `orgId` del propio ámbito.
   */
  orgId: string | null;
  includeClosed: boolean;
  tasks: OpenTask[];
  loading: boolean;
  error: string | null;

  setLens: (lens: WorkLens) => void;
  /**
   * Acota a una lista o a un espacio. La organización la pone el store.
   *
   * No la pide al llamante a propósito: un sello que hay que acordarse de poner
   * es un sello que alguien se olvida, y el ámbito sin sellar es justo el que no
   * se tira nunca al cambiar de organización.
   */
  setScope: (scope: Omit<WorkScope, "orgId"> | null) => void;
  setIncludeClosed: (on: boolean) => void;
  /**
   * Cómo prefiere mirar esta persona: lista, tablero o calendario.
   *
   * Aquí y no en la pantalla porque tiene que sobrevivir al arranque, y este
   * store ya persiste. **Aparte de la del tablero de una lista**: son dos
   * preguntas distintas —«qué me toca a mí» y «cómo va este proyecto»— y ya
   * tenían dos respuestas por defecto distintas, lista y tablero. Una sola
   * preferencia compartida haría que elegir calendario aquí cambiara el tablero
   * de un proyecto, que es una sorpresa que nadie pidió.
   */
  vista: TaskView;
  setVista: (v: TaskView) => void;

  load: (orgId: string | null) => Promise<void>;
  /**
   * Lo que pidió la última carga buena (org, lente y si incluye lo cerrado).
   * Con eso `ensureLoaded` sabe si lo que hay ya responde a la pregunta.
   */
  loadedKey: string | null;
  /**
   * Carga sólo si lo que hay no responde ya a lo que se pregunta.
   *
   * Volver a «Mi trabajo» —desde la documentación, desde el árbol— pedía la
   * lista entera cada vez, aunque no hubiera cambiado nada: lo que cambia ya
   * llega por eventos (`refrescarSiEsNuestra`) y por la recarga al volver la
   * conexión. Sólo se pide de nuevo si cambió la org, la lente o el
   * interruptor, o si la última carga falló (jose, 18-oct-2026).
   */
  ensureLoaded: (orgId: string | null) => Promise<void>;
  /** Follow or unfollow, and drop the row when it leaves the lens you're in. */
  setWatching: (taskId: string, on: boolean) => Promise<void>;
  /**
   * Esa tarea ya no existe: quítala de aquí.
   *
   * Sin esto, borrar desde «My work» dejaba la tarjeta en pantalla —esta lista
   * la sirve su propio endpoint, y refrescar el tablero no la toca— así que
   * seguía pulsable y lo único que decía que había desaparecido era un «not
   * found» al abrirla. Quien lo veía volvía a borrar, y en una lista de tareas
   * parecidas el segundo intento se lleva la equivocada.
   *
   * Local y no una recarga: la fila ya no puede estar, y pedir la lista entera
   * para quitar una que sabemos que se fue es más lento y puede fallar.
   */
  olvidar: (taskId: string) => void;
  /**
   * Cambia el vencimiento de una tarea aquí, antes de que conteste el
   * servidor, y devuelve el que tenía para poder deshacerlo
   * (command-and-control-338). Arrastrar a un día y esperar la vuelta para ver
   * la tarjeta moverse se lee como que el arrastre no funcionó.
   */
  setDueLocal: (taskId: string, dueAt: string | null) => string | null | undefined;
  /**
   * Algo pasó con una tarea. Si es una de las que tenemos, se recarga.
   *
   * «My work» junta tareas de todas las listas, así que no tiene lista activa —
   * y el manejador de eventos se cortaba justo por eso, dejándola con lo que
   * hubiera cargado al abrirla. Mover una tarjeta desde otra sesión, o desde el
   * MCP, no cambiaba nada aquí hasta recargar la ventana entera.
   */
  refrescarSiEsNuestra: (taskId: string, nueva?: boolean) => void;
}

/**
 * Un respiro antes de recargar.
 *
 * Mover cinco tarjetas seguidas —lo normal cuando alguien ordena su tablero, y
 * exactamente lo que hace el MCP— son cinco eventos en un segundo. Sin esto
 * serían cinco peticiones para llegar al mismo sitio.
 */
const COALESCE_MS = 400;

/**
 * En el escritorio «Mi trabajo» vive en el core en Rust (`cac-core`).
 *
 * Las reglas de abajo —qué pregunta cada lente, cuándo se tira un ámbito,
 * cuándo se recarga— están allí, una sola vez, para que Android no las vuelva
 * a escribir. Este store queda de **espejo**: cada acción le dice al core lo
 * que se quiere, y el estado que pinta la pantalla llega por el evento
 * `core://mywork`. La versión web no tiene core y sigue con lo de abajo.
 *
 * Los cambios que tienen que verse al instante (la lente, quitar una fila,
 * mover un vencimiento) se aplican además aquí; el core contesta lo mismo.
 *
 * En cola, una detrás de otra: «cambia la lente» y «carga» salen seguidas, y
 * si la carga llegara antes preguntaría con la lente anterior.
 */
let queue: Promise<unknown> = Promise.resolve();

function tellCore<T = void>(command: string, args?: Record<string, unknown>): Promise<T> {
  const next = queue.then(async () => {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<T>(command, args);
  });
  // Un fallo no atasca la cola: lo recibe quien lo pidió y lo siguiente sigue.
  queue = next.catch(() => {});
  return next;
}

/** Lo que el core cuenta de «Mi trabajo». */
type CoreState = Pick<
  MyWorkState,
  "lens" | "scope" | "orgId" | "includeClosed" | "tasks" | "loading" | "error" | "loadedKey"
>;

function mirror(state: CoreState) {
  useMyWorkStore.setState({
    lens: state.lens,
    scope: state.scope,
    orgId: state.orgId,
    includeClosed: state.includeClosed,
    tasks: state.tasks,
    loading: state.loading,
    error: state.error,
    loadedKey: state.loadedKey,
  });
}

const STORAGE_KEY = "cac-mywork";

/**
 * La lente y el interruptor que una versión anterior guardó aquí. Leídos al
 * cargar el módulo, antes de que el store reescriba lo guardado sin ellos.
 */
function readLegacyPreferences(): { lens?: WorkLens; includeClosed?: boolean } | null {
  if (!isTauri) return null;
  try {
    const state = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "null")?.state;
    return state && ("lens" in state || "includeClosed" in state) ? state : null;
  } catch {
    return null;
  }
}

const legacyPreferences = readLegacyPreferences();

/**
 * Engancha el store al core: escucha sus cambios y trae lo que tenga. Lo llama
 * el arranque del escritorio, después de `core_init`.
 */
export async function connectMyWorkToCore(): Promise<void> {
  const { listen } = await import("@tauri-apps/api/event");
  await listen<CoreState>("core://mywork", (event) => mirror(event.payload));
  // Una vez: la preferencia que estaba aquí pasa al core, que la guarda desde
  // ahora. Sin esto, actualizar devolvería a todo el mundo a «asignadas».
  if (legacyPreferences?.lens) await tellCore("mywork_set_lens", { lens: legacyPreferences.lens });
  if (legacyPreferences?.includeClosed) await tellCore("mywork_set_include_closed", { on: true });
  mirror(await tellCore<CoreState>("mywork_state"));
}

/** Qué pregunta responde una carga. */
const scopeKey = (scope: Pick<WorkScope, "kind" | "id"> | null | undefined) =>
  scope ? `${scope.kind}:${scope.id}` : "";

const keyOf = (
  orgId: string | null,
  s: { lens: string; includeClosed: boolean; scope?: Pick<WorkScope, "kind" | "id"> | null },
) => `${orgId ?? ""}|${s.lens}|${s.includeClosed}|${scopeKey(s.scope)}`;
let temporizador: ReturnType<typeof setTimeout> | null = null;

export const useMyWorkStore = create<MyWorkState>()(
  persist(
    (set, get) => ({
      lens: "assigned",
      // Lista de salida, que es lo que había: «qué me toca» se lee de arriba
      // abajo. Quien prefiera otra cosa la elige una vez y se le respeta.
      vista: "list",
      scope: null,
      orgId: null,
      includeClosed: false,
      tasks: [],
      loading: false,
      error: null,
      loadedKey: null,

      setLens: (lens) => {
        if (isTauri) void tellCore("mywork_set_lens", { lens }).catch(() => {});
        set({ lens });
      },
      setScope: (scope) => {
        const sealed = scope && { ...scope, orgId: useOrgsStore.getState().currentOrgId };
        if (isTauri) void tellCore("mywork_set_scope", { scope: sealed }).catch(() => {});
        set({ scope: sealed });
      },
      setIncludeClosed: (includeClosed) => {
        if (isTauri) void tellCore("mywork_set_include_closed", { on: includeClosed }).catch(() => {});
        set({ includeClosed });
      },

      setVista: (v) => set({ vista: v }),

  load: async (orgId) => {
        if (isTauri) {
          await tellCore("mywork_load", { orgId });
          // El evento ya lo trajo; se vuelve a leer por si quien espera esta
          // promesa mira el estado antes de que el evento llegue.
          mirror(await tellCore<CoreState>("mywork_state"));
          return;
        }
        // Un filtro de otra organización se tira.
        //
        // Una lista es de una organización concreta, así que al cambiar se
        // quedaba filtrando por algo que ahí no existe: la pantalla salía vacía
        // y parecía que no tenías trabajo, no que había un filtro puesto. Y el
        // rótulo del filtro decía el nombre de una lista de la organización
        // anterior, que es peor todavía.
        //
        // Se le pregunta **al ámbito** de dónde es, no a la carga anterior de
        // dónde era. Son preguntas distintas y la segunda mentía: la primera
        // carga de la sesión no tiene anterior, así que tiraba el filtro que
        // acababa de poner un clic en el árbol — hacían falta dos clics para
        // filtrar. Y de paso vale para las cuatro formas que hay de cambiar de
        // organización, sin tener que acordarse de ninguna.
        const { scope } = get();
        if (scope && scope.orgId !== orgId) set({ scope: null });
        set({ orgId, loading: true, error: null });
        const asked = {
          lens: get().lens,
          includeClosed: get().includeClosed,
          scope: get().scope,
        };
        try {
          const scopeQuery =
            asked.scope?.kind === "space"
              ? `spaceId=${encodeURIComponent(asked.scope.id)}`
              : asked.scope?.kind === "list"
                ? `listId=${encodeURIComponent(asked.scope.id)}`
                : "";
          const partes = [
            orgId ? `orgId=${orgId}` : "",
            LENS_QUERY[asked.lens],
            asked.includeClosed ? "status=all" : "",
            scopeQuery,
            "limit=200",
          ].filter(Boolean);
          const res = await api.get<APIResponse<OpenTask[]>>(
            `/api/v1/tasks/?${partes.join("&")}`,
            true,
          );
          set({ tasks: res.data ?? [], loading: false, loadedKey: keyOf(orgId, asked) });
        } catch (e) {
          set({ error: String(e), loading: false, tasks: [] });
        }
      },

      ensureLoaded: async (orgId) => {
        if (isTauri) {
          await tellCore("mywork_ensure_loaded", { orgId });
          mirror(await tellCore<CoreState>("mywork_state"));
          return;
        }
        const s = get();
        // Un ámbito de otra org lo tira `load`; si lo hay, se carga.
        if (s.scope && s.scope.orgId !== orgId) return get().load(orgId);
        if (s.loadedKey === keyOf(orgId, s) && !s.error) return;
        return get().load(orgId);
      },

      olvidar: (taskId) => {
        if (isTauri) void tellCore("mywork_forget", { taskId }).catch(() => {});
        set((s) => ({ tasks: s.tasks.filter((t) => t.id !== taskId) }));
      },

      setDueLocal: (taskId, dueAt) => {
        if (isTauri) void tellCore("mywork_set_due_local", { taskId, dueAt }).catch(() => {});
        const prev = get().tasks.find((t) => t.id === taskId)?.dueAt;
        set((s) => ({ tasks: s.tasks.map((t) => (t.id === taskId ? { ...t, dueAt } : t)) }));
        return prev;
      },

      refrescarSiEsNuestra: (taskId, nueva = false) => {
        if (isTauri) {
          // Si es nuestra, y el respiro entre recargas, lo decide el core.
          void tellCore("mywork_task_event", { taskId, new: nueva }).catch(() => {});
          return;
        }
        // Sólo si ya la tenemos. Una organización con movimiento emite eventos
        // de tarjetas que a ti no te tocan, y recargar por cada una convertiría
        // esta pantalla en una encuesta continua.
        //
        // El precio de esa decisión, escrito para que nadie lo descubra solo:
        // una tarea que **entra** en tu trabajo —alguien te la asigna— no está
        // en la lista todavía, así que no se refresca sola. Eso sí llega a la
        // campana, que es donde de verdad hace falta enterarse.
        //
        // Salvo una tarea **nueva**: no puede estar todavía, y si la pantalla
        // ya no recarga al volver a ella (`ensureLoaded`), sin esto no
        // aparecería nunca. Hay pocas comparadas con los movimientos. Y sólo si
        // ya se cargó algo: si no, no hay lista que poner al día.
        if (nueva ? get().loadedKey === null : !get().tasks.some((t) => t.id === taskId)) return;
        if (temporizador) clearTimeout(temporizador);
        temporizador = setTimeout(() => {
          temporizador = null;
          void get().load(get().orgId);
        }, COALESCE_MS);
      },

      setWatching: async (taskId, on) => {
        if (isTauri) {
          // El core quita la fila si deja de responder a la lente.
          await tellCore("mywork_set_watching", { taskId, on });
          return;
        }
        const path = `/api/v1/tasks/${taskId}/watch`;
        if (on) await api.post<APIResponse<unknown>>(path, {}, true);
        else await api.delete<APIResponse<unknown>>(path, true);
        // Unfollowing from the "watching" lens should take the row away: it no
        // longer answers the question the screen is asking.
        if (!on && get().lens === "watching") {
          set((s) => ({ tasks: s.tasks.filter((t) => t.id !== taskId) }));
        }
      },
    }),
    {
      name: STORAGE_KEY,
      // Only the lens and the toggle: the work itself is asked for fresh, since
      // a stale list of what is pending is worse than a moment with none.
      // The scope is not kept: it is where you clicked a moment ago, and
      // reopening the app pointed at a list you no longer remember choosing is
      // a filter that looks like missing data.
      // La vista sí, y por lo mismo que la lente: es una preferencia de quien
      // mira, no un sitio donde se estaba. Quien prefiere el kanban lo prefiere
      // siempre, y volver a la lista en cada arranque es pedirle el mismo clic
      // todos los días.
      // En el escritorio la lente y el interruptor los guarda el core; aquí
      // sólo queda la vista, que es cosa de la pantalla.
      partialize: (s) =>
        isTauri ? { vista: s.vista } : { lens: s.lens, includeClosed: s.includeClosed, vista: s.vista },
    },
  ),
);
