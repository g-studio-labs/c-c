import { create } from "zustand";
import { persist } from "zustand/middleware";
import type { ChannelRules, Filed, NodeKind, OpenListState, TaskAsk, TaskPatch, TaskState, TreeState } from "cac-web";
import { api, apiUrl } from "@/lib/api";
import { core } from "@/lib/core/bridge";
import { ask, failureOf } from "@/lib/core/tasks";
import { useAuthStore } from "@/store/auth.store";
import { useOrgsStore } from "@/store/orgs.store";
import type { APIResponse } from "@/types/auth";

/** Where a dragged node lands relative to the row it was dropped on. */
export type DropWhere = "before" | "after" | "inside";

/**
 * Enough to move a node: what it is, and what it currently hangs off.
 *
 * The parent travels with the reference because "drop it after this list" has
 * to resolve to a container, and the tree already knows which one — asking the
 * server again would be a round-trip for something on screen.
 */
export interface TreeNodeRef {
  id: string;
  kind: "folder" | "list";
  /** The folder it sits in; null means directly under the space. */
  parentId: string | null;
}
import type {
  BoardResponse,
  SpaceTree,
  TaskDetail,
  TaskTag,
  ItemVisibility,
  Doc,
  DocMark,
  DocTabKey,
  TaskView,
  DocVersion,
  DocAttachment,
  DocOwnerKind,
  DocResponse,
  UpdateTaskPayload,
  TaskPriority,
  TaskStatus,
  DocSectionHit,
} from "@/types/task";
import type { CreateReportProjectResult, ReportProject, ReportStatus } from "@/types/report";

interface TasksState {
  tree: SpaceTree[];
  /** Las etiquetas que se le pueden poner a la tarea abierta. */
  tags: TaskTag[];
  loadingTree: boolean;
  error: string | null;

  /** Persisted so reopening the module lands on the list you were using. */
  activeListId: string | null;
  board: BoardResponse | null;
  loadingBoard: boolean;

  openTaskId: string | null;
  detail: TaskDetail | null;
  loadingDetail: boolean;
  /**
   * Por qué no se pudo abrir. Antes esto se perdía en el `error` general del
   * store, que esta pantalla no mira, así que el motivo real —«list not
   * found»— no llegaba a ninguna parte y sólo quedaba «Could not load this
   * task»: un callejón que no se puede ni buscar ni reportar.
   */
  detailError: string | null;
  /** Si el core dejó ese fallo anotado como tarjeta en cac. */
  detailFiled: Filed;

  fetchTree: () => Promise<void>;
  /**
   * Ésta es la lista en la que estamos, sin pedir su tablero.
   *
   * Para quien sólo necesita que el árbol la resalte: pulsar una lista lleva a
   * «mi trabajo», no al tablero, así que pedirlo ahí es una petición que no se
   * llega a enseñar. Quien sí va al tablero pasa por `selectList`.
   */
  focusList: (listId: string) => void;
  /**
   * Se pasa a mirar un espacio entero: ni lista activa ni documento abierto.
   * Con la lista anterior puesta, el árbol seguiría resaltándola al lado del
   * espacio que se acaba de pulsar.
   */
  focusSpace: () => void;
  selectList: (listId: string) => Promise<void>;
  refreshBoard: () => Promise<void>;

  createSpace: (name: string) => Promise<void>;
  /**
   * Abre —o encuentra— la sala general de la organización.
   *
   * Idempotente en el servidor: pedirla dos veces devuelve la misma, así que
   * dos admins pulsando a la vez no crean dos salas.
   */
  abrirSalaGeneral: () => Promise<void>;
  renameSpace: (id: string, name: string) => Promise<void>;
  /** Cambia la clave del espacio; la anterior se sigue aceptando (cac#203). */
  setSpaceKey: (id: string, key: string) => Promise<void>;
  setSpaceColor: (id: string, color: string) => Promise<void>;
  deleteSpace: (id: string) => Promise<void>;
  /** Returns the new folder's id, which is what lets `Tab` nest under it. */
  createFolder: (spaceId: string, name: string, parentFolderId?: string) => Promise<string | undefined>;
  renameFolder: (id: string, name: string) => Promise<void>;
  deleteFolder: (id: string) => Promise<void>;
  createList: (spaceId: string, name: string, folderId?: string) => Promise<void>;
  renameList: (id: string, name: string) => Promise<void>;
  deleteList: (id: string) => Promise<void>;

