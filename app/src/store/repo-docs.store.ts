import { create } from "zustand";

import { core } from "@/lib/core/bridge";
import { askLibrary, isStale, nextTurn, paintPart } from "@/lib/core/library";
import { openExternal } from "@/lib/platform";
import { useOrgsStore } from "@/store/orgs.store";
import type { RepoDoc, RepoDocsGroup } from "@/types/github";

/**
 * Los .md de los repos atados a cada espacio (docs as code), de sólo lectura.
 *
 * Por espacio y bajo demanda: el panel los pide al desplegar un espacio, no
 * al montar, igual que las páginas de un documento que no es el abierto
 * (`peekPages`). Un espacio sin repo contesta una lista vacía y no se vuelve
 * a pedir. Sin persistir: lo que importa es lo que hay en el repo ahora.
 *
 * `open` es el fichero que se lee en `/docs?repoDoc=`, con su cuerpo; el panel
 * lo mira para marcar su fila y abrir el camino hasta ella.
 */
interface RepoDocsState {
  bySpace: Record<string, RepoDocsGroup[]>;
  open: RepoDoc | null;
  /** Una vez por espacio; `force` para después de sincronizar. */
  fetchSpace: (spaceId: string, force?: boolean) => Promise<void>;
  openDoc: (id: string) => Promise<RepoDoc>;
  closeDoc: () => void;

  /**
   * El .md que nombra una URL de GitHub, si es de un repo de la org actual.
   * Cacheado por URL (también los que no están, como `null`): una página con
   * diez includes no hace diez peticiones cada vez que se pinta.
   */
  byUrl: Record<string, RepoDoc | null>;
  lookup: (url: string) => Promise<RepoDoc | null>;
  /** In another organization the same address may be something else. */
  forgetLinks: () => void;
  /**
   * Abrir un .md del repo desde donde no hay router (`openInternalRef`, el
   * chat, un include): se apunta aquí la ruta y `RepoDocNavigator`, dentro
   * del router, navega.
   */
  pendingRoute: string | null;
  goTo: (id: string, hash?: string) => void;
  takeRoute: () => string | null;
  /** Una URL de GitHub de un .md: en cac si está copiado; si no, en GitHub. */
  openByUrl: (url: string) => void;
  /**
   * Cambiaron los .md de un repo (evento `repo-docs:changed`): se vuelve a
   * pedir lo de ese espacio, el fichero abierto si es de ese repo y los
   * includes que lo citan. Sólo eso: un push no recarga el resto de la org.
   */
  refreshRepo: (spaceId: string, repoId: number) => void;
}

/** The last file opened or closed here: see `nextTurn`. */
let turn = 0;

export const useRepoDocs = create<RepoDocsState>()((set, get) => ({
  bySpace: {},
  open: null,

  fetchSpace: (spaceId, force = false) => askLibrary({ ask: "loadRepoDocs", spaceId, force }),
  openDoc: (id) => {
    turn = nextTurn();
    return askLibrary<RepoDoc>({ ask: "openRepoDoc", id, turn });
  },
  closeDoc: () => {
    turn = nextTurn();
    set({ open: null });
    void askLibrary({ ask: "closeRepoDoc", turn }).catch(() => {});
  },

  byUrl: {},
  lookup: (url) => askLibrary<RepoDoc | null>({ ask: "findRepoDoc", orgId: useOrgsStore.getState().currentOrgId, url }),
  forgetLinks: () => {
    set({ byUrl: {} });
    void askLibrary({ ask: "forgetRepoLinks" }).catch(() => {});
  },

  pendingRoute: null,
  goTo: (id, hash) => set({ pendingRoute: `/docs?repoDoc=${encodeURIComponent(id)}${hash ? `#${hash}` : ""}` }),
  takeRoute: () => {
    const r = get().pendingRoute;
    if (r) set({ pendingRoute: null });
    return r;
  },
  refreshRepo: (spaceId, repoId) => void core.library.repoDocsChanged(spaceId, repoId).catch(() => {}),

  openByUrl: (url) => {
    void get()
      .lookup(url)
      .catch(() => null)
      .then((doc) => {
        if (doc) get().goTo(doc.id, new URL(url).hash.slice(1));
        else openExternal(url).catch(() => window.open(url, "_blank"));
      });
  },
}));

paintPart("repo", (state) => {
  const { bySpace, byUrl, open } = state as unknown as Pick<RepoDocsState, "bySpace" | "byUrl" | "open">;
  useRepoDocs.setState(isStale(state, turn) ? { bySpace, byUrl } : { bySpace, byUrl, open });
});
