import { create } from "zustand";
import { ask } from "@/lib/core/tasks";
import type {
  CollectionDetail,
  CollectionMeta,
  ShareInfo,
} from "@/types/collections";
import type { RequestNode, RequestTreeNode } from "@/store/requests.store";

const newId = (): string => {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
};

/**
 * Las colecciones compartidas del cliente HTTP. Pedirlas, guardarlas y juntar
 * una ráfaga de cambios en un solo guardado lo hace el core
 * (`core/src/collections.rs`); aquí queda el árbol que se está editando.
 */
interface CollectionsState {
  collections: CollectionMeta[];
  loading: boolean;
  error: string | null;

  treeNodes: Record<string, RequestTreeNode[]>;
  treeLoading: Record<string, boolean>;
  treeError: Record<string, string | null>;
  expandedCollections: Record<string, boolean>;

  // Per-collection save state for the autosave indicator.
  savingCollections: Record<string, boolean>;
  saveErrors: Record<string, string | null>;
  lastSavedAt: Record<string, number>;

  // Active remote selection
  activeCollectionId: string | null;
  activeRequestId: string | null;

  // Reads
  fetchCollections: () => Promise<void>;
  loadTree: (collectionId: string, force?: boolean) => Promise<void>;
  toggleCollectionExpanded: (id: string) => void;
  toggleRemoteFolder: (collectionId: string, nodeId: string) => void;
  setActive: (collectionId: string, requestId: string) => void;
  clearActive: () => void;

  // Writes — collection level. orgId set → org "shared folder"; omit → personal.
  createCollection: (name: string, orgId?: string | null) => Promise<CollectionMeta>;
  deleteCollection: (id: string) => Promise<void>;
  renameCollection: (id: string, name: string) => Promise<void>;

  // Writes — tree mutations (optimistic, debounced PUT)
  addRemoteRequest: (collectionId: string, parentId: string | null) => string;
  addRemoteFolder: (collectionId: string, parentId: string | null) => string;
  updateRemoteRequest: (
    collectionId: string,
    requestId: string,
    patch: Partial<Omit<RequestNode, "id" | "type" | "parentId">>,
  ) => void;
  renameRemoteNode: (collectionId: string, nodeId: string, name: string) => void;
  deleteRemoteNode: (collectionId: string, nodeId: string) => void;
  duplicateRemoteRequest: (collectionId: string, requestId: string) => void;

  // Save plumbing
  scheduleSave: (collectionId: string) => void;
  flushSave: (collectionId: string) => Promise<void>;

  // Promote a local tree to a brand-new remote collection.
  promoteToRemote: (name: string, nodes: RequestTreeNode[]) => Promise<CollectionMeta>;

  // Shares
  listShares: (id: string) => Promise<ShareInfo[]>;
  share: (id: string, username: string, permission: "read" | "write") => Promise<ShareInfo>;
  unshare: (id: string, userId: string) => Promise<void>;
}

