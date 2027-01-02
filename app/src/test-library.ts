import type { LibraryAsk, LibraryChange, LibraryError } from "cac-web";

import { core } from "@/lib/core/bridge";

/**
 * Stands where the documents of the core go, for a screen: it remembers what it
 * was asked and answers what the test says. The rules are the core's and are
 * tested there (`core/tests/library.rs`).
 */
export const asks: LibraryAsk[] = [];

type Parts = { [C in LibraryChange as C["part"]]?: Partial<C["state"]> };
interface Answer extends Parts {
  value?: unknown;
  error?: LibraryError;
  reached?: number | null;
}

const BLANK = {
  notes: { tree: [], loadingTree: false, error: null, activeId: null, detail: null, loadingDetail: false, savedAt: null, pendingWrites: {}, conflictNotice: null, trash: [], loadingTrash: false },
  document: { owner: null, doc: null, loading: false },
  marks: { orgId: null, marks: {} },
  pages: { owner: null, tree: [], activePageId: null, view: null, loadingPage: false, trash: [], loadingTrash: false, pagesByOwner: {} },
  repo: { bySpace: {}, open: null, byUrl: {} },
};

let revision = 0;

/** The pieces named, each on top of what had been told of it. */
export function answerLibrary(answer: (ask: LibraryAsk) => Answer | undefined = () => undefined): void {
  asks.length = 0;
  const told: Record<string, object> = structuredClone(BLANK);
  core.library.ask = async (ask) => {
    asks.push(structuredClone(ask));
    const { value = null, error = null, reached = 200, ...parts } = answer(ask) ?? {};
    const state = Object.entries(parts).map(([part, change]) => {
      told[part] = { ...told[part], ...change, revision: ++revision, turn: 0 };
      return { part, state: structuredClone(told[part]) } as LibraryChange;
    });
    return { value, error, reached, state };
  };
}

export const refusal = (code: string, status = 409): LibraryError => ({ code, status, message: code });

/** What was asked of one kind, without the number that orders it. */
export const asksOf = (kind: LibraryAsk["ask"]) =>
  asks.filter(({ ask }) => ask === kind).map((asked) => Object.fromEntries(Object.entries(asked).filter(([key]) => key !== "turn" && key !== "ask")));
