import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";

import { answerLibrary, asksOf, refusal } from "@/test-library";

/**
 * Una página abierta: el mismo autoguardado que la portada, con las mismas dos
 * trampas, y lo que la hace página —de dónde cuelga y qué tiene dentro—.
 *
 * - El hash avanza con cada guardado. Si no, el segundo autoguardado choca con
 *   el primero y desde ahí no se guarda nada (ver `DocTabs.hash.test.tsx`).
 * - Un guardado que choca para el autoguardado y lo dice. Seguir mandando
 *   pisaría lo que escribió otro —una persona, o un agente por MCP—.
 */

vi.mock("@/components/markdown/MarkdownEditor", () => ({
  default: ({ value, onChange }: { value: string; onChange: (v: string) => void }) => (
    <textarea aria-label="editor" value={value} onChange={(e) => onChange(e.target.value)} />
  ),
}));
vi.mock("@/components/markdown/Markdown", () => ({
  default: ({ children }: { children: string }) => <div data-section-id="s9">{children}</div>,
}));
vi.mock("sonner", () => ({ toast: { error: vi.fn(), success: vi.fn() } }));
vi.mock("@/components/docs/DocToc", () => ({ default: () => null }));
vi.mock("@/store/tasks.store", () => ({
  useTasksStore: (sel: (s: Record<string, unknown>) => unknown) => sel({ uploadDocAttachment: vi.fn() }),
}));

const { toast } = await import("sonner");
const { default: DocPageView } = await import("@/components/docs/DocPageView");
const { useDocPages } = await import("@/store/doc-pages.store");
const { ConfirmProvider } = await import("@/components/ConfirmDialog");
const { core } = await import("@/lib/core/bridge");

const pagina = (body: string, bodyHash: string) => ({
  id: "p2",
  docId: "d1",
  orgId: "o1",
  title: "Nereus",
  rank: "0.5",
  body,
  bodyHash,
  updatedBy: "u1",
  createdAt: "",
  updatedAt: "",
});

beforeEach(() => {
  vi.useFakeTimers();
  answerLibrary();
  vi.mocked(toast.error).mockClear();
  useDocPages.setState({
    owner: { kind: "list", id: "l1" },
    activePageId: "p2",
    loadingPage: false,
    tree: [],
    view: {
      page: pagina("lo que había", "hash-0"),
      breadcrumb: [{ id: "p1", title: "Apps" }],
      children: [{ id: "p3", title: "Despliegue", rank: "0.5", hasBody: true, updatedAt: "" }],
      orgId: "o1",
    },
  });
});
afterEach(() => {
  vi.useRealTimers();
  cleanup();
});

const montar = () =>
  render(
    <ConfirmProvider>
      <DocPageView kind="list" ownerId="l1" nodeName="Proteus" />
    </ConfirmProvider>,
  );

const escribir = async (texto: string) => {
  fireEvent.change(screen.getByLabelText("editor"), { target: { value: texto } });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
};

