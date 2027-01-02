import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { LibraryAnswer, LibraryChange, LibraryError } from "cac-web";

/**
 * Documents and notes, seen from the stores: they are the mirror of the core.
 * What is kept, sent and undone is tested there (`core/tests/library.rs`).
 *
 * Breakages it catches: an older state painted over a newer one; what was told
 * before opening something else closing it; a refusal that does not say what
 * `api` says; the notes of the old desktop lost, or given to nobody.
 */
const notes = (revision: number, more: object = {}, turn = 0) =>
  ({
    part: "notes",
    state: {
      revision, turn, tree: [], loadingTree: false, error: null, activeId: null, detail: null, loadingDetail: false,
      savedAt: null, pendingWrites: {}, conflictNotice: null, trash: [], loadingTrash: false, ...more,
    },
  }) as unknown as LibraryChange;
const row = (id: string) => ({ id, title: id, updatedAt: "" });
const answer = (more: Partial<LibraryAnswer> = {}): LibraryAnswer => ({ value: null, error: null, reached: 200, state: [], ...more }) as LibraryAnswer;
const refused = (code: string, status: number, message = ""): Partial<LibraryAnswer> => ({
  error: { code, status, message } as LibraryError,
  reached: status,
});

async function page(answers: Record<string, unknown> = {}) {
  vi.resetModules();
  const fake = await import("@/test-core");
  Object.assign(fake.answers, { library: [], libraryAsk: answer() }, answers);
  const { core } = await import("@/lib/core/bridge");
  await core.init("");
  const library = await import("./library");
  const { useNotesStore } = await import("@/store/notes.store");
  const { useTasksStore } = await import("@/store/tasks.store");
  const { useConnectionStore } = await import("@/store/connection.store");
  await library.connectLibraryToCore();
  const say = (state: LibraryChange) => fake.say({ kind: "library", state } as never);
  return { ...fake, ...library, notes: useNotesStore, tasks: useTasksStore, connection: useConnectionStore, say };
}

beforeEach(() => localStorage.clear());
afterEach(() => vi.useRealTimers());

describe("the mirror", () => {
  it("starts with what the core had, and follows it", async () => {
    const { notes: store, say } = await page({ library: [notes(3, { tree: [row("a")] })] });
    expect(store.getState().tree).toMatchObject([{ id: "a" }]);
    say(notes(4, { tree: [row("a"), row("b")] }));
    expect(store.getState().tree).toHaveLength(2);
    say(notes(2, { tree: [] }));
    expect(store.getState().tree).toHaveLength(2);
  });

  it("what did not change is the same object", async () => {
    const { notes: store, say } = await page({ library: [notes(1, { tree: [row("a"), row("b")] })] });
    const before = store.getState().tree;
    say(notes(2, { tree: [row("a"), { ...row("b"), title: "other" }] }));
    expect(store.getState().tree[0]).toBe(before[0]);
    expect(store.getState().tree[1]).not.toBe(before[1]);
  });

  it("what was told before opening another note does not take it back", async () => {
    const { notes: store, say, nextTurn } = await page();
    const old = nextTurn();
    void store.getState().openNote("b");
    say(notes(5, { activeId: "a" }, old));
    expect(store.getState().activeId).toBe("b");
    say(notes(6, { activeId: "b", tree: [row("b")] }, nextTurn()));
    expect(store.getState().tree).toHaveLength(1);
  });

  it("only the document being looked at is painted, with the organization the server says", async () => {
    const { tasks, say } = await page();
    const told = (revision: number, id: string) =>
      say({ part: "document", state: { revision, turn: 0, owner: { kind: "list", id }, doc: { orgId: "o2", tabs: [] }, loading: false } } as never);
    tasks.setState({ activeDoc: { kind: "list", id: "l1", name: "L", orgId: "o1" }, doc: null });
    told(1, "l9");
    expect(tasks.getState().doc).toBeNull();
    told(2, "l1");
    expect(tasks.getState().activeDoc?.orgId).toBe("o2");
    expect(tasks.getState().doc).toMatchObject({ orgId: "o2" });
  });
});