  moveSpace: (id: string, dir: "up" | "down") => Promise<void>;
  moveFolder: (id: string, dir: "up" | "down") => Promise<void>;
  /**
   * Drag-and-drop in the tree: drop `dragged` before/after `target`, or inside
   * it when the target is a folder.
   *
   * The server has taken neighbours rather than a position all along — the same
   * shape `moveTask` uses — so a drop is one row updated, not every sibling
   * after it renumbered.
   */
  dropNode: (dragged: TreeNodeRef, target: TreeNodeRef, where: DropWhere) => Promise<void>;
  duplicateFolder: (id: string) => Promise<void>;
  /**
   * Alphabetical order for one container's children.
   *
   * One request rather than a move per child: a sort that half-applied would
   * leave a tree that is neither the old order nor the new one, and the server
   * decides the order so there is no way to ask for one that isn't sorted.
   */
  sortChildren: (kind: "space" | "folder", id: string) => Promise<void>;
  moveFolderToSpace: (id: string, spaceId: string) => Promise<void>;
  moveListToSpace: (id: string, spaceId: string) => Promise<void>;
  createSubtask: (parentId: string, title: string) => Promise<void>;

  /**
   * The columns of one list, whichever list that is.
   *
   * The detail used to read `board.statuses`, which is the columns of the board
   * that happens to be open — so opening a task from "my work" or from a
   * notification offered an empty menu and no way to change its state. They are
   * asked for by list because that is what they belong to.
   */
  statusesOf: (listId: string) => Promise<TaskStatus[]>;

  createTask: (
    title: string,
    statusId?: string,
    visibility?: ItemVisibility,
    /** Markdown body, for callers that have more than a title — chat→task does. */
    description?: string,
  ) => Promise<void>;
  /**
   * Raise a task anywhere, with everything decided up front.
   *
   * Separate from `createTask`, which raises one in the board you are looking
   * at. This one is told where to put it, so "my work" can create without
   * navigating — and it sends the date and the people in the same request,
   * because a task that exists for a moment with nobody on it and no date is
   * visible to everyone watching and wrong while it lasts.
   */
  createTaskIn: (input: {
    listId: string;
    title: string;
    priority?: TaskPriority;
    dueAt?: string | null;
    assigneeIds?: string[];
    visibility?: ItemVisibility;
  }) => Promise<void>;
  moveTask: (taskId: string, statusId: string, afterId: string, beforeId: string) => Promise<void>;
  /**
   * A una columna de «Mi trabajo», que es un estado y no un sitio: la columna
   * de su lista la resuelve el core.
   */
  moveToStatus: (taskId: string, status: ReportStatus) => Promise<void>;
  /** Ponerle ese día (`YYYY-MM-DD`), o quitárselo. Se ve ya en «Mi trabajo». */
  setDueDay: (taskId: string, day: string | null) => Promise<void>;
  openTask: (id: string) => Promise<void>;
  /** Re-read the open task without unmounting the drawer. See the impl. */
  refreshOpenTask: () => Promise<void>;
  closeTask: () => void;
  updateTask: (id: string, patch: UpdateTaskPayload) => Promise<void>;
  deleteTask: (id: string) => Promise<void>;
  addComment: (
    taskId: string,
    body: string,
    visibility?: ItemVisibility,
    /** Con esto, además de publicarse queda en el registro del proyecto. */
    decision?: { title: string; body: string; tag: string },
  ) => Promise<void>;
  editComment: (taskId: string, commentId: string, body: string) => Promise<void>;
  deleteComment: (taskId: string, commentId: string) => Promise<void>;
  uploadAttachment: (taskId: string, file: File) => Promise<{ url: string; fileName: string } | null>;
  deleteAttachment: (taskId: string, attachmentId: string) => Promise<void>;
  createTag: (orgId: string, name: string, color: string) => Promise<TaskTag | null>;
  setTagColor: (id: string, color: string) => Promise<void>;

