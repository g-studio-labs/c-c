import { askLibrary, isStale, nextTurn, paintPart } from "@/lib/core/library";
import { useOrgsStore } from "@/store/orgs.store";
import type { TasksState } from "@/store/tasks.store";
import type { DocMark, DocResponse, DocSectionHit, DocVersion } from "@/types/task";

/**
 * The open document, in `tasks.store`: the mirror of what the core holds
 * (`core/src/library/document.rs`). Which one is being looked at (`activeDoc`)
 * is still of the screen: it closes with the board and is kept between starts.
 */
type DocActions = Pick<
  TasksState,
  | "fetchDocIndex"
  | "openDoc"
  | "closeDoc"
  | "patchDoc"
  | "saveDoc"
  | "appendToDoc"
  | "addDecisionTo"
  | "addDecision"
  | "linkDecision"
  | "unlinkDecision"
  | "searchDocSections"
  | "docVersions"
  | "restoreDoc"
>;

/** The last document opened or closed here: see `nextTurn`. */
let turn = 0;

export function docActions(set: (part: Partial<TasksState>) => void, get: () => TasksState): DocActions {
  const open = () => {
    const doc = get().activeDoc;
    return doc && { kind: doc.kind, id: doc.id };
  };
  return {
    fetchDocIndex: async () => {
      const orgId = useOrgsStore.getState().currentOrgId;
      if (orgId) await askLibrary({ ask: "loadDocMarks", orgId });
    },

    openDoc: async (kind, id, name) => {
      // La org de quien lo abre, de entrada: se abre desde el árbol, que es el
      // de la org en pantalla. Si el servidor dice otra, manda la suya.
      const orgId = useOrgsStore.getState().currentOrgId ?? "";
      turn = nextTurn();
      // Showing a document replaces the board, so the open task drawer goes too:
      // for the core as well, or the next change of that task brings it back.
      if (get().openTaskId) get().closeTask();
      set({ activeDoc: { kind, id, name, orgId }, doc: null, loadingDoc: true });
      try {
        await askLibrary({ ask: "openDoc", owner: { kind, id }, turn });
      } catch (e) {
        set({ error: e instanceof Error ? e.message : String(e) });
      }
    },
    closeDoc: () => {
      turn = nextTurn();
      set({ activeDoc: null, doc: null });
      void askLibrary({ ask: "closeDoc", turn }).catch(() => {});
    },

    patchDoc: async (fields) => {
      const owner = open();
      if (owner) await askLibrary({ ask: "patchDoc", owner, fields });
    },
    saveDoc: async (body, tab = "overview", baseHash, owner = open() ?? undefined) => {
      if (!owner) return;
      const hash = await askLibrary<string | null>({ ask: "saveDocTab", owner, tab, body, baseHash: baseHash ?? null });
      return hash ?? undefined;
    },
    appendToDoc: (kind, id, tab, text) => askLibrary({ ask: "appendToDocTab", owner: { kind, id }, tab, text }),

    addDecisionTo: (kind, id, decision) => askLibrary({ ask: "addDecision", owner: { kind, id }, decision }),
    addDecision: async (decision) => {
      const owner = open();
      // El origen lo pone quien llama, nunca el formulario: escrita desde el
      // documento, la procedencia es «se decidió aquí».
      if (owner) await askLibrary({ ask: "addDecision", owner, decision: { ...decision, origin: "doc" } });
    },
    linkDecision: (decisionId, { taskIds = [], sectionIds = [] }) =>
      askLibrary({ ask: "linkDecision", decisionId, taskIds, sectionIds }),
    unlinkDecision: (decisionId, linkId) => askLibrary({ ask: "unlinkDecision", decisionId, linkId }),

    searchDocSections: (orgId, query) => askLibrary<DocSectionHit[]>({ ask: "findDocSections", orgId, query }),
    docVersions: async (tab) => {
      const owner = open();
      return owner ? askLibrary<DocVersion[]>({ ask: "docTabVersions", owner, tab }) : [];
    },
    restoreDoc: async (versionId) => {
      const owner = open();
      if (owner) await askLibrary({ ask: "restoreDocTab", owner, versionId });
    },
  };
}

export function paintDocs(set: (part: Partial<TasksState>) => void, get: () => TasksState): void {
  paintPart("marks", ({ marks }) => set({ docIndex: marks as Record<string, DocMark> }));
  paintPart("document", (state) => {
    const active = get().activeDoc;
    if (isStale(state, turn) || !active || state.owner?.kind !== active.kind || state.owner.id !== active.id) return;
    const doc = state.doc as DocResponse | null;
    const orgId = doc?.orgId || active.orgId;
    set({ doc, loadingDoc: state.loading, ...(orgId === active.orgId ? {} : { activeDoc: { ...active, orgId } }) });
  });
}
