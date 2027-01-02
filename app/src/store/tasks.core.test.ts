import { beforeEach, describe, expect, it, vi } from "vitest";

import { answers, asked, say } from "@/test-core";
import { answerTasks } from "@/test-tasks";

/**
 * Las tareas en la web: el store es un espejo del core en Rust.
 *
 * Las reglas —qué se recarga con un evento, deshacer un movimiento que no se
 * acepta, qué respuesta llega tarde— se prueban en `core/tests/task_asks.rs`.
 * Aquí se guarda el espejo: que lo que cuenta el core acabe en pantalla, que lo
 * que se acaba de elegir no lo pise un estado de antes, y que un rechazo llegue
 * con la frase de siempre.
 */

const { startCoreSession } = await import("@/lib/core-session");
const { useTasksStore } = await import("@/store/tasks.store");
const { useConnectionStore, selectDegraded } = await import("@/store/connection.store");
const { useAuthStore } = await import("@/store/auth.store");
const { useOrgsStore } = await import("@/store/orgs.store");
const { useReportsStore } = await import("@/store/reports.store");

const questions = () => asked.filter(([method]) => method === "askTasks").map(([, question]) => question as Record<string, unknown>);
const openList = (listId: string | null, tasks: string[] = []) =>
  ({ listId, board: listId && { list: { id: listId, name: listId }, statuses: [], tasks: tasks.map((id) => ({ id })) }, loading: false }) as never;
const task = (id: string | null, more = {}) =>
  ({ taskId: id, detail: id && { task: { id, listId: "l-of-the-task", orgId: "o1" } }, statuses: [], tags: [], team: [], agents: [], loading: false, crash: "No", ...more }) as never;
const tree = (orgId: string | null, more = {}) => ({ spaces: [], orgId, loading: false, docMarks: {}, decided: {}, ...more }) as never;
const refused = (code: string, status: number, message = "From the server") => () => Promise.reject({ code, status, message });
const now = () => useTasksStore.getState();

await startCoreSession();

beforeEach(() => {
  for (const key of Object.keys(answers)) delete answers[key];
  answers.openList = openList(null);
  answers.task = task(null);
  say({ kind: "tree", state: tree("o1") });
  useTasksStore.setState({ activeListId: null, board: null, openTaskId: null, detail: null, error: null });
  useConnectionStore.setState({ failures: 0 });
  asked.length = 0;
});

describe("lo que cuenta el core", () => {
  it("se pinta: el árbol con la sala general, el tablero y la tarea", () => {
    useTasksStore.setState({ activeListId: "l1", openTaskId: "t1" });
    say({ kind: "tree", state: tree("o1", { general: { id: "sp0" }, spaces: [{ id: "sp1" }] }) });
    say({ kind: "openList", state: openList("l1", ["a"]) });
    say({ kind: "task", state: task("t1", { tags: [{ id: "g1" }] }) });
    expect(now().tree.map((space) => space.id)).toEqual(["sp0", "sp1"]);
    expect(now().board?.tasks.map((card) => card.id)).toEqual(["a"]);
    expect(now().detail?.task.id).toBe("t1");
    expect(now().tags).toHaveLength(1);
  });

  it("una tarea que otro borró se cierra, y una lista que ya no está se suelta", () => {
    useTasksStore.setState({ activeListId: "l1", openTaskId: "t1" });
    say({ kind: "openList", state: openList(null) });
    say({ kind: "task", state: task(null) });
    expect(now().activeListId).toBeNull();
    expect(now().openTaskId).toBeNull();
  });

  it("abrir un documento suelta la tarea abierta, y un cambio de ella no la trae de vuelta", async () => {
    answerTasks({ t1: { task: { id: "t1", listId: "l1", orgId: "o1" } } });
    await now().openTask("t1");
    expect(now().openTaskId).toBe("t1");
    await now().openDoc("list", "l1", "Docs");
    say({ kind: "task", state: (answers.task as () => never)() });
    expect(now().openTaskId).toBeNull();
    expect(now().activeDoc?.id).toBe("l1");
  });

  it("al salir la persona se va el tablero, pero no en qué lista estaba", () => {
    useTasksStore.setState({ activeListId: "l1", board: { list: { id: "l1" } } as never });
    say({ kind: "tree", state: tree(null) });
    say({ kind: "openList", state: openList(null) });
    expect(now().board).toBeNull();
    expect(now().activeListId).toBe("l1");
  });
});