describe("una página abierta", () => {
  it("el segundo guardado va con el hash que devolvió el primero", async () => {
    let n = 0;
    answerLibrary(() => ({ value: `hash-${++n}` }));
    montar();
    fireEvent.click(screen.getByText("Edit"));
    await escribir("uno");
    await escribir("uno y dos");
    const at = { owner: { kind: "list", id: "l1" }, pageId: "p2", title: null };
    expect(asksOf("savePage")).toEqual([
      { ...at, body: "uno", baseHash: "hash-0" },
      { ...at, body: "uno y dos", baseHash: "hash-1" },
    ]);
  });

  it("si alguien guardó antes, lo dice y deja de guardar", async () => {
    answerLibrary(() => ({ error: refusal("doc-page-conflict"), reached: 409 }));
    montar();
    fireEvent.click(screen.getByText("Edit"));
    await escribir("lo mío");
    expect(screen.getByText(/someone else got there first/i)).toBeTruthy();
    await escribir("lo mío y más");
    expect(asksOf("savePage")).toHaveLength(1);
    // El borrador se queda: lo escrito no se pierde por chocar.
    expect((screen.getByLabelText("editor") as HTMLTextAreaElement).value).toBe("lo mío y más");
  });

  // Rotura que atrapa: irse a otro documento con la frase a medias la manda al
  // que se acaba de abrir, o no la manda.
  it("lo escrito y sin guardar va a su página, también al irse a otra o salir", async () => {
    const screenOf = (ownerId: string) => (
      <ConfirmProvider>
        <DocPageView kind="list" ownerId={ownerId} nodeName="Proteus" />
      </ConfirmProvider>
    );
    const { rerender, unmount } = render(screenOf("l1"));
    fireEvent.click(screen.getByText("Edit"));
    fireEvent.change(screen.getByLabelText("editor"), { target: { value: "a medias" } });
    const view = { page: { ...pagina("otra", "hash-9"), id: "p9" }, breadcrumb: [], children: [], orgId: "o1" };
    await act(async () => {
      useDocPages.setState({ owner: { kind: "list", id: "l2" }, activePageId: "p9", view });
      rerender(screenOf("l2"));
    });
    const sent = { title: null, owner: { kind: "list", id: "l1" }, pageId: "p2", body: "a medias", baseHash: "hash-0" };
    expect(asksOf("savePage")).toEqual([sent]);

    fireEvent.click(screen.getByText("Edit"));
    fireEvent.change(screen.getByLabelText("editor"), { target: { value: "también" } });
    await act(async () => unmount());
    expect(asksOf("savePage")[1]).toMatchObject({ owner: { id: "l2" }, pageId: "p9", body: "también", baseHash: "hash-9" });
  });

  // Rotura que atrapa: el choque de la página que se dejó se pinta en la que
  // se acaba de abrir, que deja de guardarse; o no lo dice nadie.
  it("si lo último de la página que se deja no entra, se dice, y la nueva se guarda", async () => {
    answerLibrary((asked) => (asked.ask === "savePage" && asked.pageId === "p2" ? { error: refusal("doc-page-conflict"), reached: 409 } : { value: "hash-10" }));
    montar();
    fireEvent.click(screen.getByText("Edit"));
    fireEvent.change(screen.getByLabelText("editor"), { target: { value: "a medias" } });
    await act(async () => {
      useDocPages.setState({ activePageId: "p9", view: { page: { ...pagina("otra", "hash-9"), id: "p9" }, breadcrumb: [], children: [], orgId: "o1" } });
    });
    expect(toast.error).toHaveBeenCalledTimes(1);
    expect(screen.queryByText(/someone else got there first/i)).toBeNull();
    fireEvent.click(screen.getByText("Edit"));
    await escribir("sigo aquí");
    expect(asksOf("savePage")[1]).toMatchObject({ pageId: "p9", body: "sigo aquí", baseHash: "hash-9" });
  });

  // Rotura que atrapa: «Done» cierra el editor encima de lo que no entró.
  it("sin red, «Done» no cierra el editor; con ella, sí", async () => {
    answerLibrary(() => ({ error: refusal("network-error", 0), reached: 0 }));
    montar();
    fireEvent.click(screen.getByText("Edit"));
    fireEvent.change(screen.getByLabelText("editor"), { target: { value: "lo mío" } });
    await act(async () => fireEvent.click(screen.getByText("Done")));
    expect((screen.getByLabelText("editor") as HTMLTextAreaElement).value).toBe("lo mío");
    answerLibrary(() => ({ value: "hash-1" }));
    await act(async () => fireEvent.click(screen.getByText("Done")));
    expect(screen.queryByLabelText("editor")).toBeNull();
  });

  it("si «Done» choca, el borrador y el aviso se quedan", async () => {
    answerLibrary(() => ({ error: refusal("doc-page-conflict"), reached: 409 }));
    montar();
    fireEvent.click(screen.getByText("Edit"));
    fireEvent.change(screen.getByLabelText("editor"), { target: { value: "lo mío" } });
    await act(async () => fireEvent.click(screen.getByText("Done")));
    expect((screen.getByLabelText("editor") as HTMLTextAreaElement).value).toBe("lo mío");
    expect(screen.getByText(/someone else got there first/i)).toBeTruthy();
  });

  // Roturas que atrapa: a quien sólo lee se le queda el editor abierto sin
  // decirle por qué; el motivo sigue puesto cuando ya entró; o descartar vuelve
  // a mandar lo que se descarta.
  it("si el servidor no deja guardar, dice por qué y se puede descartar", async () => {
    answerLibrary(({ ask }) => (ask === "savePage" ? { error: { ...refusal("not-yours", 403), message: "You can only read this" }, reached: 403 } : {}));
    montar();
    fireEvent.click(screen.getByText("Edit"));
    fireEvent.change(screen.getByLabelText("editor"), { target: { value: "lo mío" } });
    await act(async () => fireEvent.click(screen.getByText("Done")));
    expect((screen.getByLabelText("editor") as HTMLTextAreaElement).value).toBe("lo mío");
    expect(screen.getByText("You can only read this")).toBeTruthy();

    answerLibrary(() => ({ value: "hash-1" }));
    await escribir("lo mío, ya con permiso");
    expect(screen.queryByText("You can only read this")).toBeNull();

    answerLibrary(({ ask }) => (ask === "savePage" ? { error: { ...refusal("not-yours", 403), message: "You can only read this" }, reached: 403 } : {}));
    await escribir("otra vez no");
    await act(async () => fireEvent.click(screen.getByText("Discard mine and reload")));
    expect(screen.queryByLabelText("editor")).toBeNull();
    expect(asksOf("savePage")).toHaveLength(1);
    expect(asksOf("openPage")).toEqual([{ owner: { kind: "list", id: "l1" }, pageId: "p2" }]);
  });

  // Rotura que atrapa: cambiar el origen antes de soltar el borrador manda a la
  // página nueva lo tecleado en la vieja mientras viajaba un guardado.
  it("lo escrito con un guardado en el aire va a su página aunque se abra otra", async () => {
    let land: () => void = () => {};
    answerLibrary(() => ({ value: "hash-1" }));
    const ask = core.library.ask;
    core.library.ask = async (asked) => {
      const answer = await ask(asked);
      if (asked.ask === "savePage" && asksOf("savePage").length === 1) await new Promise<void>((resolve) => (land = resolve));
      return answer;
    };
    montar();
    fireEvent.click(screen.getByText("Edit"));
    await escribir("uno");
    fireEvent.change(screen.getByLabelText("editor"), { target: { value: "uno y dos" } });
    await act(async () => {
      useDocPages.setState({ activePageId: "p9", view: { page: { ...pagina("otra", "hash-9"), id: "p9" }, breadcrumb: [], children: [], orgId: "o1" } });
    });
    await act(async () => land());
    expect(asksOf("savePage")).toMatchObject([
      { pageId: "p2", body: "uno", baseHash: "hash-0" },
      { pageId: "p2", body: "uno y dos", baseHash: "hash-1" },
    ]);
  });

  it("dice de dónde cuelga, y la portada cierra la página", () => {
    montar();
    expect(screen.getByText("Apps")).toBeTruthy();
    fireEvent.click(screen.getByText("Proteus"));
    expect(useDocPages.getState().activePageId).toBeNull();
  });

  it("enseña lo que tiene dentro, y lo abre", () => {
    montar();
    fireEvent.click(screen.getByText("Despliegue"));
    expect(useDocPages.getState().activePageId).toBe("p3");
    expect(asksOf("openPage")).toEqual([{ owner: { kind: "list", id: "l1" }, pageId: "p3" }]);
  });
});