export const useCollectionsStore = create<CollectionsState>()((set, get) => ({
  collections: [],
  loading: false,
  error: null,
  treeNodes: {},
  treeLoading: {},
  treeError: {},
  expandedCollections: {},
  savingCollections: {},
  saveErrors: {},
  lastSavedAt: {},
  activeCollectionId: null,
  activeRequestId: null,

  fetchCollections: async () => {
    set({ loading: true, error: null });
    try {
      set({ collections: await ask<CollectionMeta[]>({ ask: "collections" }) });
    } catch (e) {
      set({ error: e instanceof Error ? e.message : String(e) });
    } finally {
      set({ loading: false });
    }
  },

  loadTree: async (collectionId, force = false) => {
    if (!force && get().treeNodes[collectionId]) return;
    set((s) => ({
      treeLoading: { ...s.treeLoading, [collectionId]: true },
      treeError: { ...s.treeError, [collectionId]: null },
    }));
    try {
      const { collection, nodes } = await ask<CollectionDetail>({ ask: "collection", id: collectionId });
      set((s) => ({
        treeNodes: { ...s.treeNodes, [collectionId]: nodes },
        collections: s.collections.map((c) =>
          c.id === collectionId ? { ...c, ...collection } : c,
        ),
      }));
    } catch (e) {
      set((s) => ({
        treeError: {
          ...s.treeError,
          [collectionId]: e instanceof Error ? e.message : String(e),
        },
      }));
    } finally {
      set((s) => ({
        treeLoading: { ...s.treeLoading, [collectionId]: false },
      }));
    }
  },

  toggleCollectionExpanded: (id) => {
    const wasExpanded = get().expandedCollections[id] ?? false;
    const willExpand = !wasExpanded;
    set((s) => ({
      expandedCollections: { ...s.expandedCollections, [id]: willExpand },
    }));
    if (willExpand && !get().treeNodes[id] && !get().treeLoading[id]) {
      void get().loadTree(id);
    }
  },

  toggleRemoteFolder: (collectionId, nodeId) => {
    set((s) => {
      const nodes = s.treeNodes[collectionId];
      if (!nodes) return s;
      return {
        treeNodes: {
          ...s.treeNodes,
          [collectionId]: nodes.map((n) =>
            n.id === nodeId && n.type === "folder"
              ? { ...n, expanded: !n.expanded }
              : n,
          ),
        },
      };
    });
  },

  setActive: (collectionId, requestId) =>
    set({ activeCollectionId: collectionId, activeRequestId: requestId }),

  clearActive: () => set({ activeCollectionId: null, activeRequestId: null }),

  // ─── Collection-level writes ───────────────────────────────────────────

  createCollection: async (name, orgId = null) => {
    const created = await ask<CollectionMeta>({ ask: "createCollection", name, orgId });
    set((s) => ({
      collections: [created, ...s.collections],
      treeNodes: { ...s.treeNodes, [created.id]: [] },
    }));
    return created;
  },

  deleteCollection: async (id) => {
    await ask({ ask: "deleteCollection", id });
    set((s) => {
      const drop = <T>(rec: Record<string, T>) => {
        const copy = { ...rec };
        delete copy[id];
        return copy;
      };
      const cleared = s.activeCollectionId === id;
      return {
        collections: s.collections.filter((c) => c.id !== id),
        treeNodes: drop(s.treeNodes),
        treeLoading: drop(s.treeLoading),
        treeError: drop(s.treeError),
        expandedCollections: drop(s.expandedCollections),
        savingCollections: drop(s.savingCollections),
        saveErrors: drop(s.saveErrors),
        lastSavedAt: drop(s.lastSavedAt),
        activeCollectionId: cleared ? null : s.activeCollectionId,
        activeRequestId: cleared ? null : s.activeRequestId,
      };
    });
  },

  renameCollection: async (id, name) => {
    const current = get().collections.find((c) => c.id === id);
    const description = current?.description ?? "";
    // Optimistic update
    set((s) => ({
      collections: s.collections.map((c) => (c.id === id ? { ...c, name } : c)),
    }));
    try {
      const renamed = await ask<CollectionMeta>({ ask: "renameCollection", id, name, description });
      set((s) => ({
        collections: s.collections.map((c) =>
          c.id === id ? { ...c, ...renamed } : c,
        ),
      }));
    } catch (e) {
      // Revert
      if (current) {
        set((s) => ({
          collections: s.collections.map((c) =>
            c.id === id ? { ...c, name: current.name } : c,
          ),
        }));
      }
      throw e;
    }
  },

  // ─── Tree-level writes (optimistic, debounced) ──────────────────────────

  addRemoteRequest: (collectionId, parentId) => {
    const id = newId();
    const node: RequestNode = {
      id,
      type: "request",
      parentId,
      name: "Untitled Request",
      method: "GET",
      url: "",
      headers: [{ key: "Content-Type", value: "application/json", enabled: true }],
      body: "",
    };
    set((s) => {
      const existing = s.treeNodes[collectionId] ?? [];
      const expandParent =
        parentId !== null
          ? existing.map((n) =>
              n.id === parentId && n.type === "folder" ? { ...n, expanded: true } : n,
            )
          : existing;
      return {
        treeNodes: { ...s.treeNodes, [collectionId]: [...expandParent, node] },
        expandedCollections: {
          ...s.expandedCollections,
          [collectionId]: true,
        },
        activeCollectionId: collectionId,
        activeRequestId: id,
      };
    });
    get().scheduleSave(collectionId);
    return id;
  },

  addRemoteFolder: (collectionId, parentId) => {
    const id = newId();
    const node = {
      id,
      type: "folder" as const,
      parentId,
      name: "New Folder",
      expanded: true,
    };
    set((s) => {
      const existing = s.treeNodes[collectionId] ?? [];
      const expandParent =
        parentId !== null
          ? existing.map((n) =>
              n.id === parentId && n.type === "folder" ? { ...n, expanded: true } : n,
            )
          : existing;
      return {
        treeNodes: { ...s.treeNodes, [collectionId]: [...expandParent, node] },
        expandedCollections: { ...s.expandedCollections, [collectionId]: true },
      };
    });
    get().scheduleSave(collectionId);
    return id;
  },

  updateRemoteRequest: (collectionId, requestId, patch) => {
    set((s) => {
      const nodes = s.treeNodes[collectionId];
      if (!nodes) return s;
      return {
        treeNodes: {
          ...s.treeNodes,
          [collectionId]: nodes.map((n) =>
            n.id === requestId && n.type === "request" ? { ...n, ...patch } : n,
          ),
        },
      };
    });
    get().scheduleSave(collectionId);
  },

  renameRemoteNode: (collectionId, nodeId, name) => {
    set((s) => {
      const nodes = s.treeNodes[collectionId];
      if (!nodes) return s;
      return {
        treeNodes: {
          ...s.treeNodes,
          [collectionId]: nodes.map((n) => (n.id === nodeId ? { ...n, name } : n)),
        },
      };
    });
    get().scheduleSave(collectionId);
  },

  deleteRemoteNode: (collectionId, nodeId) => {
    set((s) => {
      const nodes = s.treeNodes[collectionId];
      if (!nodes) return s;
      const toDelete = new Set<string>();
      const collect = (id: string) => {
        toDelete.add(id);
        for (const n of nodes) if (n.parentId === id) collect(n.id);
      };
      collect(nodeId);
      const cleared =
        s.activeCollectionId === collectionId &&
        s.activeRequestId !== null &&
        toDelete.has(s.activeRequestId);
      return {
        treeNodes: {
          ...s.treeNodes,
          [collectionId]: nodes.filter((n) => !toDelete.has(n.id)),
        },
        activeCollectionId: cleared ? null : s.activeCollectionId,
        activeRequestId: cleared ? null : s.activeRequestId,
      };
    });
    get().scheduleSave(collectionId);
  },

  duplicateRemoteRequest: (collectionId, requestId) => {
    const nodes = get().treeNodes[collectionId];
    if (!nodes) return;
    const original = nodes.find((n) => n.id === requestId);
    if (!original || original.type !== "request") return;
    const dup: RequestNode = {
      ...original,
      id: newId(),
      name: `${original.name} (copy)`,
    };
    set((s) => ({
      treeNodes: {
        ...s.treeNodes,
        [collectionId]: [...(s.treeNodes[collectionId] ?? []), dup],
      },
      activeCollectionId: collectionId,
      activeRequestId: dup.id,
    }));
    get().scheduleSave(collectionId);
  },

  // ─── Save plumbing ────────────────────────────────────────────────────

  scheduleSave: (collectionId) => void save(collectionId, false),
  flushSave: (collectionId) => save(collectionId, true),

  promoteToRemote: async (name, nodes) => {
    // 1) Create empty remote collection.
    const meta = await get().createCollection(name);
    // 2) Push the local tree as the remote tree (give every node a fresh id
    //    to avoid colliding with anything; preserve parent relations via map).
    const idMap = new Map<string, string>();
    const cloned: RequestTreeNode[] = nodes.map((n) => {
      const newNodeId = newId();
      idMap.set(n.id, newNodeId);
      return n.type === "folder"
        ? { ...n, id: newNodeId }
        : { ...n, id: newNodeId };
    });
    for (const n of cloned) {
      if (n.parentId !== null) {
        n.parentId = idMap.get(n.parentId) ?? null;
      }
    }
    set((s) => ({ treeNodes: { ...s.treeNodes, [meta.id]: cloned } }));
    await get().flushSave(meta.id);
    return meta;
  },

  // ─── Shares ───────────────────────────────────────────────────────────

  listShares: (id) => ask<ShareInfo[]>({ ask: "collectionShares", id }),
  share: (id, username, permission) => ask<ShareInfo>({ ask: "shareCollection", id, username, permission }),
  unshare: (id, userId) => ask({ ask: "unshareCollection", id, userId }),
}));