  // ── The channel a space or list belongs to ──
  //
  // Two separate things, and conflating them is how you end up with a list bound
  // to a client whose settings nobody can reach: *binding* says which channel a
  // node belongs to, *configuring* changes how that channel behaves.
  bindNode: (kind: ChannelOwner, id: string, name: string, projectId: string) => Promise<void>;
  fetchChannel: (kind: ChannelOwner, id: string) => Promise<ReportProject | null>;
  createChannel: (spaceId: string) => Promise<CreateReportProjectResult | null>;
  updateChannel: (kind: ChannelOwner, id: string, rules: ChannelRules) => Promise<void>;
  rotateChannelKey: (kind: ChannelOwner, id: string) => Promise<string>;
  /**
   * Every channel of the current organization, for the picker that binds a node
   * to one that already exists.
   *
   * Here rather than on a reports store because the tree is where channels are
   * managed now, and a list of clients is not a fact about the reports screen.
   */
  channels: ReportProject[];
  fetchChannels: () => Promise<void>;
  /**
   * Mover la bandeja: en qué lista aparecen los reportes que llegan por la key.
   *
   * Manda **sólo** ese campo, que es posible desde que el `PATCH` dejó de
   * borrar lo que no se menciona. Antes había que reenviar la configuración
   * entera —nombre, orígenes, límites, webhook— y omitir el webhook lo borraba
   * junto con su secreto.
   */
  setChannelInbox: (projectId: string, listId: string) => Promise<void>;

  // ── Docs: one markdown overview per space/folder/list ──
  /** Which nodes carry a document, keyed `kind:id` — drives the navigator mark. */
  docIndex: Record<string, DocMark>;
  /**
   * Cómo prefiere mirar un tablero esta persona.
   *
   * **Local, y no compartido con el equipo**: dos personas pueden mirar la misma
   * lista de formas distintas, y quien prefiere el kanban lo prefiere siempre.
   * Sin persistir, cada arranque le pedía el mismo clic.
   *
   * Aparte de la de «Mi trabajo» a propósito: son dos preguntas distintas —«cómo
   * va este proyecto» y «qué me toca a mí»— y ya tenían distinto valor por
   * defecto. Compartir una sola haría que elegir calendario en una cambiara la
   * otra, que es una sorpresa que nadie pidió.
   */
  boardView: TaskView;
  setBoardView: (v: TaskView) => void;
  /**
   * The node whose overview is on screen; null when a board is.
   *
   * Lleva la organización del documento, y la pantalla sólo lo pinta si es la
   * que está en pantalla. Está persistido, así que antes sobrevivía a cambiar
   * de org —y a cerrar la app— y se veía el documento de otra dentro de ésta.
   * Ver `store/org-switch.ts`.
   */
  activeDoc: { kind: DocOwnerKind; id: string; name: string; orgId: string } | null;
  doc: DocResponse | null;
  loadingDoc: boolean;
  fetchDocIndex: () => Promise<void>;
  /** Responsable, revisión y línea fijada. Sin el campo, no se toca. */
  /**
   * Añade texto al final de una sección de **otro** nodo.
   *
   * Aparte de `saveDoc` porque no toca el documento abierto: guardar un mensaje
   * en la documentación se hace desde el chat, con el documento cerrado.
   */
  appendToDoc: (
    kind: DocOwnerKind,
    id: string,
    tab: DocTabKey,
    text: string,
  ) => Promise<void>;
  /** Apunta una decisión en el registro de otro nodo, con su procedencia. */
  addDecisionTo: (
    kind: DocOwnerKind,
    id: string,
    d: {
      title: string;
      body: string;
      tag: string;
      origin: "message" | "doc";
      originMessageId?: string;
      originChannelId?: string;
    },
  ) => Promise<void>;
  /** Apunta una decisión en el registro del documento abierto. */
  addDecision: (d: { title: string; body: string; tag: string; taskIds?: string[]; sectionIds?: string[] }) => Promise<void>;
  /** Enlaza una decisión a tareas o secciones (ver `DecisionLink`). */
  linkDecision: (decisionId: string, links: { taskIds?: string[]; sectionIds?: string[] }) => Promise<void>;
  /** Quita un enlace de una decisión: queda marcado, no se borra. */
  unlinkDecision: (decisionId: string, linkId: string) => Promise<void>;
  /** Secciones de la org por su título, para enlazarlas a una decisión. */
  searchDocSections: (orgId: string, q: string) => Promise<DocSectionHit[]>;
  /** El historial de una sección, lo más reciente primero. */
  docVersions: (tab: DocTabKey) => Promise<DocVersion[]>;
  /** Devuelve una sección a un estado anterior. Restaurar también es un guardado. */
  restoreDoc: (versionId: string) => Promise<void>;
  patchDoc: (fields: {
    maintainerId?: string;
    pinnedLine?: string;
    reviewed?: boolean;
  }) => Promise<void>;
  openDoc: (kind: DocOwnerKind, id: string, name: string) => Promise<void>;
  closeDoc: () => void;
  /** Guarda una sección; por omisión la primera, que es la que ya existía. */
  /** Devuelve el hash de la versión que acaba de quedar, para el siguiente guardado. */
  saveDoc: (body: string, tab?: DocTabKey, baseHash?: string) => Promise<string | undefined>;
  uploadDocAttachment: (file: File) => Promise<{ url: string; fileName: string } | null>;
}

