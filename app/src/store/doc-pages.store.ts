import { create } from "zustand";

import { askLibrary, isStale, nextTurn, paintPart } from "@/lib/core/library";
import type { DropWhere } from "@/store/tasks.store";
import {
  isDocTabKey,
  type DocOwnerKind,
  type DocPage,
  type DocPageTreeItem,
  type DocPageVersion,
  type DocPageView,
  type DocTabKey,
} from "@/types/task";

/**
 * Las páginas del documento abierto: el árbol que cuelga de la portada.
 *
 * Son del core (`core/src/library/pages.rs`) y esto es su espejo. Lo que sólo
 * sabe la pantalla —la pestaña o la sección que pidió un enlace— vive aquí.
 *
 * Mover es **una página a la vez** (`move` con madre y vecina) y no el árbol
 * entero: un agente por MCP puede estar moviendo a la vez, y mandar el árbol
 * desde una copia vieja desharía lo suyo. El servidor contesta con el árbol ya
 * movido y con eso se resincroniza.
 *
 * **Un solo dueño, y una caché de lectura aparte.** Todas las mutaciones leen
 * y escriben `tree`, que es del documento abierto (`owner`). El panel de
 * Documentación enseña también las páginas de otros documentos, y ésas van a
 * `pagesByOwner`, que sólo se lee: se pinta, se pulsa para abrir, y nada más.
 * Si las de otro documento entraran en `tree`, un «+» de esa rama crearía la
 * página en el documento que no es.
 */

interface Owner {
  kind: DocOwnerKind;
  id: string;
}

const isSameOwner = (a: Owner | null, b: Owner) => a?.kind === b.kind && a.id === b.id;

const CLOSED = { activePageId: null, view: null, loadingPage: false };

/** The last time that what is being looked at changed here: see `nextTurn`. */
let turn = 0;

export interface MoveTo {
  /** La nueva madre; null = la portada. */
  parentId: string | null;
  afterId?: string;
  beforeId?: string;
}

interface DocPagesState {
  owner: Owner | null;
  tree: DocPageTreeItem[];
  /** La página abierta, o null cuando se mira la portada. */
  activePageId: string | null;
  view: DocPageView | null;
  loadingPage: boolean;

  fetchTree: (o: Owner) => Promise<void>;
  /**
   * Se abre el documento de un nodo. Si es otro nodo, fuera la página abierta;
   * si es el mismo, se queda. Lo segundo es lo que deja funcionar un enlace con
   * `&page=`: `openPage` fija el nodo antes de que el documento se pinte, y
   * vaciarlo al pintarse cerraría la página que se acaba de pedir.
   */
  enter: (o: Owner) => Promise<void>;
  openPage: (o: Owner, pageId: string) => Promise<void>;
  closePage: () => void;
  /** Crea una página (hija de `parentId`, o de la portada) y la abre. */
  createPage: (o: Owner, parentId: string | null, title: string) => Promise<DocPage | null>;
  /** Guarda título y/o cuerpo. Devuelve el hash nuevo; lanza `doc-page-conflict`. */
  savePage: (
    o: Owner,
    pageId: string,
    fields: { title?: string; body?: string },
    baseHash?: string,
  ) => Promise<string | undefined>;
  movePage: (o: Owner, pageId: string, to: MoveTo) => Promise<void>;
  /**
   * Soltar una página arrastrada encima, debajo o dentro de otra. Lo que no
   * puede ser —soltarla en sí misma o en su propio subárbol— no se manda: el
   * servidor lo rechazaría, pero un rebote es peor manera de enterarse.
   */
  dropPage: (o: Owner, draggedId: string, targetId: string, where: DropWhere) => Promise<void>;
  trashPage: (o: Owner, pageId: string) => Promise<number>;

  trash: DocPageTreeItem[];
  loadingTrash: boolean;
  fetchTrash: (o: Owner) => Promise<void>;
  /** Trae de la papelera la página y lo que se fue con ella. */
  restorePage: (o: Owner, pageId: string) => Promise<void>;

  pageVersions: (o: Owner, pageId: string) => Promise<DocPageVersion[]>;
  restorePageVersion: (o: Owner, pageId: string, versionId: string) => Promise<void>;
  reset: () => void;

  /**
   * Las páginas de cada documento que se ha visto, por `docKey` (`kind:id`),
   * **sólo para pintarlas**. Las del abierto también, copiadas de `tree`, para
   * que al cambiar de documento la rama del que se deja no se quede vacía.
   */
  pagesByOwner: Record<string, DocPageTreeItem[]>;
  /** Trae las páginas de un documento a `pagesByOwner`, sin tocar `tree`. */
  peekPages: (o: Owner) => Promise<void>;

