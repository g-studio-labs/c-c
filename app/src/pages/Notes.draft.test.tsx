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
 * reading; the last words lost, or sent to the next note, on leaving.
 */
vi.mock("@/components/markdown/MarkdownEditor", () => ({
  default: ({ value, onChange }: { value: string; onChange: (v: string) => void }) => (
    <textarea aria-label="editor" value={value} onChange={(e) => onChange(e.target.value)} />
  ),
}));

const { MemoryRouter, Route, Routes, useNavigate } = await import("react-router-dom");
const { default: Notes } = await import("./Notes");
const { useNotesStore } = await import("@/store/notes.store");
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
    write("the other, half");
    await act(async () => go("/"));
    expect(asksOf("saveNote")[1]).toEqual({ id: "b", body: "the other, half", from: "h9" });
  });
});
