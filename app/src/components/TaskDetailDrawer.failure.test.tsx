import i18next from "i18next";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";

/**
 * Un fallo tiene que decir qué pasó y dejar rastro.
 *
 * Lo que había: «Could not load this task.» y un botón de cerrar. Ni el motivo,
 * ni el id, ni una tarjeta en ninguna parte — así estuvo una semana un reporte
 * de cliente que no aterrizaba en ningún tablero, y sólo se supo cuando una
 * notificación apuntó a él.
 */

const { estado } = vi.hoisted(() => ({
  estado: {
    current: {
      openTaskId: "item-99",
      detail: null as unknown,
      loadingDetail: false,
      detailError: null as string | null,
      detailFiled: "No",
      closeTask: () => {},
    },
  },
}));

vi.mock("@/store/tasks.store", () => ({
  useTasksStore: (sel: (s: Record<string, unknown>) => unknown) =>
    sel(estado.current as unknown as Record<string, unknown>),
}));
// El cuerpo del drawer no se monta en estos casos; sus dependencias sí pesan.
vi.mock("@/components/markdown/MarkdownEditor", () => ({ default: () => null }));
vi.mock("@/components/markdown/Markdown", () => ({ default: () => null }));
vi.mock("@/components/UserPicker", () => ({ default: () => null }));
vi.mock("@/components/ConfirmDialog", () => ({ useConfirm: () => async () => true }));
vi.mock("@/components/PromptDialog", () => ({ usePrompt: () => async () => "" }));

const { default: TaskDetailDrawer } = await import("@/components/TaskDetailDrawer");

beforeEach(() => {
  estado.current = {
    openTaskId: "item-99",
    detail: null,
    loadingDetail: false,
    detailError: null,
    detailFiled: "No",
    closeTask: () => {},
  };
});
afterEach(cleanup);

describe("cuando una tarjeta no abre", () => {
  it("enseña el motivo del servidor, no un texto muerto", async () => {
    estado.current.detailError = "list not found";
    render(<TaskDetailDrawer />);
    // El motivo es lo único con lo que se puede buscar el fallo.
    expect(await screen.findByText("list not found")).toBeTruthy();
    expect(screen.queryByText("Could not load this task.")).toBeNull();
  });

  // La tarjeta la levanta el core, una por motivo (`core/src/file_crash.rs`).
  // Aquí se dice cómo fue: un fallo que no se pudo anotar no se da por anotado.
  it.each([
    ["Filing", "common:crash.filing"],
    ["Done", "common:crash.filed"],
    ["Failed", "common:crash.failed"],
  ] as const)("dice si quedó anotado: %s", (filed, phrase) => {
    estado.current.detailError = "list not found";
    estado.current.detailFiled = filed;
    render(<TaskDetailDrawer />);
    expect(screen.getByText(i18next.t(phrase))).toBeTruthy();
  });
});