describe("una página vacía", () => {
  it("ofrece plantillas, y usar una la escribe y abre el editor", async () => {
    useDocPages.setState({
      view: { page: pagina("", "hash-0"), breadcrumb: [], children: [], orgId: "o1" },
    });
    answerLibrary(({ ask, ...sent }) => {
      const body = (sent as { body: string }).body;
      return ask === "savePage" ? { value: "hash-1", pages: { owner: { kind: "list", id: "l1" }, activePageId: "p2", view: { page: pagina(body, "hash-1"), breadcrumb: [], children: [], orgId: "o1" } } } : {};
    });
    montar();
    await act(async () => {
      fireEvent.click(screen.getByText("Procedure"));
    });
    const enviado = asksOf("savePage")[0] as { body: string; baseHash: string };
    expect(enviado.body).toContain("## Steps");
    expect(enviado.baseHash).toBe("hash-0");
    expect((screen.getByLabelText("editor") as HTMLTextAreaElement).value).toContain("## Steps");
  });
});

describe("referenciado desde", () => {
  it("enseña lo que enlaza aquí, y lo abre dentro", () => {
    const abrir = vi.fn(() => true);
    useDocPages.setState({
      view: {
        page: pagina("algo", "hash-0"),
        breadcrumb: [],
        children: [],
        orgId: "o1",
        referencedFrom: [
          { kind: "page", title: "Triton", where: "Apps", link: "/tasks?doc=list:l1&page=p9" },
          { kind: "tab", title: "Proteus", where: "runbook", link: "/tasks?doc=space:s1&tab=runbook" },
          { kind: "task", title: "Migrar Nereus", where: "tasks", link: "/tasks?task=t1" },
        ],
      },
    });
    render(
      <ConfirmProvider>
        <DocPageView kind="list" ownerId="l1" nodeName="Proteus" onInternalLink={abrir} />
      </ConfirmProvider>,
    );
    expect(screen.getByText("Referenced from")).toBeTruthy();
    expect(screen.getByText("Proteus · Runbook")).toBeTruthy();
    fireEvent.click(screen.getByText("Migrar Nereus"));
    expect(abrir).toHaveBeenCalledWith("/tasks?task=t1");
  });

  it("sin nada que enlace aquí, no hay sección", () => {
    montar();
    expect(screen.queryByText("Referenced from")).toBeNull();
  });
});

// El índice «En esta página» mide el título activo contra el contenedor que
// hace scroll, y lo encuentra por esta marca (ver `DocToc`). Sin ella vuelve a
// medir contra la ventana sin que nada falle.
describe("lo que hace scroll en una página", () => {
  it("lleva la marca que busca el índice, y es lo que tiene el texto", () => {
    montar();
    const scroller = document.querySelector("[data-doc-scroll]");
    expect(scroller?.classList.contains("overflow-auto")).toBe(true);
    expect(scroller?.textContent).toContain("lo que había");
  });
});

describe("saltar a una sección de una página", () => {
  // Roturas que atrapa: no dejar rastro de la sección (la URL no la diría), o
  // dejarla sin la página en la que se vio.
  it("la deja como la sección que se ve, en su documento y página", () => {
    Element.prototype.scrollIntoView = vi.fn();
    useDocPages.setState({ requestedSection: "s9", shownSection: null });
    montar();
    expect(useDocPages.getState().shownSection).toEqual({ id: "s9", ref: "list:l1", tab: null, pageId: "p2" });
    expect(useDocPages.getState().requestedSection).toBeNull();
  });
});
