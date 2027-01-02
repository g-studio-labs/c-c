import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * Publicar y registrar son un solo gesto.
 *
 * Si fueran dos peticiones, la segunda puede fallar: quedaría un comentario que
 * dice haber decidido algo y ningún registro de qué. Y el reintento tendría que
 * saber que la primera ya salió, o dejaría dos comentarios. Va todo junto. Que
 * el origen sea esa tarea lo pone el core, y allí se prueba.
 */

const ask = vi.fn(async (_question: Record<string, unknown>) => null);
vi.mock("@/lib/core/tasks", () => ({ ask: (question: Record<string, unknown>) => ask(question), failureOf: () => null }));

vi.mock("@/lib/api", () => ({
  api: {
    get: vi.fn(async () => ({ success: true, data: {} })),
    post: vi.fn(),
    put: vi.fn(async () => ({ success: true, data: {} })),
    patch: vi.fn(async () => ({ success: true, data: {} })),
    delete: vi.fn(async () => ({ success: true, data: {} })),
  },
  apiUrl: (p: string) => p,
}));
vi.mock("@/store/auth.store", () => ({
  useAuthStore: { getState: () => ({ session: { id: "yo" } }), subscribe: vi.fn() },
}));
vi.mock("@/store/orgs.store", () => ({
  useOrgsStore: { getState: () => ({ currentOrgId: "o1" }), subscribe: vi.fn() },
}));
vi.mock("@/store/mywork.store", () => ({
  useMyWorkStore: { getState: () => ({ refresh: vi.fn() }), subscribe: vi.fn() },
}));

const { useTasksStore } = await import("@/store/tasks.store");

beforeEach(() => ask.mockClear());

describe("/decision en una tarjeta", () => {
  it("el comentario y la entrada salen en la misma petición", async () => {
    await useTasksStore
      .getState()
      .addComment("t1", "lo hablamos y va así", undefined, {
        title: "Postgres, no Mongo",
        body: "las consultas son relacionales",
        tag: "arquitectura",
      });

    // Y ninguna segunda llamada al registro: si la hubiera, podría fallar sola.
    expect(ask.mock.calls).toEqual([
      [expect.objectContaining({ ask: "addComment", taskId: "t1", decision: expect.objectContaining({ title: "Postgres, no Mongo" }) })],
    ]);
  });

  it("un comentario normal no lleva decisión encima", async () => {
    await useTasksStore.getState().addComment("t1", "sólo un comentario");
    expect(ask.mock.calls[0][0].decision).toBeUndefined();
  });
});