  /**
   * La pestaña de la portada que pidió un enlace (`&tab=`), hasta que la
   * portada la recoja. Aquí y no en `DocTabs` porque el enlace se lee antes de
   * que el documento exista en pantalla. Pedir una pestaña es volver a la
   * portada, así que cierra la página abierta.
   */
  requestedTab: DocTabKey | null;
  /** La pestaña de la portada que se está viendo: la URL la refleja (`lib/view-url.ts`). */
  shownTab: DocTabKey;
  requestTab: (tab: string | undefined) => void;
  takeRequestedTab: () => DocTabKey | null;
  /**
   * La sección a la que lleva un enlace (`&section=`, su id): la pantalla que
   * la pinte salta hasta ella y la consume (command-and-control-91).
   */
  requestedSection: string | null;
  requestSection: (id: string | undefined) => void;
  takeRequestedSection: () => string | null;
  /**
   * La sección a la que se saltó, y dónde (documento, pestaña o página): la
   * URL la refleja (`lib/view-url.ts`). Sólo vale mientras se mira ese mismo sitio.
   */
  shownSection: { id: string; ref: string; tab: string | null; pageId: string | null } | null;
  /** Da por atendida la sección pedida: ya se vio, y queda como la que se muestra. */
  sectionShown: (at: { ref: string; tab: string | null; pageId: string | null }) => void;
}

export const useDocPages = create<DocPagesState>()((set, get) => ({
  owner: null,
  tree: [],
  pagesByOwner: {},
  activePageId: null,
  view: null,
  loadingPage: false,
  trash: [],
  loadingTrash: false,
  requestedTab: null,
  shownTab: "overview",

  requestTab: (tab) => {
    if (!tab || !isDocTabKey(tab)) return;
    set({ requestedTab: tab });
    get().closePage();
  },
  takeRequestedTab: () => {
    const tab = get().requestedTab;
    if (tab) set({ requestedTab: null });
    return tab;
  },

  requestedSection: null,
  requestSection: (id) => set({ requestedSection: id || null }),
  shownSection: null,
  sectionShown: (at) => {
    const id = get().requestedSection;
    if (id) set({ requestedSection: null, shownSection: { id, ...at } });
  },
  takeRequestedSection: () => {
    const id = get().requestedSection;
    if (id) set({ requestedSection: null });
    return id;
  },

  fetchTree: (owner) => askLibrary({ ask: "loadPages", owner }),
  peekPages: (owner) => askLibrary({ ask: "peekPages", owner }),

  enter: (owner) => {
    turn = nextTurn();
    if (!isSameOwner(get().owner, owner)) set({ ...CLOSED, owner, tree: [], trash: [] });
    return askLibrary({ ask: "enterPages", owner, turn });
  },
  openPage: (owner, pageId) => {
    turn = nextTurn();
    if (!isSameOwner(get().owner, owner)) set({ tree: [], trash: [] });
    set({ owner, activePageId: pageId, view: null, loadingPage: true });
    return askLibrary({ ask: "openPage", owner, pageId, turn });
  },
  closePage: () => {
    turn = nextTurn();
    set(CLOSED);
    void askLibrary({ ask: "closePage", turn }).catch(() => {});
  },

  createPage: (owner, parentId, title) => askLibrary<DocPage | null>({ ask: "createPage", owner, parentId, title }),
  savePage: async (owner, pageId, { title, body }, baseHash) =>
    (await askLibrary<string | null>({
      ask: "savePage",
      owner,
      pageId,
      title: title ?? null,
      body: body ?? null,
      baseHash: baseHash ?? null,
    })) ?? undefined,
  movePage: (owner, pageId, to) => askLibrary({ ask: "movePage", owner, pageId, to }),
  dropPage: (owner, pageId, target, at) => askLibrary({ ask: "dropPage", owner, pageId, target, at }),
  trashPage: (owner, pageId) => askLibrary<number>({ ask: "trashPage", owner, pageId }),

  fetchTrash: (owner) => askLibrary({ ask: "loadPageTrash", owner }),
  restorePage: (owner, pageId) => askLibrary({ ask: "restorePage", owner, pageId }),
  pageVersions: (owner, pageId) => askLibrary<DocPageVersion[]>({ ask: "pageVersions", owner, pageId }),
  restorePageVersion: (owner, pageId, versionId) => askLibrary({ ask: "restorePageVersion", owner, pageId, versionId }),

  reset: () => {
    turn = nextTurn();
    set({ ...CLOSED, owner: null, tree: [], trash: [] });
    void askLibrary({ ask: "leavePages", turn }).catch(() => {});
  },
}));

paintPart("pages", (state) => {
  if (isStale(state, turn)) return;
  const { revision: _, turn: __, ...pages } = state;
  useDocPages.setState({
    ...pages,
    tree: pages.tree as DocPageTreeItem[],
    trash: pages.trash as DocPageTreeItem[],
    view: pages.view as DocPageView | null,
    pagesByOwner: pages.pagesByOwner as Record<string, DocPageTreeItem[]>,
  });
});

/** Las hijas de una página (o de la portada, con null), en el orden del árbol. */
export function childrenOf(tree: DocPageTreeItem[], parentId: string | null): DocPageTreeItem[] {
  return tree.filter((x) => (x.parentId ?? null) === parentId);
}

/** La página y todo lo que cuelga de ella, a cualquier profundidad. */
export function descendantsOf(tree: DocPageTreeItem[], id: string): string[] {
  const out = [id];
  for (let i = 0; i < out.length; i++) {
    for (const x of tree) if ((x.parentId ?? null) === out[i]) out.push(x.id);
  }
  return out;
}