describe("lo que se acaba de elegir", () => {
  it("no lo pisa un estado de la tarea de antes", async () => {
    let arrive = () => {};
    answers.askTasks = (question: { ask: string }) =>
      question.ask === "openTask" ? new Promise<void>((resolve) => (arrive = resolve)) : null;
    const opening = now().openTask("t2");
    say({ kind: "task", state: task("t1") });
    say({ kind: "task", state: task(null) });
    expect(now().openTaskId).toBe("t2");
    expect(now().detail).toBeNull();
    await vi.waitFor(() => expect(questions()).toHaveLength(1));
    answers.task = task("t2");
    arrive();
    await opening;
    // Quien espera a abrirla ya la tiene: un enlace lee de aquí su organización.
    expect(now().detail?.task.id).toBe("t2");
  });

  it("la lista se le dice al core antes de pedir su tablero, aunque tarde", async () => {
    const finished: unknown[] = [];
    answers.askTasks = async (question: { ask: string }) => {
      await new Promise((resolve) => setTimeout(resolve, question.ask === "selectList" ? 20 : 0));
      finished.push(question.ask);
    };
    answers.openList = openList("l1", ["a"]);
    await now().selectList("l1");
    expect(finished).toEqual(["selectList", "refreshBoard"]);
    await vi.waitFor(() => expect(now().board?.tasks).toHaveLength(1));
  });

  it("no la pisa un tablero de la lista de antes", async () => {
    let arrive = () => {};
    answers.askTasks = (question: { ask: string }) =>
      question.ask === "selectList" ? new Promise<void>((resolve) => (arrive = resolve)) : null;
    useTasksStore.setState({ activeListId: "l1" });
    now().focusList("l2");
    say({ kind: "openList", state: openList("l1", ["old"]) });
    say({ kind: "openList", state: openList(null) });
    expect(now().activeListId).toBe("l2");
    expect(now().board).toBeNull();
    await vi.waitFor(() => expect(questions()).toHaveLength(1));
    answers.openList = openList("l2", ["new"]);
    arrive();
    await vi.waitFor(() => expect(now().board?.tasks.map((card) => card.id)).toEqual(["new"]));
  });

  it("quien entra retoma la lista en la que estaba", async () => {
    useTasksStore.setState({ activeListId: "l1" });
    answers.openList = openList("l1");
    useAuthStore.setState({ session: { id: "someone-new" } as never });
    await vi.waitFor(() => expect(questions()).toEqual([{ ask: "selectList", listId: "l1" }]));
  });

  it("dejar de mirar listas también se le dice", async () => {
    now().focusSpace();
    await vi.waitFor(() => expect(questions()).toEqual([{ ask: "selectList", listId: null }]));
  });
});

