import { forwardRef, useImperativeHandle } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

/** Crear una tarea desde un mensaje, con la lista abierta dos carpetas adentro. */

const ME = "11111111-1111-4111-8111-111111111111";
const BEA = "22222222-2222-4222-8222-222222222222";

const { post, confirm, createTask } = vi.hoisted(() => ({
  post: vi.fn(),
  confirm: vi.fn(),
  createTask: vi.fn(),
}));
const { tree } = vi.hoisted(() => ({ tree: [
  {
    id: "sp-1",
    name: "Client",
    orgId: "org-1",
    color: "#888",
    projectId: "proj-1",
    lists: [],
    folders: [
      {
        id: "f-1",
        name: "One",
        lists: [],
        folders: [{ id: "f-2", name: "Two", folders: [], lists: [{ id: "li-nested", name: "Apps", taskCount: 0 }] }],
      },
    ],
  },
] }));


vi.mock("@/lib/api", () => ({
  api: { get: vi.fn().mockResolvedValue({ data: { items: [] } }), post: vi.fn(), patch: vi.fn(), delete: vi.fn(), postForm: vi.fn() },
  apiUrl: (p: string) => `http://localhost${p}`,
}));
vi.mock("@/store/auth.store", () => ({
  useAuthStore: Object.assign(
    (sel: (s: Record<string, unknown>) => unknown) => sel({ session: { id: ME } }),
    { getState: () => ({ accessToken: "t" }), subscribe: () => () => {} },
  ),
}));
const now = new Date().toISOString();
vi.mock("@/store/chat.store", () => ({
  useChatStore: (sel: (s: Record<string, unknown>) => unknown) =>
    sel({
      messages: [
        { id: "m-bea", authorUserId: BEA, authorName: "bea", kind: "user", body: "¿quién revisa el **PR**?", createdAt: now, updatedAt: "" },
        {
          id: "m-yo", authorUserId: ME, authorName: "yo", kind: "user", body: "yo lo reviso", createdAt: now, updatedAt: "",
          replyTo: { id: "m-bea", authorName: "bea", body: "¿quién revisa el **PR**?", gone: false },
        },
        {
          id: "m-ida", authorUserId: BEA, authorName: "bea", kind: "user", body: "contesto a algo que ya no está", createdAt: now, updatedAt: "",
          replyTo: { id: "m-x", authorName: "", body: "", gone: true },
        },
      ],
      loading: false, hasMore: false, loadingOlder: false, spaceId: "sp-1",
      following: [], fetch: vi.fn().mockResolvedValue(undefined),
      fetchOlder: vi.fn(), markRead: vi.fn(), post,
      fetchFollowing: vi.fn().mockResolvedValue(undefined), setFollowing: vi.fn(),
    }),
}));
vi.mock("@/store/tasks.store", () => ({
  useTasksStore: Object.assign(
    (sel: (s: Record<string, unknown>) => unknown) =>
      sel({ openTask: vi.fn(), openDoc: vi.fn(), activeListId: "li-nested", tree, createTask }),
    { getState: () => ({ board: null, activeListId: "li-nested", tree }) },
  ),
}));
vi.mock("@/store/people.store", () => ({
  usePeopleStore: Object.assign(
    (sel: (s: Record<string, unknown>) => unknown) => sel({ fetchPeople: vi.fn().mockResolvedValue(undefined) }),
    { getState: () => ({ current: () => [] }) },
  ),
}));
vi.mock("@/store/recordings.store", () => ({
  useRecordings: Object.assign(
    (sel: (s: Record<string, unknown>) => unknown) =>
      sel({ policy: {}, loadPolicy: vi.fn().mockResolvedValue(undefined), bySpace: {}, loading: {}, load: vi.fn() }),
    { getState: () => ({}) },
  ),
  mediaUrl: (id: string) => `http://localhost/media/${id}`,
}));
vi.mock("@/components/ConfirmDialog", () => ({ useConfirm: () => confirm }));
// El compositor, reducido a una caja: lo que se prueba es a dónde va lo escrito.
vi.mock("@/components/markdown/MarkdownEditor", () => ({
  default: forwardRef(function Box(
    p: { value: string; onChange: (v: string) => void; onSubmit?: () => void },
    ref,
  ) {
    useImperativeHandle(ref, () => ({ focus: () => {}, insertLink: () => {}, insertFiles: () => {} }));
    return (
      <textarea
        aria-label="composer"
        value={p.value}
        onChange={(e) => p.onChange(e.target.value)}
        onKeyDown={(e) => e.key === "Enter" && p.onSubmit?.()}
      />
    );
  }),
}));

const { default: ChannelView } = await import("@/components/chat/ChannelView");

beforeEach(() => {
  confirm.mockReset().mockResolvedValue(false);
  createTask.mockReset().mockResolvedValue(undefined);
});
afterEach(cleanup);

describe("a task from a message", () => {
  it("is offered for a list two folders down and asks who sees it", async () => {
    render(<ChannelView spaceId="sp-1" spaceName="Client" />);
    const row = document.querySelector('[data-msg-id="m-bea"]') as HTMLElement;
    fireEvent.click(row.querySelector('[aria-label="Message actions"]') as HTMLElement);
    await waitFor(() => expect(screen.getByRole("menu")).toBeTruthy());
    fireEvent.click(screen.getByText("Create a task"));
    await waitFor(() => expect(createTask).toHaveBeenCalled());
    expect(confirm).toHaveBeenCalled();
    expect(createTask.mock.calls[0][2]).toBe("internal");
  });
});
