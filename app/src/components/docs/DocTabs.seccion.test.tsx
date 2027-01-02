import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

/**
 * Cambiar de pestaña no puede escribir una encima de otra.
 *
 * Con autoguardado, apagar el editor fuerza un guardado de lo que quedaba. Al
 * cambiar de sección las dos cosas ocurren a la vez, y por un render el texto
 * es el de la sección vieja mientras la activa ya es la nueva. Guardar en ese
 * instante escribe el resumen encima del runbook: se pierde el runbook entero y
 * nadie se entera hasta que va a leerlo.
 *
 * Es el fallo característico de esta clase de código y no se ve mirándolo.
 */

const saveDoc = vi.fn(async () => "hash-nuevo");

vi.mock("@/lib/api", async (original) => ({
  ...(await original<typeof import("@/lib/api")>()),
  api: { get: vi.fn(), post: vi.fn(), put: vi.fn(), patch: vi.fn(), delete: vi.fn() },
  apiUrl: (p: string) => p,
}));
vi.mock("@/components/markdown/MarkdownEditor", () => ({
  default: ({ value, onChange }: { value: string; onChange: (v: string) => void }) => (
    <textarea aria-label="editor" value={value} onChange={(e) => onChange(e.target.value)} />
  ),
}));
vi.mock("@/components/markdown/Markdown", () => ({
  default: ({ children }: { children: string }) => <div>{children}</div>,
}));
vi.mock("sonner", () => ({ toast: { error: vi.fn(), success: vi.fn() } }));
vi.mock("@/components/docs/DocHeader", () => ({ default: () => null }));
vi.mock("@/components/docs/DocHistory", () => ({ default: () => null }));
vi.mock("@/components/docs/ShareDoc", () => ({ default: () => null }));
vi.mock("@/components/docs/DocToc", () => ({ default: () => null }));
vi.mock("@/components/CopyId", () => ({ default: () => null }));
vi.mock("@/components/tasks/ViewSwitch", () => ({ default: () => null }));

const estado = {
  activeDoc: { kind: "list", id: "l1", name: "Portento", orgId: "o1" },
  doc: {
    doc: { id: "d1", orgId: "o1", stale: false },
    tabs: [
      { id: "t1", docId: "d1", key: "overview", body: "el resumen", bodyHash: "hash-resumen" },
      { id: "t2", docId: "d1", key: "runbook", body: "el runbook", bodyHash: "hash-runbook" },
    ],
    attachments: [],
  },
  loadingDoc: false,
  saveDoc,
  uploadDocAttachment: vi.fn(),
  closeDoc: vi.fn(),
  openDoc: vi.fn(async () => {}),
  board: null,
  docVersions: vi.fn(async () => []),
  restoreDoc: vi.fn(),
};

vi.mock("@/store/tasks.store", () => ({
  useTasksStore: Object.assign(
    (sel: (s: Record<string, unknown>) => unknown) => sel(estado),
    { getState: () => estado },
  ),
}));

const { toast } = await import("sonner");
const DocTabs = (await import("@/components/docs/DocTabs")).default;

afterEach(() => {
  cleanup();
  saveDoc.mockClear();
  vi.mocked(toast.error).mockClear();
});

