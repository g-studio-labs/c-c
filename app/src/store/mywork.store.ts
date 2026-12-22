import { create } from "zustand";
import { persist } from "zustand/middleware";
import { core, type WorkState } from "@/lib/core/bridge";
import { useOrgsStore } from "@/store/orgs.store";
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
 * «Mi trabajo» vive en el core (`cac-core`), en el escritorio y en la web.
 *
 * Las reglas —qué pregunta cada lente, cuándo se tira un ámbito, cuándo se
 * recarga— están allí, una sola vez (`core/src/mywork`). Este store queda de
 * **espejo**: cada acción le dice al core lo que se quiere, y el estado que
 * pinta la pantalla es el que el core cuenta.
 *
 * Los cambios que tienen que verse al instante (la lente, quitar una fila,
 * mover un vencimiento) se aplican además aquí; el core contesta lo mismo.
 *
 * En cola, una detrás de otra: «cambia la lente» y «carga» salen seguidas, y
 * si la carga llegara antes preguntaría con la lente anterior.
 */
let queue: Promise<unknown> = Promise.resolve();

function tellCore<T>(tell: (work: typeof core.myWork) => Promise<T>): Promise<T> {
  const next = queue.then(() => tell(core.myWork));
  // Un fallo no atasca la cola: lo recibe quien lo pidió y lo siguiente sigue.
  queue = next.catch(() => {});
  return next;
}

/** Lo que se le dice sin esperar respuesta. */
const mention = (tell: (work: typeof core.myWork) => Promise<unknown>) => void tellCore(tell).catch(() => {});

function mirror(state: WorkState) {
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
 * el arranque, con el core ya en marcha.
 */
export async function connectMyWorkToCore(): Promise<void> {
  await core.on("myWork", mirror);
  // Una vez: la preferencia que estaba aquí pasa al core, que la guarda desde
  // ahora. Sin esto, actualizar devolvería a todo el mundo a «asignadas».
  const { lens, includeClosed } = legacyPreferences ?? {};
  if (lens) await tellCore((work) => work.setLens(lens));
  if (includeClosed) await tellCore((work) => work.setIncludeClosed(true));
  mirror(await tellCore((work) => work.state()));
}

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
        mention((work) => work.setLens(lens));
        set({ lens });
      },
      setScope: (scope) => {
        const sealed = scope && { ...scope, orgId: useOrgsStore.getState().currentOrgId };
        mention((work) => work.setScope(sealed));
        set({ scope: sealed });
      },
      setIncludeClosed: (includeClosed) => {
        mention((work) => work.setIncludeClosed(includeClosed));
        set({ includeClosed });
      },

      setVista: (v) => set({ vista: v }),

      load: async (orgId) => {
        await tellCore((work) => work.load(orgId));
        // El evento ya lo trajo; se vuelve a leer por si quien espera esta
        // promesa mira el estado antes de que el evento llegue.
        mirror(await tellCore((work) => work.state()));
      },

      ensureLoaded: async (orgId) => {
        await tellCore((work) => work.ensureLoaded(orgId));
        mirror(await tellCore((work) => work.state()));
      },

      olvidar: (taskId) => {
        mention((work) => work.forget(taskId));
        set((s) => ({ tasks: s.tasks.filter((t) => t.id !== taskId) }));
      },

      setDueLocal: (taskId, dueAt) => {
        mention((work) => work.setDueLocal(taskId, dueAt));
        const prev = get().tasks.find((t) => t.id === taskId)?.dueAt;
        set((s) => ({ tasks: s.tasks.map((t) => (t.id === taskId ? { ...t, dueAt } : t)) }));
        return prev;
      },

      // Si es nuestra, y el respiro entre recargas, lo decide el core.
      refrescarSiEsNuestra: (taskId, nueva = false) => mention((work) => work.taskEvent(taskId, nueva)),

      // El core quita la fila si deja de responder a la lente.
      setWatching: (taskId, on) => tellCore((work) => work.setWatching(taskId, on)),
    }),
    {
      name: STORAGE_KEY,
      // Sólo la vista, que es cosa de la pantalla: la lente y el interruptor los
      // guarda el core. Quien prefiere el kanban lo prefiere siempre, y volver a
      // la lista en cada arranque es pedirle el mismo clic todos los días.
      partialize: (s) => ({ vista: s.vista }),
    },
  ),
);