/**
 * Guarda el árbol: `now`, sin esperar a que acabe la ráfaga. Sólo contesta el
 * último guardado de cada ráfaga; a los demás los adelantó otro, y lo que
 * digan ya es viejo.
 */
async function save(id: string, now: boolean) {
  const nodes = useCollectionsStore.getState().treeNodes[id];
  if (!nodes) return;
  const note = (saving: boolean, error: string | null) =>
    useCollectionsStore.setState((s) => ({
      savingCollections: { ...s.savingCollections, [id]: saving },
      saveErrors: { ...s.saveErrors, [id]: error },
    }));
  note(true, null);
  try {
    const saved = await ask<RequestTreeNode[] | null>({ ask: "saveCollection", id, nodes, now });
    if (!saved) return;
    note(false, null);
    useCollectionsStore.setState((s) => ({
      // Trust the server's return as the new canonical tree
      treeNodes: { ...s.treeNodes, [id]: saved },
      lastSavedAt: { ...s.lastSavedAt, [id]: Date.now() },
      // Also bump updatedAt locally so the sidebar list reorders
      collections: s.collections.map((c) => (c.id === id ? { ...c, updatedAt: new Date().toISOString() } : c)),
    }));
  } catch (e) {
    note(false, e instanceof Error ? e.message : String(e));
  }
}