describe("cambiar de sección con algo escrito", () => {
  it("lo pendiente se guarda en la sección en la que se escribió", async () => {
    render(<DocTabs onView={() => {}} />);

    // Editar el resumen y escribir sin esperar a que el temporizador dispare.
    fireEvent.click(screen.getByText("Edit"));
    fireEvent.change(screen.getByLabelText("editor"), {
      target: { value: "el resumen, corregido" },
    });

    // Y saltar a otra pestaña de inmediato, que es lo que hace cualquiera.
    fireEvent.click(screen.getByText("Runbook"));

    await waitFor(() => expect(saveDoc).toHaveBeenCalled());
    // Con el texto, la sección **y el hash** de donde se escribió. Los tres se
    // fijan a la vez y por la misma razón: mandar el hash del runbook con el
    // texto del resumen haría que el servidor lo rechazara o, peor, lo aceptara.
    expect(saveDoc).toHaveBeenCalledWith("el resumen, corregido", "overview", "hash-resumen", expect.objectContaining({ id: expect.any(String) }));
    // Y desde luego no en la que se acaba de abrir.
    expect(saveDoc).not.toHaveBeenCalledWith(expect.anything(), "runbook", expect.anything(), expect.anything());

    // Y el hash que vuelve es del resumen: lo que se escriba ahora en el
    // runbook no puede llevarlo, o chocaría consigo mismo.
    saveDoc.mockClear();
    fireEvent.click(screen.getByText("Edit"));
    fireEvent.change(screen.getByLabelText("editor"), { target: { value: "el runbook, corregido" } });
    cleanup();
    await waitFor(() => expect(saveDoc).toHaveBeenCalled());
    expect(saveDoc).toHaveBeenCalledWith("el runbook, corregido", "runbook", "hash-runbook", expect.anything());
  });

  // Roturas que atrapa: lo tecleado mientras viajaba un guardado se pierde al
  // cambiar de sección, o sale con la versión de antes de ese guardado y choca.
  it("lo escrito con un guardado en el aire sale detrás, sobre la versión que dejó", async () => {
    cleanup();
    saveDoc.mockClear();
    let land: (hash: string) => void = () => {};
    saveDoc.mockImplementationOnce(() => new Promise<string>((resolve) => (land = resolve)));
    render(<DocTabs onView={() => {}} />);
    fireEvent.click(screen.getByText("Edit"));
    fireEvent.change(screen.getByLabelText("editor"), { target: { value: "uno" } });
    await waitFor(() => expect(saveDoc).toHaveBeenCalledTimes(1), { timeout: 3000 });
    fireEvent.change(screen.getByLabelText("editor"), { target: { value: "uno y dos" } });
    fireEvent.click(screen.getByText("Runbook"));
    land("hash-uno");
    await waitFor(() => expect(saveDoc).toHaveBeenCalledTimes(2));
    expect(saveDoc).toHaveBeenLastCalledWith("uno y dos", "overview", "hash-uno", expect.anything());
  });

  it("«Done» no cierra el editor encima de lo que no entró", async () => {
    saveDoc.mockRejectedValueOnce(new Error("network-error"));
    render(<DocTabs onView={() => {}} />);
    fireEvent.click(screen.getByText("Edit"));
    fireEvent.change(screen.getByLabelText("editor"), { target: { value: "sin red" } });
    await act(async () => fireEvent.click(screen.getByText("Done")));
    expect((screen.getByLabelText("editor") as HTMLTextAreaElement).value).toBe("sin red");
    await act(async () => fireEvent.click(screen.getByText("Done")));
    expect(screen.queryByLabelText("editor")).toBeNull();
  });

  // Rotura que atrapa: el choque de la sección que se dejó se pinta en la que
  // se acaba de abrir, que deja de guardarse; o no lo dice nadie.
  it("si lo último de la sección que se deja no entra, se dice, y la nueva se guarda", async () => {
    saveDoc.mockRejectedValueOnce(Object.assign(new Error("clash"), { code: "doc-conflict" }));
    render(<DocTabs onView={() => {}} />);
    fireEvent.click(screen.getByText("Edit"));
    fireEvent.change(screen.getByLabelText("editor"), { target: { value: "a medias" } });
    await act(async () => fireEvent.click(screen.getByText("Runbook")));
    expect(toast.error).toHaveBeenCalledTimes(1);
    expect(screen.queryByText(/someone else got there first/i)).toBeNull();
    fireEvent.click(screen.getByText("Edit"));
    expect(screen.queryByText(/someone else got there first/i)).toBeNull();
    fireEvent.change(screen.getByLabelText("editor"), { target: { value: "sigo aquí" } });
    await waitFor(() => expect(saveDoc).toHaveBeenLastCalledWith("sigo aquí", "runbook", "hash-runbook", expect.anything()), { timeout: 3000 });
  });

  // Roturas que atrapa: a quien sólo lee se le queda el editor abierto sin
  // decirle por qué, o descartar vuelve a mandar lo que se descarta.
  it("si el servidor no deja guardar, dice por qué y se puede descartar", async () => {
    saveDoc.mockRejectedValueOnce(Object.assign(new Error("You can only read this"), { code: "not-yours" }));
    render(<DocTabs onView={() => {}} />);
    fireEvent.click(screen.getByText("Edit"));
    fireEvent.change(screen.getByLabelText("editor"), { target: { value: "lo mío" } });
    await act(async () => fireEvent.click(screen.getByText("Done")));
    expect((screen.getByLabelText("editor") as HTMLTextAreaElement).value).toBe("lo mío");
    expect(screen.getByText("You can only read this")).toBeTruthy();
    await act(async () => fireEvent.click(screen.getByText("Discard mine and reload")));
    expect(screen.queryByLabelText("editor")).toBeNull();
    expect(saveDoc).toHaveBeenCalledTimes(1);
    expect(estado.openDoc).toHaveBeenCalledWith("list", "l1", "Portento");
  });
});
