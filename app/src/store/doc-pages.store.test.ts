import { beforeEach, describe, expect, it } from "vitest";

import { answerLibrary, asksOf } from "@/test-library";

/**
 * Lo que de las páginas de un documento sabe sólo la pantalla: la pestaña que
 * pidió un enlace, y enseñar ya lo que se abre sin esperar al core. El árbol,
 * mover, la papelera y las versiones son suyos (`core/tests/library.rs`).
 */
const { useDocPages, childrenOf, descendantsOf } = await import("@/store/doc-pages.store");

const A = { kind: "list" as const, id: "A" };
const B = { kind: "list" as const, id: "B" };
const row = (id: string, parentId?: string) => ({ id, parentId, rank: "0.5", title: id, hasBody: false, updatedAt: "" });

beforeEach(() => {
  answerLibrary();
  useDocPages.getState().reset();
});

describe("la pestaña que pide un enlace", () => {
  it("vuelve a la portada y la deja pedida hasta que se recoja", () => {
    useDocPages.setState({ activePageId: "p1" });
    useDocPages.getState().requestTab("runbook");
    expect(useDocPages.getState().activePageId).toBeNull();
    expect(useDocPages.getState().takeRequestedTab()).toBe("runbook");
    expect(useDocPages.getState().takeRequestedTab()).toBeNull();
  });

  it("una pestaña que no existe no se pide, ni cierra la página", () => {
    useDocPages.setState({ activePageId: "p1" });
    useDocPages.getState().requestTab("nada");
    useDocPages.getState().requestTab(undefined);
    expect(useDocPages.getState().activePageId).toBe("p1");
    expect(useDocPages.getState().requestedTab).toBeNull();
  });
});

describe("abrir, sin esperar al core", () => {
  it("la página de otro documento vacía el árbol del anterior; una del mismo, no", () => {
    useDocPages.setState({ owner: A, tree: [row("a1")] });
    void useDocPages.getState().openPage(A, "a1");
    expect(useDocPages.getState()).toMatchObject({ activePageId: "a1", loadingPage: true, tree: [{ id: "a1" }] });
    void useDocPages.getState().openPage(B, "b1");
    expect(useDocPages.getState()).toMatchObject({ owner: B, activePageId: "b1", tree: [] });
  });

  it("entrar en el documento de la página que pidió un enlace no la cierra; en otro, sí", () => {
    void useDocPages.getState().openPage(A, "a1");
    void useDocPages.getState().enter(A);
    expect(useDocPages.getState().activePageId).toBe("a1");
    void useDocPages.getState().enter(B);
    expect(useDocPages.getState()).toMatchObject({ owner: B, activePageId: null });
  });

  it("lo que el core contó antes de abrir otra no la cierra", async () => {
    answerLibrary(({ ask }) => (ask === "loadPages" ? { pages: { owner: A, tree: [row("a1")] } } : {}));
    const ask = (await import("@/lib/core/bridge")).core.library;
    const plain = ask.ask;
    ask.ask = async (asked) => {
      const answer = await plain(asked);
      answer.state.forEach(({ state }) => Object.assign(state, { turn: 1 }));
      return answer;
    };
    await useDocPages.getState().openPage(B, "b1");
    await useDocPages.getState().fetchTree(A);
    expect(useDocPages.getState()).toMatchObject({ owner: B, activePageId: "b1" });
    expect(asksOf("openPage")).toEqual([{ owner: B, pageId: "b1" }]);
  });
});

describe("el árbol", () => {
  const tree = [row("a"), row("b", "a"), row("c", "b"), row("d")];
  it("las hijas de una página o de la portada, y todo lo que cuelga", () => {
    expect(childrenOf(tree, null).map(({ id }) => id)).toEqual(["a", "d"]);
    expect(childrenOf(tree, "a").map(({ id }) => id)).toEqual(["b"]);
    expect(descendantsOf(tree, "a")).toEqual(["a", "b", "c"]);
  });
});