describe("lo que se pide", () => {
  it("el vencimiento va como un día, y quitarlo es quitarlo", async () => {
    await now().updateTask("t1", { dueAt: "2026-12-24T00:00:00.000Z", title: "T" });
    await now().updateTask("t1", { clearDueAt: true });
    await now().createTaskIn({ listId: "l1", title: "T", dueAt: "2026-12-24T00:00:00.000Z" });
    expect(questions().map((question) => question.patch ?? question.task)).toEqual([
      { title: "T", due: { set: { day: "2026-12-24" } } },
      { due: "clear" },
      { title: "T", dueDay: "2026-12-24" },
    ]);
  });

  /**
   * Quién lo lee. Sin decirlo, el servidor se lo enseña al cliente: perder un
   * «interna» por el camino le da una nota del equipo, e inventar un valor
   * contradice al servidor. Lo que pasa después del puente se prueba en
   * `core/tests/task_asks.rs`.
   */
  it.each(["internal", "public", undefined] as const)("quién lo lee llega como se eligió: %s", async (visibility) => {
    useTasksStore.setState({ activeListId: "l1" });
    await now().addComment("t1", "Hola", visibility);
    await now().createTask("T", "c1", visibility, "Cuerpo");
    await now().createTaskIn({ listId: "l2", title: "T", visibility });
    await now().updateTask("t1", { visibility });
    const chosen = visibility ? { visibility } : {};
    // Como cruza el puente: lo que no se dijo no viaja.
    expect(JSON.parse(JSON.stringify(questions()))).toEqual([
      { ask: "addComment", taskId: "t1", body: "Hola", ...chosen },
      { ask: "createTask", listId: "l1", task: { title: "T", statusId: "c1", description: "Cuerpo", ...chosen } },
      { ask: "createTask", listId: "l2", task: { title: "T", ...chosen } },
      { ask: "updateTask", taskId: "t1", patch: { ...chosen } },
    ]);
  });

  it("una tarjeta se suelta entre sus vecinas, y sin ellas no se inventan", async () => {
    await now().moveTask("t1", "c1", "", "t2");
    await now().moveTask("t1", "c1", "t3", "");
    await now().moveTask("t1", "c1", "", "");
    const plan = { taskId: "t1", statusId: "c1", afterId: null, beforeId: null };
    expect(questions().map((question) => question.plan)).toEqual([{ ...plan, beforeId: "t2" }, { ...plan, afterId: "t3" }, plan]);
  });

  it("un nodo del árbol se suelta donde se dijo", async () => {
    const node = (id: string, kind: "folder" | "list") => ({ id, kind, parentId: null });
    await now().dropNode(node("l1", "list"), node("f1", "folder"), "inside");
    await now().dropNode(node("f2", "folder"), node("f1", "folder"), "before");
    expect(questions()).toEqual([
      { ask: "dropNode", kind: "list", id: "l1", targetKind: "folder", targetId: "f1", at: "inside" },
      { ask: "dropNode", kind: "folder", id: "f2", targetKind: "folder", targetId: "f1", at: "before" },
    ]);
  });

  it("atar un canal lleva el nombre del nodo; mover la bandeja, sólo la lista; y pausar, sólo la bandera", async () => {
    await now().bindNode("list", "l1", "Sprint", "p1");
    await now().bindNode("space", "sp1", "Espacio", "");
    await now().setChannelInbox("p1", "l9");
    useOrgsStore.setState({ currentOrgId: null });
    await useReportsStore.getState().setProjectActive("p1", false);
    expect(questions()).toEqual([
      { ask: "bindChannel", kind: "list", id: "l1", name: "Sprint", projectId: "p1" },
      { ask: "bindChannel", kind: "space", id: "sp1", name: "Espacio", projectId: "" },
      { ask: "updateProject", id: "p1", patch: { listId: "l9" } },
      { ask: "updateProject", id: "p1", patch: { isActive: false } },
    ]);
  });

  it("una subtarea nace en la lista de su tarea, sin ninguna activa", async () => {
    useTasksStore.setState({ openTaskId: "t1", detail: { task: { id: "t1", listId: "l-of-the-task" } } as never });
    await now().createSubtask("t1", "Sub");
    expect(questions()[0]).toMatchObject({ ask: "createTask", listId: "l-of-the-task", task: { parentId: "t1" } });
  });

  it("la lista recién creada se abre, dentro de la carpeta si se dijo", async () => {
    answers.askTasks = (question: { ask: string }) => (question.ask === "createNode" ? "l9" : null);
    answers.openList = openList("l9");
    await now().createList("sp1", "Nueva", "f1");
    expect(questions()[0]).toMatchObject({ parent: "folder", parentId: "f1", kind: "list" });
    expect(now().activeListId).toBe("l9");
  });

  it("sin organización no se pide el árbol", async () => {
    useOrgsStore.setState({ currentOrgId: null });
    await now().fetchTree();
    expect(questions()).toEqual([]);
  });
});

describe("un rechazo", () => {
  it("dice su frase del catálogo y conserva el código", async () => {
    answers.askTasks = refused("viewer-read-only", 403);
    const error = await now().renameSpace("sp1", "X").catch((e) => e);
    expect(error.code).toBe("viewer-read-only");
    expect(error.message).not.toBe("From the server");
    expect(error.message).not.toBe("viewer-read-only");
  });

  it("con un código que no se conoce, la frase del servidor", async () => {
    answers.askTasks = refused("widget-exploded", 422);
    await expect(now().renameSpace("sp1", "X")).rejects.toThrow("From the server");
  });

  it("sin conexión dice lo de siempre, y a la segunda se ve en la barra", async () => {
    answers.askTasks = refused("network-error", 0);
    await expect(now().deleteTask("t1")).rejects.toThrow("network-error");
    expect(selectDegraded(useConnectionStore.getState())).toBe(false);
    await now().refreshBoard();
    expect(selectDegraded(useConnectionStore.getState())).toBe(true);
    answers.askTasks = null;
    await now().refreshBoard();
    expect(selectDegraded(useConnectionStore.getState())).toBe(false);
  });

  it("una tarea que no abre dice por qué", async () => {
    answers.askTasks = refused("not-found", 404, "list not found");
    answers.task = task("t1", { detail: null, crash: "Done", failure: { code: "widget-exploded", status: 404, message: "list not found" } });
    await now().openTask("t1");
    expect(now().detailError).toBe("list not found");
    expect(now().detailFiled).toBe("Done");
    expect(now().loadingDetail).toBe(false);
  });
});