/** Which node owns the binding. Folders can't: the backend has no such column. */
export type ChannelOwner = "space" | "list";

const msg = (e: unknown) => (e instanceof Error ? e.message : String(e));

/**
 * Las tareas viven en el core (`cac-core`), en el escritorio y en la web: el
 * árbol, el tablero de la lista en pantalla y la tarea abierta. Las reglas
 * —qué se recarga con un evento, mover antes de que conteste el servidor y
 * deshacerlo si no lo acepta, qué respuesta llega tarde— están allí una sola
 * vez. De eso, este store es el **espejo**: cada acción se le pide al core
 * (`ask`) y lo que se pinta es lo que él cuenta.
 *
 * Aquí quedan los documentos, que todavía no han pasado, y lo que es de la
 * pantalla: la lista y el documento donde estabas, y la vista.
 *
 * Qué lista y qué tarea se miran se apunta además aquí en el acto. Mientras el
 * core no lo haya oído, lo que cuente es de antes y no se hace caso.
 */
let choosingList = 0;
let choosingTask = 0;

async function whileChoosing<T>(piece: "list" | "task", tell: () => Promise<T>): Promise<T> {
  const count = (by: number) => (piece === "list" ? (choosingList += by) : (choosingTask += by));
  count(1);
  try {
    return await tell();
  } finally {
    if (count(-1) === 0) {
      const now = await core.tasks.state();
      if (piece === "list") mirrorList(now.openList);
      else mirrorTask(now.task);
    }
  }
}

/** Con la organización que tiene el core: sin ella, «ninguna lista» no dice nada. */
let treeOrgId: string | null = null;

function mirrorTree(state: TreeState) {
  treeOrgId = state.orgId ?? null;
  const error = failureOf(state);
  useTasksStore.setState({
    // La sala general, con los demás: de aquí salen los canales.
    tree: [...(state.general ? [state.general] : []), ...state.spaces] as SpaceTree[],
    loadingTree: state.loading,
    ...(error || state.loading ? { error } : {}),
  });
}

function mirrorList(state: OpenListState) {
  const { activeListId } = useTasksStore.getState();
  const same = (state.listId ?? null) === activeListId;
  if (!same && choosingList > 0) return;
  const error = failureOf(state);
  useTasksStore.setState({
    board: (state.board ?? null) as BoardResponse | null,
    loadingBoard: state.loading,
    // La lista ya no está en el árbol. Sin árbol —salió la persona— la que se
    // estaba mirando se guarda, para volver a ella.
    ...(same || !treeOrgId ? {} : { activeListId: state.listId ?? null }),
    ...(error ? { error } : {}),
  });
}

function mirrorTask(state: TaskState) {
  const { openTaskId } = useTasksStore.getState();
  if ((state.taskId ?? null) !== openTaskId && choosingTask > 0) return;
  useTasksStore.setState({
    openTaskId: state.taskId ?? null,
    detail: (state.detail ?? null) as TaskDetail | null,
    loadingDetail: state.loading,
    detailError: failureOf(state),
    detailFiled: state.crash,
    tags: state.tags as TaskTag[],
  });
}

/** Le dice al core qué lista se mira. Su tablero se pide aparte. */
const pickList = (listId: string | null) => whileChoosing("list", () => ask({ ask: "selectList", listId }));

/** Las lecturas: el fallo queda en el estado, que es donde lo mira la pantalla. */
const read = (question: TaskAsk) => ask(question).catch(() => {});

/**
 * Engancha el store al core: escucha sus cambios y le dice la lista en la que
 * se estaba. Lo llama el arranque, con el core ya en marcha.
 */
export async function connectTasksToCore(): Promise<void> {
  const resume = async () => {
    const { activeListId } = useTasksStore.getState();
    if (activeListId) await pickList(activeListId);
  };
  await core.on("tree", mirrorTree);
  await core.on("openList", mirrorList);
  await core.on("task", mirrorTask);
  // Quien entra después empieza sin lista en el core.
  useAuthStore.subscribe((now, before) => {
    if (now.session && now.session.id !== before.session?.id) void resume().catch(() => {});
  });
  await resume();
}

