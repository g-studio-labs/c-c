import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, waitFor } from "@testing-library/react";

/**
 * Lo que «Mi trabajo» pide desde el calendario
 * (command-and-control-337).
 *
 * El calendario se sustituye por un doble que guarda lo que recibe: lo que se
 * prueba aquí es la costura, qué se le pide al core al quitar o poner una
 * fecha. Que quitarla sea `clearDueAt` (#95), que se vea al instante y que
 * vuelva si el servidor no la acepta lo prueba él (`core/tests/mywork.rs`).
 */
const { ask, calendar, row, served } = vi.hoisted(() => ({
  ask: vi.fn(),
  // Lo que contesta «mi trabajo» al cargar: la página pide la lista al montar.
  served: { tasks: [] as unknown[] },
  calendar: { props: null as null | Record<string, unknown> },
  row: { props: null as null | Record<string, unknown> },
}));

vi.mock("@/lib/api", () => ({
  api: {
    get: vi.fn((url: string) =>
      Promise.resolve({ success: true, data: url.startsWith("/api/v1/tasks/?") ? served.tasks : [] }),
    ),
    post: vi.fn(),
    delete: vi.fn(),
    patch: vi.fn(),
  },
}));
vi.mock("@/lib/core/tasks", async (original) => ({ ...(await original<object>()), ask }));
vi.mock("@/components/tasks/NewTaskRow", () => ({
  default: (props: Record<string, unknown>) => {
    row.props = props;
    return null;
  },
}));
vi.mock("@/components/ItemCalendar", () => ({
  default: (props: Record<string, unknown>) => {
    calendar.props = props;
    return null;
  },
}));

const { MemoryRouter } = await import("react-router-dom");
const { default: MyWork } = await import("@/pages/MyWork");
const { useTasksStore } = await import("@/store/tasks.store");
const { useMyWorkStore } = await import("@/store/mywork.store");
const { useOrgsStore } = await import("@/store/orgs.store");

const task = {
  id: "t1", seq: 7, title: "Algo", priority: "none", status: "open", statusName: "Open", statusKind: "open",
  listId: "l", listName: "L", spaceId: "s", spaceName: "S", updatedAt: "2026-11-01T00:00:00Z",
  subtasksDone: 0, subtasksTotal: 0, dueAt: "2026-11-12T00:00:00.000Z",
};

beforeEach(() => {
  ask.mockResolvedValue(null);
  useTasksStore.setState({ tree: [] } as never);
  useOrgsStore.setState({ currentOrgId: "org-1" } as never);
  served.tasks = [task];
  useMyWorkStore.setState({ tasks: [task] as never, scope: null, loading: false, error: null, vista: "calendar" });
});
afterEach(() => {
  cleanup();
  ask.mockReset();
  calendar.props = null;
  row.props = null;
});

const mount = async () => {
  render(
    <MemoryRouter>
      <MyWork />
    </MemoryRouter>,
  );
  await waitFor(() => expect(calendar.props).not.toBeNull());
  await waitFor(() => expect(useMyWorkStore.getState().loading).toBe(false));
  return calendar.props as {
    onUnschedule: (id: string) => void;
    onSchedule: (id: string, iso: string) => void;
    onCreateForDay: (iso: string) => void;
    undated: unknown[];
  };
};

describe("el calendario de «Mi trabajo»", () => {
  it("quitar la fecha y ponerla piden ese cambio de día", async () => {
    const props = await mount();
    props.onUnschedule("t1");
    props.onSchedule("t1", "2026-11-20");
    expect(ask.mock.calls.map(([question]) => question).filter((question) => question.ask === "setDueDay")).toEqual([
      { ask: "setDueDay", taskId: "t1", day: null },
      { ask: "setDueDay", taskId: "t1", day: "2026-11-20" },
    ]);
  });

  it("le da el carril: lo que no tiene fecha va en `undated`", async () => {
    // En el store y en lo que contesta el servidor: la pantalla no vuelve a
    // pedir la lista si ya la pidió con la misma pregunta.
    served.tasks = [task, { ...task, id: "t2", dueAt: null }];
    useMyWorkStore.setState({ tasks: served.tasks as never });
    await mount();
    await waitFor(() => expect((calendar.props as { undated: unknown[] }).undated).toHaveLength(1));
  });

  it("«+ Nueva tarea para este día» abre la fila con ese día", async () => {
    const props = await mount();
    expect(row.props).toBeNull();
    act(() => props.onCreateForDay("2026-11-20"));
    await waitFor(() => expect(row.props?.initialDueAt).toBe("2026-11-20"));
  });
});