describe("what it answers", () => {
  it("the state it left is painted before whoever asked goes on", async () => {
    const { notes: store } = await page({ libraryAsk: answer({ state: [notes(9, { tree: [row("a")] })] }) });
    await store.getState().fetchTree();
    expect(store.getState().tree).toHaveLength(1);
  });

  it("a refusal keeps its code and says the phrase of the catalogue", async () => {
    const { askLibrary, connection } = await page({ libraryAsk: answer(refused("doc-conflict", 409, "someone wrote")) });
    const error = await askLibrary({ ask: "drainNotes" }).catch((e) => e);
    expect(error.code).toBe("doc-conflict");
    expect(error.message).not.toBe("doc-conflict");
    expect(connection.getState().failures).toBe(0);
  });

  it("without a server it says so, and the connection hears of it", async () => {
    const { askLibrary, connection } = await page({ libraryAsk: answer(refused("network-error", 0)) });
    await expect(askLibrary({ ask: "drainNotes" })).rejects.toThrow("network-error");
    expect(connection.getState().lastError).toBe("Can't reach the server");
    const down = await page({ libraryAsk: answer(refused("internal", 503)) });
    await down.askLibrary({ ask: "drainNotes" }).catch(() => {});
    expect(down.connection.getState().lastError).toBe("Server error (503)");
  });

  it("a search that comes late does not replace the one being looked at", async () => {
    const late: Record<string, (found: LibraryAnswer) => void> = {};
    const { notes: store } = await page({
      libraryAsk: (ask: { query: string }) => new Promise((resolve) => (late[ask.query] = resolve)),
    });
    const [first, second] = [store.getState().search("ca"), store.getState().search("cac")];
    await vi.waitFor(() => expect(Object.keys(late)).toHaveLength(2));
    late.cac(answer({ value: [{ id: "new" }] }));
    late.ca(answer({ value: [{ id: "old" }] }));
    await Promise.all([first, second]);
    expect(store.getState().searchResults).toEqual([{ id: "new" }]);
  });
});

describe("the notes the desktop kept in the page", () => {
  const kept = (version: number) =>
    localStorage.setItem("cac-notes", JSON.stringify({ state: { tree: [], detail: { old: true }, pendingWrites: { n: { body: "x" } } }, version }));

  async function desktop(session: object | null, error: LibraryError | null = null, later: LibraryError | null = error) {
    vi.resetModules();
    const { core } = await import("@/lib/core/bridge");
    const ask = vi.fn(async (_: object) => answer({ error: ask.mock.calls.length > 1 ? later : error }));
    core.library = { ask, state: async () => [], repoDocsChanged: async () => {}, adoptsNotes: true };
    (await import("@/store/auth.store")).useAuthStore.setState({ session } as never);
    await (await import("./library")).connectLibraryToCore();
    return ask;
  }

  it("are given to the core once, without a note of an older shape", async () => {
    kept(1);
    const ask = await desktop({ id: "u1" });
    expect(ask).toHaveBeenCalledWith({ ask: "adoptNotes", record: { tree: [], detail: null, pendingWrites: { n: { body: "x" } } } });
    expect(localStorage.getItem("cac-notes")).toBeNull();
    kept(2);
    expect((await desktop({ id: "u1" })).mock.calls[0][0]).toMatchObject({ record: { detail: { old: true } } });
  });

  it("wait if there is nobody in, or if the core could not take them", async () => {
    kept(2);
    expect(await desktop(null)).not.toHaveBeenCalled();
    await desktop({ id: "u1" }, { code: "storage", status: 0, message: "" });
    expect(localStorage.getItem("cac-notes")).not.toBeNull();
  });

  // The app may ask to sign in again right after updating: the notes written
  // in that run would leave the old ones for a start that no longer looks.
  it("are given as soon as someone comes in, and again if the core did not know them yet", async () => {
    kept(2);
    const ask = await desktop(null, { code: "session-expired", status: 401, message: "" }, null);
    const { useAuthStore } = await import("@/store/auth.store");
    useAuthStore.setState({ session: { id: "u1" } } as never);
    useAuthStore.setState({ session: { id: "u1" }, accessToken: "t" } as never);
    useAuthStore.setState({ session: { id: "u1" }, accessToken: "t1" } as never);
    await vi.waitFor(() => expect(localStorage.getItem("cac-notes")).toBeNull());
    expect(ask).toHaveBeenCalledTimes(2);
    useAuthStore.setState({ accessToken: "t2" } as never);
    await Promise.resolve();
    expect(ask).toHaveBeenCalledTimes(2);
  });
});
