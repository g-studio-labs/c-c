import { create } from "zustand";
import { api } from "@/lib/api";
import { phraseOf } from "@/lib/core/answers";
import { askLibrary, isStale, nextTurn, paintPart } from "@/lib/core/library";
import type { APIResponse } from "@/types/auth";
import type { Note, NoteAttachment, NoteDetail, NoteSearchResult, NoteTrashItem, NoteTreeItem } from "@/types/note";

const msg = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** Where a dragged page lands relative to the row it was dropped on. */
export type DropWhere = "before" | "after" | "inside";

interface NotesState {
  tree: NoteTreeItem[];
  loadingTree: boolean;
  error: string | null;

  activeId: string | null;
  detail: NoteDetail | null;
  loadingDetail: boolean;
  /** Set right after a save resolves; cleared once the user types again. */
  savedAt: number | null;

  searchQuery: string;
  searchResults: NoteSearchResult[];
  searching: boolean;

  /**
   * Body saves that failed on a transport error, keyed by note id — offline
   * writing, not a full sync engine. Drained by `drainPending` once the
   * backend is reachable again; persisted so a save started right before the
   * app closes isn't lost.
   */
  pendingWrites: Record<string, { body: string; baseHash: string; queuedAt: number }>;
  /** Set once when a save loses a race with another device — consumed (and
   * cleared) by a toast in the UI layer. */
  conflictNotice: { noteId: string; conflictId: string; conflictTitle: string } | null;

  fetchTree: () => Promise<void>;
  openNote: (id: string) => Promise<void>;
  closeNote: () => void;
  createNote: (parentId?: string | null, title?: string) => Promise<Note | null>;
  renameNote: (id: string, title: string) => Promise<void>;
  toggleFavorite: (id: string) => Promise<void>;
  /** `from`: the version the editor took its text from. */
  saveBody: (id: string, body: string, from?: string) => Promise<void>;
  /** Retries every queued write; stops at the first that still fails so the
   * rest wait for the next call rather than piling up out of order. */
  drainPending: () => Promise<void>;
  dismissConflict: () => void;
  deleteNote: (id: string) => Promise<number>;

  trash: NoteTrashItem[];
  loadingTrash: boolean;
  fetchTrash: () => Promise<void>;
  restoreNote: (id: string) => Promise<number>;
  /** Irreversible: removes one trashed page and its trashed subtree for good. */
  purgeNote: (id: string) => Promise<number>;
  emptyTrash: () => Promise<number>;
  /** Descendant ids, for the "this deletes N subpages" confirm — read-only. */
  descendantsOf: (id: string) => string[];
  /** One place up or down among its siblings. */
  stepNote: (id: string, up: boolean) => Promise<void>;
  /** Puts a dragged page before, after or inside another one. */
  dropNote: (draggedId: string, targetId: string, where: DropWhere) => Promise<void>;
  search: (query: string) => Promise<void>;
  clearSearch: () => void;
  /**
   * Same query as `search`, but doesn't touch searchQuery/searchResults — the
   * link picker needs its own results without fighting the ⌘P search dialog
   * over shared state (they can be open one after the other, and each should
   * start clean).
   */
  findNotes: (query: string) => Promise<NoteSearchResult[]>;
  uploadAttachment: (file: File) => Promise<{ url: string; fileName: string } | null>;
}

/** The last note opened or closed here: see `nextTurn`. */
let turn = 0;

/**
 * The notes are the core's (`core/src/library/notes.rs`): the tree, the open
 * one, what waits to be sent and the versions. This is its mirror. The search
 * dialog, which is only of the screen, stays here.
 */
export const useNotesStore = create<NotesState>()((set, get) => ({
  tree: [],
  loadingTree: false,
  error: null,

  activeId: null,
  detail: null,
  loadingDetail: false,
  savedAt: null,

  searchQuery: "",
  searchResults: [],
  searching: false,

  pendingWrites: {},
  conflictNotice: null,

  fetchTree: () => askLibrary({ ask: "loadNotes" }),

  openNote: (id) => {
    turn = nextTurn();
    // The one on screen stays only if it is this same one.
    const { detail } = get();
    set({ activeId: id, loadingDetail: true, savedAt: null, detail: detail?.note.id === id ? detail : null });
    return askLibrary({ ask: "openNote", id, turn });
  },
  closeNote: () => {
    turn = nextTurn();
    set({ activeId: null });
    void askLibrary({ ask: "closeNote", turn }).catch(() => {});
  },

  createNote: (parentId = null, title = "Untitled") => askLibrary<Note | null>({ ask: "createNote", parentId, title }),
  renameNote: (id, title) => askLibrary({ ask: "renameNote", id, title }),
  toggleFavorite: (id) => askLibrary({ ask: "toggleNoteFavorite", id }),
  saveBody: (id, body, from) => askLibrary({ ask: "saveNote", id, body, from: from ?? null, turn: nextTurn() }),
  drainPending: () => askLibrary({ ask: "drainNotes" }),
  dismissConflict: () => {
    set({ conflictNotice: null });
    void askLibrary({ ask: "dismissNoteConflict" }).catch(() => {});
  },
  deleteNote: (id) => askLibrary<number>({ ask: "deleteNote", id }),

  trash: [],
  loadingTrash: false,
  fetchTrash: () => askLibrary({ ask: "loadNoteTrash" }),
  restoreNote: (id) => askLibrary<number>({ ask: "restoreNote", id }),
  purgeNote: (id) => askLibrary<number>({ ask: "purgeNote", id }),
  emptyTrash: () => askLibrary<number>({ ask: "emptyNoteTrash" }),

  descendantsOf: (id) => {
    const out = [id];
    for (let i = 0; i < out.length; i++) {
      for (const n of get().tree) if (n.parentId === out[i]) out.push(n.id);
    }
    return out;
  },

  stepNote: (id, up) => askLibrary({ ask: "stepNote", id, up }),
  dropNote: (id, target, at) => askLibrary({ ask: "dropNote", id, target, at }),

  search: async (query) => {
    set({ searchQuery: query, searching: !!query.trim() });
    const searchResults = query.trim() ? await get().findNotes(query) : [];
    // An answer for what the box no longer says.
    if (get().searchQuery === query) set({ searchResults, searching: false });
  },
  clearSearch: () => set({ searchQuery: "", searchResults: [], searching: false }),
  findNotes: (query) => askLibrary<NoteSearchResult[]>({ ask: "findNotes", query }).catch(() => []),

  uploadAttachment: async (file) => {
    const noteId = get().detail?.note.id;
    if (!noteId) {
      set({ error: "Open a note before attaching files" });
      return null;
    }
    const form = new FormData();
    form.append("file", file);
    try {
      const res = await api.postForm<APIResponse<NoteAttachment>>(
        `/api/v1/notes/${noteId}/attachments`,
        form,
      );
      if (!res.success || !res.data) throw new Error(res.error ?? "Upload failed");
      return { url: res.data.url, fileName: res.data.fileName };
    } catch (e) {
      set({ error: msg(e) });
      return null;
    }
  },
}));

paintPart("notes", (state) => {
  if (isStale(state, turn)) return;
  const { revision: _, turn: __, error, ...notes } = state;
  useNotesStore.setState({
    ...notes,
    tree: notes.tree as NoteTreeItem[],
    detail: notes.detail as NoteDetail | null,
    trash: notes.trash as NoteTrashItem[],
    pendingWrites: notes.pendingWrites as NotesState["pendingWrites"],
    error: error && phraseOf(error),
  });
});
