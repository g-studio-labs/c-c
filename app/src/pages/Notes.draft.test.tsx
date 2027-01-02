import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";

import { answerLibrary, asksOf } from "@/test-library";

/**
 * What is being written in a note, seen from its editor. What is kept and sent
 * later is the core's (`core/tests/library.rs`).
 *
 * Breakages it catches: a save that does not say which version it came out of
 * (a copy read offline would wipe out what changed since); a fresher version
 * that replaces what someone is writing, or that is not shown to who was only
 * reading; the last words lost, or sent to the next note, on leaving; what
 * someone has just deleted coming back with the save that carried it.
 *
 * Reading the version when the save goes out instead of when it is written is
 * an equivalent breakage: the pane sends what is left before changing notes.
 */
vi.mock("@/components/markdown/MarkdownEditor", () => ({
  default: ({ value, onChange }: { value: string; onChange: (v: string) => void }) => (
    <textarea aria-label="editor" value={value} onChange={(e) => onChange(e.target.value)} />
  ),
}));

const { MemoryRouter, Route, Routes, useNavigate } = await import("react-router-dom");
const { default: Notes } = await import("./Notes");
const { useNotesStore } = await import("@/store/notes.store");
const { core } = await import("@/lib/core/bridge");
const { ConfirmProvider } = await import("@/components/ConfirmDialog");
const { PromptProvider } = await import("@/components/PromptDialog");

const detail = (id: string, body: string, bodyHash: string) =>
  ({ note: { id, title: id, body, bodyHash, favorite: false, position: 0 }, attachments: [], breadcrumb: [] }) as never;
const shows = (id: string, body: string, hash: string) =>
  act(async () => useNotesStore.setState({ activeId: id, detail: detail(id, body, hash), loadingDetail: false }));
const editor = () => screen.getByLabelText("editor") as HTMLTextAreaElement;
const write = (value: string) => fireEvent.change(editor(), { target: { value } });

let go: (to: string) => void = () => {};
function Way() {
  go = useNavigate() as never;
  return null;
}

async function open() {
  render(
    <ConfirmProvider>
      <PromptProvider>
        <MemoryRouter initialEntries={["/notes/a"]}>
          <Way />
          <Routes>
            <Route path="/notes/:id" element={<Notes />} />
            <Route path="/" element={null} />
          </Routes>
        </MemoryRouter>
      </PromptProvider>
    </ConfirmProvider>,
  );
  await shows("a", "kept copy", "h1");
}

beforeEach(() => {
  vi.useFakeTimers();
  answerLibrary();
  useNotesStore.setState({ activeId: null, detail: null, tree: [] });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("the draft of a note", () => {
  it("takes a fresher version until someone writes, and says which one it came out of", async () => {
    await open();
    await shows("a", "fresh", "h2");
    expect(editor().value).toBe("fresh");
    write("fresh and mine");
    await shows("a", "from another device", "h3");
    expect(editor().value).toBe("fresh and mine");
    await act(() => vi.advanceTimersByTimeAsync(600));
    expect(asksOf("saveNote")).toEqual([{ id: "a", body: "fresh and mine", from: "h2" }]);
  });

  it("what was not sent yet goes to its own note on moving to another, and on leaving", async () => {
    await open();
    write("half a phra");
    await act(async () => go("/notes/b"));
    expect(asksOf("saveNote")).toEqual([{ id: "a", body: "half a phra", from: "h1" }]);
    await shows("b", "the other", "h9");
    expect(editor().value).toBe("the other");
    await shows("b", "the other, fresh", "h9");
    expect(editor().value).toBe("the other, fresh");
    write("the other, half");
    await act(async () => go("/"));
    expect(asksOf("saveNote")[1]).toEqual({ id: "b", body: "the other, half", from: "h9" });
  });

  /** A save of `a` that lands when the test says so. */
  function heldSave() {
    let land = () => {};
    const ask = core.library.ask;
    core.library.ask = async (asked) => {
      const answer = await ask(asked);
      if (asked.ask === "saveNote" && asksOf("saveNote").length === 1) await new Promise<void>((resolve) => (land = resolve));
      return answer;
    };
    return () => act(async () => land());
  }

  it("what is written while a save travels goes out with the version of its note, once, on moving to another", async () => {
    await open();
    const land = heldSave();
    write("kept copy, one");
    await act(() => vi.advanceTimersByTimeAsync(600));
    write("kept copy, one, two");
    await land();
    await act(async () => go("/notes/b"));
    await shows("b", "the other", "h9");
    await act(() => vi.advanceTimersByTimeAsync(600));
    expect(asksOf("saveNote")).toEqual([
      { id: "a", body: "kept copy, one", from: "h1" },
      { id: "a", body: "kept copy, one, two", from: "h1" },
    ]);
  });

  it("what has just gone out is not sent again on leaving", async () => {
    await open();
    const land = heldSave();
    write("kept copy, one");
    await act(() => vi.advanceTimersByTimeAsync(600));
    await act(async () => go("/"));
    await land();
    expect(asksOf("saveNote")).toHaveLength(1);
  });

  it("what is deleted while its save travels does not come back", async () => {
    await open();
    write("kept copyX");
    await act(() => vi.advanceTimersByTimeAsync(600));
    write("kept copy");
    await shows("a", "kept copyX", "h2");
    expect(editor().value).toBe("kept copy");
    await act(() => vi.advanceTimersByTimeAsync(600));
    expect(asksOf("saveNote")[1]).toMatchObject({ body: "kept copy" });
    await shows("a", "kept copy", "h3");
    await shows("a", "from another device", "h4");
    expect(editor().value).toBe("kept copy");
  });
});