/** Lo que cambia de una tarea, como lo pide el core. */
function patchOf({ dueAt, clearDueAt, ...patch }: UpdateTaskPayload): TaskPatch {
  if (clearDueAt) return { ...patch, due: "clear" };
  return dueAt ? { ...patch, due: { set: { day: dueAt.slice(0, 10) } } } : patch;
}

export const useTasksStore = create<TasksState>()(
  persist(
    (set, get) => ({
      tree: [],
      tags: [],
      loadingTree: false,
      error: null,
      activeListId: null,
      board: null,
      loadingBoard: false,
      openTaskId: null,
      docIndex: {},
      boardView: "board",
      activeDoc: null,
      doc: null,
      loadingDoc: false,
      detail: null,
      loadingDetail: false,
      detailError: null,
      detailFiled: "No",

      fetchTree: async () => {
        const orgId = useOrgsStore.getState().currentOrgId;
        // Sin organización no hay árbol que pedir.
        if (orgId) await read({ ask: "loadTree", orgId });
        else set({ tree: [] });
      },

      // Picking a list means "show me the board" — leave any open document.
      focusList: (listId) => {
        set({ activeListId: listId, board: null, activeDoc: null, doc: null });
        void pickList(listId).catch(() => {});
      },

      focusSpace: () => {
        set({ activeListId: null, board: null, activeDoc: null, doc: null });
        void pickList(null).catch(() => {});
      },

      selectList: async (listId) => {
        get().focusList(listId);
        await get().refreshBoard();
      },

      refreshBoard: () => read({ ask: "refreshBoard" }),

      // ─── Tree mutations ─────────────────────────────────────────────────

      abrirSalaGeneral: () => ask({ ask: "openGeneralRoom" }),
      createSpace: (name) => ask({ ask: "createSpace", name }),
      renameSpace: (id, name) => ask({ ask: "renameNode", kind: "space", id, name }),
      setSpaceKey: (id, key) => ask({ ask: "setSpaceKey", id, key }),
      setSpaceColor: (id, color) => ask({ ask: "setSpaceColor", id, color }),
      deleteSpace: (id) => ask({ ask: "deleteNode", kind: "space", id }),
      createFolder: (spaceId, name, parentFolderId) =>
        ask<string>({ ask: "createNode", ...parentOf(spaceId, parentFolderId), kind: "folder", name }),
      renameFolder: (id, name) => ask({ ask: "renameNode", kind: "folder", id, name }),
      deleteFolder: (id) => ask({ ask: "deleteNode", kind: "folder", id }),
      createList: async (spaceId, name, folderId) => {
        const id = await ask<string>({ ask: "createNode", ...parentOf(spaceId, folderId), kind: "list", name });
        await get().selectList(id);
      },
      renameList: (id, name) => ask({ ask: "renameNode", kind: "list", id, name }),
      deleteList: (id) => ask({ ask: "deleteNode", kind: "list", id }),

      moveSpace: (id, dir) => ask({ ask: "stepNode", kind: "space", id, up: dir === "up" }),
      moveFolder: (id, dir) => ask({ ask: "stepNode", kind: "folder", id, up: dir === "up" }),
      dropNode: (dragged, target, at) =>
        ask({ ask: "dropNode", kind: dragged.kind, id: dragged.id, targetKind: target.kind, targetId: target.id, at }),
      sortChildren: (kind, id) => ask({ ask: "sortChildren", kind, id }),
      duplicateFolder: (id) => ask({ ask: "duplicateFolder", id }),
      moveFolderToSpace: (id, spaceId) => ask({ ask: "moveToSpace", kind: "folder", id, spaceId }),
      moveListToSpace: (id, spaceId) => ask({ ask: "moveToSpace", kind: "list", id, spaceId }),

      // ─── Tasks ──────────────────────────────────────────────────────────

      createSubtask: async (parentId, title) => {
        // En la lista de su tarea: desde «Mi trabajo» no hay ninguna activa.
        const { detail, activeListId } = get();
        const listId = (detail?.task.id === parentId && detail.task.listId) || activeListId;
        if (listId) await ask({ ask: "createTask", listId, task: { title, parentId } });
      },

      statusesOf: (listId) => ask<TaskStatus[]>({ ask: "columns", listId }),

      // `visibility` is sent only when a choice was made: omitting it lets the
      // server apply its default, which is "the client sees it".
      createTask: async (title, statusId, visibility, description) => {
        const listId = get().activeListId;
        if (listId) await ask({ ask: "createTask", listId, task: { title, statusId, visibility, description } });
      },

      createTaskIn: async ({ listId, dueAt, ...task }) => {
        await ask({ ask: "createTask", listId, task: { ...task, dueDay: dueAt?.slice(0, 10) } });
      },

      moveTask: (taskId, statusId, afterId, beforeId) =>
        ask({ ask: "moveTask", plan: { taskId, statusId, afterId: afterId || null, beforeId: beforeId || null } }),

      moveToStatus: (taskId, status) => ask({ ask: "dropOnStatus", taskId, status }),
      setDueDay: (taskId, day) => ask({ ask: "setDueDay", taskId, day }),

      openTask: async (id) => {
        set({ openTaskId: id, loadingDetail: true, detail: null, detailError: null });
        await whileChoosing("task", () => read({ ask: "openTask", taskId: id }));
      },

      refreshOpenTask: () => read({ ask: "refreshTask" }),

      closeTask: () => {
        set({ openTaskId: null, detail: null });
        void whileChoosing("task", () => ask({ ask: "closeTask" })).catch(() => {});
      },

      updateTask: (taskId, patch) => ask({ ask: "updateTask", taskId, patch: patchOf(patch) }),
      deleteTask: (taskId) => ask({ ask: "deleteTask", taskId }),
      addComment: (taskId, body, visibility, decision) =>
        ask({ ask: "addComment", taskId, body, visibility, decision }),
      editComment: (_taskId, commentId, body) => ask({ ask: "editComment", commentId, body }),
      deleteComment: (_taskId, commentId) => ask({ ask: "deleteComment", commentId }),

      // Uploads go through the backend (multipart), which proxies image-service
      // so its API key never reaches the app.
      uploadAttachment: async (taskId, file) => {
        const form = new FormData();
        form.append("file", file);
        try {
          const res = await api.postForm<APIResponse<{ url: string; fileName: string }>>(
            `/api/v1/tasks/${taskId}/attachments`,
            form,
          );
          if (!res.success || !res.data) throw new Error(res.error ?? "Upload failed");
          // The Attachments section reads `detail`, so without this the file
          // was on the server and nowhere on screen — which is most of why
          // attaching one looked like it had failed.
          if (get().openTaskId === taskId) void get().refreshOpenTask();
          return { url: absoluteUrl(res.data.url), fileName: res.data.fileName };
        } catch (e) {
          set({ error: msg(e) });
          return null;
        }
      },

      deleteAttachment: (_taskId, attachmentId) => ask({ ask: "deleteAttachment", attachmentId }),

      setBoardView: (v) => set({ boardView: v }),

      fetchDocIndex: async () => {
        const orgId = useOrgsStore.getState().currentOrgId;
        if (!orgId) return;
        try {
          const res = await api.get<APIResponse<Record<string, DocMark>>>(
            `/api/v1/docs/?orgId=${orgId}`,
          );
          set({ docIndex: res.success && res.data ? res.data : {} });
        } catch {
          // The mark is decoration; a failure here shouldn't break the navigator.
        }
      },

      openDoc: async (kind, id, name) => {
        // Showing a document replaces the board, so the open task drawer goes too.
        // La org de quien lo abre, de entrada: se abre desde el árbol, que es el
        // de la org en pantalla. Si el servidor dice otra —un enlace a un doc
        // de otra org—, manda la suya.
        const orgId = useOrgsStore.getState().currentOrgId ?? "";
        if (get().openTaskId) get().closeTask();
        set({ activeDoc: { kind, id, name, orgId }, doc: null, loadingDoc: true });
        try {
          const res = await api.get<APIResponse<DocResponse>>(`/api/v1/docs/${kind}/${id}`);
          if (get().activeDoc?.id !== id) return; // switched away mid-flight
          const data = res.success && res.data ? res.data : null;
          set({
            doc: data,
            ...(data?.orgId ? { activeDoc: { kind, id, name, orgId: data.orgId } } : {}),
          });
        } catch (e) {
          set({ error: msg(e) });
        } finally {
          if (get().activeDoc?.id === id) set({ loadingDoc: false });
        }
      },

      closeDoc: () => set({ activeDoc: null, doc: null }),

      patchDoc: async (fields) => {
        const target = get().activeDoc;
        if (!target) return;
        const res = await api.patch<APIResponse<Doc>>(
          `/api/v1/docs/${target.kind}/${target.id}`,
          fields,
        );
        // Se funde en vez de recargar: el cuerpo de las pestañas no cambia y
        // volver a pedirlo haría parpadear el texto que se está leyendo.
        if (res.success && res.data) {
          const doc = get().doc;
          set({
            doc: doc
              ? { ...doc, doc: res.data }
              : { doc: res.data, tabs: [], decisions: [], attachments: [] },
          });
        }
        // El navegador pinta la línea fijada y el aviso de frescura.
        await get().fetchDocIndex();
      },

      saveDoc: async (body, tab = "overview", baseHash) => {
        const target = get().activeDoc;
        if (!target) return;
        const res = await api.put<APIResponse<DocResponse>>(
          `/api/v1/docs/${target.kind}/${target.id}/tabs/${tab}`,
          // El hash de la versión que se estaba editando. Sin él, el servidor lo
          // trata como una copia anterior a la primera versión hasheada — que es
          // exactamente lo que es— y rechaza. Ver `DocSaveConflicts`.
          { body, ...(baseHash ? { baseHash } : {}) },
        );
        // Se adopta la respuesta en vez de volver a pedir el documento.
        //
        // Con autoguardado esto ocurre cada par de segundos mientras alguien
        // escribe: una petición de más cada vez, y un `doc` nuevo que reinicia
        // el índice lateral y el resto de la pantalla en mitad de una frase.
        // El PUT ya devuelve el documento entero.
        if (res.success && res.data && get().activeDoc?.id === target.id) {
          set({ doc: res.data });
        }
        await get().fetchDocIndex(); // the node may have just gained (or lost) its mark
        // El hash de lo que acaba de quedar.
        //
        // Se devuelve en vez de dejar que quien edita lo relea del estado porque
        // mientras se escribe **no** relee nada: adoptar el documento del
        // servidor encima de un borrador es justo lo que no puede pasar. Sin
        // esto, el segundo autoguardado mandaría el hash de antes del primero y
        // chocaría contra su propia escritura.
        return res.data?.tabs?.find((x) => x.key === tab)?.bodyHash;
      },

      appendToDoc: async (kind, id, tab, text) => {
        await api.post<APIResponse<DocResponse>>(
          `/api/v1/docs/${kind}/${id}/tabs/${tab}/append`,
          { body: text },
        );
        // Puede que el nodo acabe de estrenar documentación, y el navegador lo
        // marca.
        await get().fetchDocIndex();
        // Y si resulta que es el documento que se tiene delante, hay que verlo.
        const abierto = get().activeDoc;
        if (abierto && abierto.kind === kind && abierto.id === id) {
          await get().openDoc(kind, id, abierto.name);
        }
      },

      addDecisionTo: async (kind, id, d) => {
        await api.post<APIResponse<DocResponse>>(`/api/v1/docs/${kind}/${id}/decisions`, d);
        await get().fetchDocIndex();
        const abierto = get().activeDoc;
        if (abierto && abierto.kind === kind && abierto.id === id) {
          await get().openDoc(kind, id, abierto.name);
        }
      },

      addDecision: async (d) => {
        const target = get().activeDoc;
        if (!target) return;
        const res = await api.post<APIResponse<DocResponse>>(
          `/api/v1/docs/${target.kind}/${target.id}/decisions`,
          // El origen lo pone quien llama, nunca el formulario: escrita desde el
          // documento, la procedencia es «se decidió aquí».
          { ...d, origin: "doc" },
        );
        if (res.success && res.data && get().activeDoc?.id === target.id) {
          set({ doc: res.data });
        }
        await get().fetchDocIndex();
      },

      linkDecision: async (decisionId, links) => {
        await api.post(`/api/v1/docs/decisions/${decisionId}/links`, {
          taskIds: links.taskIds ?? [],
          sectionIds: links.sectionIds ?? [],
        });
        const abierto = get().activeDoc;
        if (abierto) await get().openDoc(abierto.kind, abierto.id, abierto.name);
      },

      unlinkDecision: async (decisionId, linkId) => {
        await api.delete(`/api/v1/docs/decisions/${decisionId}/links/${linkId}`);
        const abierto = get().activeDoc;
        if (abierto) await get().openDoc(abierto.kind, abierto.id, abierto.name);
      },

      searchDocSections: async (orgId, q) => {
        const res = await api.get<APIResponse<DocSectionHit[]>>(
          `/api/v1/docs/sections?orgId=${encodeURIComponent(orgId)}&q=${encodeURIComponent(q)}`,
        );
        return res.success && res.data ? res.data : [];
      },

      docVersions: async (tab) => {
        const target = get().activeDoc;
        if (!target) return [];
        const res = await api.get<APIResponse<DocVersion[]>>(
          `/api/v1/docs/${target.kind}/${target.id}/versions?tab=${tab}`,
        );
        return res.success && res.data ? res.data : [];
      },

      restoreDoc: async (versionId) => {
        const target = get().activeDoc;
        if (!target) return;
        const res = await api.post<APIResponse<DocResponse>>(
          `/api/v1/docs/${target.kind}/${target.id}/versions/${versionId}/restore`,
          {},
        );
        if (res.success && res.data && get().activeDoc?.id === target.id) {
          set({ doc: res.data });
        }
        await get().fetchDocIndex();
      },

      uploadDocAttachment: async (file) => {
        const doc = get().doc?.doc;
        if (!doc) {
          // Attachments hang off a document row, which only exists once saved.
          set({ error: "Save the overview once before attaching files" });
          return null;
        }
        const form = new FormData();
        form.append("file", file);
        try {
          const res = await api.postForm<APIResponse<DocAttachment>>(
            `/api/v1/docs/${doc.id}/attachments`,
            form,
          );
          if (!res.success || !res.data) throw new Error(res.error ?? "Upload failed");
          return { url: res.data.url, fileName: res.data.fileName };
        } catch (e) {
          set({ error: msg(e) });
          return null;
        }
      },

      bindNode: (kind, id, name, projectId) => ask({ ask: "bindChannel", kind, id, name, projectId }),
      fetchChannel: (kind, id) => ask<ReportProject | null>({ ask: "channel", kind, id }),
      createChannel: (spaceId) => ask<CreateReportProjectResult | null>({ ask: "openChannel", spaceId }),
      updateChannel: (kind, id, rules) => ask({ ask: "updateChannel", kind, id, rules }),

      channels: [],

      fetchChannels: async () => {
        const orgId = useOrgsStore.getState().currentOrgId;
        if (orgId) set({ channels: await ask<ReportProject[]>({ ask: "projects", orgId }) });
      },

      setChannelInbox: async (id, listId) => {
        await ask({ ask: "updateProject", id, patch: { listId } });
        await get().fetchChannels();
      },

      rotateChannelKey: (kind, id) => ask<string>({ ask: "rotateChannelKey", kind, id }),

      createTag: (orgId, name, color) => ask<TaskTag>({ ask: "createTag", orgId, name, color }),
      setTagColor: (id, color) => ask({ ask: "setTagColor", id, color }),
    }),
    {
      name: "cac-tasks",
      // Only the navigation position is worth persisting; data is always fetched.
      partialize: (s) => ({
        activeListId: s.activeListId,
        activeDoc: s.activeDoc,
        boardView: s.boardView,
      }),
      // Un documento guardado antes de que llevara su org no se sabe de quién
      // es, y no se pinta lo que no se sabe de quién es: se descarta.
      merge: (guardado, actual) => {
        const g = (guardado ?? {}) as Partial<TasksState>;
        return { ...actual, ...g, activeDoc: g.activeDoc?.orgId ? g.activeDoc : null };
      },
    },
  ),
);

/** De qué cuelga lo nuevo: de la carpeta, si se dio una. */
const parentOf = (spaceId: string, folderId?: string): { parent: NodeKind; parentId: string } =>
  folderId ? { parent: "folder", parentId: folderId } : { parent: "space", parentId: spaceId };

/** image-service may return a relative path; make it loadable from the webview. */
function absoluteUrl(url: string): string {
  if (/^https?:\/\//i.test(url)) return url;
  return apiUrl(url.startsWith("/") ? url : `/${url}`);
}

/** Convenience for components that need the org of the active list. */
export function useActiveSpaceOrg(): string | null {
  const tree = useTasksStore((s) => s.tree);
  const activeListId = useTasksStore((s) => s.activeListId);
  if (!activeListId) return null;
  for (const s of tree) {
    if (s.lists.some((l) => l.id === activeListId)) return s.orgId;
    for (const f of s.folders) {
      if (f.lists.some((l) => l.id === activeListId)) return s.orgId;
    }
  }
  return null;
}
