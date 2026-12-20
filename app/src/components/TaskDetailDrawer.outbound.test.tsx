import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";

const openExternal = vi.fn(async () => {});
const { tasksState } = vi.hoisted(() => ({ tasksState: { current: {} as Record<string, unknown> } }));

vi.mock("@/lib/platform", async () => {
  const actual = await vi.importActual<typeof import("@/lib/platform")>("@/lib/platform");
  return { ...actual, openExternal };
});
vi.mock("@/lib/media", () => ({
  isPdfAttachment: () => false,
  linkClickAction: () => "edit",
  mediaSrc: (u?: string) => u,
  openAttachment: vi.fn(),
  attachmentPath: (u?: string) => u ?? null,
}));
vi.mock("@/store/tasks.store", () => ({
  useTasksStore: (sel: (s: Record<string, unknown>) => unknown) => sel(tasksState.current),
}));
vi.mock("@/store/auth.store", () => {
  const authState = { session: { id: "u-1" }, accessToken: "t" };
  return {
    useAuthStore: Object.assign((sel: (s: typeof authState) => unknown) => sel(authState), {
      getState: () => authState,
      subscribe: () => () => {},
    }),
  };
});
vi.mock("@/components/markdown/MarkdownEditor", () => ({ default: () => null }));
vi.mock("@/components/markdown/Markdown", () => ({ default: ({ children }: { children: string }) => <p>{children}</p> }));
vi.mock("@/components/UserPicker", () => ({ default: () => null }));
vi.mock("@/components/ConfirmDialog", () => ({ useConfirm: () => async () => true }));
vi.mock("@/components/PromptDialog", () => ({ usePrompt: () => async () => "" }));

const { default: TaskDetailDrawer } = await import("@/components/TaskDetailDrawer");
const { useOrgsStore } = await import("@/store/orgs.store");

function mountDetail(outboundMessages?: unknown[]) {
  tasksState.current = {
    openTaskId: "t-1",
    detail: {
      task: {
        id: "t-1", seq: 505, title: "Outbound messages", description: "Body",
        priority: "normal", status: "in_progress", listId: "li-1", orgId: "o-1",
        createdAt: "2026-12-19T10:00:00Z", updatedAt: "2026-12-19T10:00:00Z",
      },
      attachments: [], comments: [], subtasks: [], tags: [], assignees: [],
      listName: "tasks", spaceName: "Command and control", ref: "command-and-control-505",
      status: { id: "li-1/in_progress", name: "In progress", kind: "active", color: "#888", listId: "li-1" },
      ...(outboundMessages !== undefined ? { outboundMessages } : {}),
    },
    loadingDetail: false, detailError: null,
    closeTask: () => {}, updateTask: vi.fn(), deleteTask: vi.fn(), addComment: vi.fn(),
    editComment: vi.fn(), deleteComment: vi.fn(), uploadAttachment: vi.fn(),
    deleteAttachment: vi.fn(), createTag: vi.fn(), tags: [], statusesOf: async () => [],
    createSubtask: vi.fn(), openTask: vi.fn(), refreshOpenTask: vi.fn(), tree: [],
  };
  return render(<TaskDetailDrawer />);
}

beforeEach(() => {
  useOrgsStore.setState({ currentOrgId: "o-1" });
  openExternal.mockClear();
  cleanup();
});
afterEach(cleanup);

describe("outbound messages on task detail", () => {
  it("hides the outbound section when there are none", () => {
    mountDetail([]);
    expect(screen.queryByTestId("task-outbound-messages")).toBeNull();
  });

  it("shows exact text, destination, approver and sent link (or pending) for multiple drafts", () => {
    mountDetail([
      {
        requestCode: "req-aaaaaa",
        destination: "Basecamp thread",
        destinationUrl: "https://3.basecamp.com/1/buckets/2/messages/5",
        finalText: "Exact approved text A",
        edited: true,
        approvedBy: "Bea Gil",
        approvedAt: "2026-12-19T16:00:00Z",
        sentUrl: "https://3.basecamp.com/1/buckets/2/messages/5#__recording_99",
        sentAt: "2026-12-19T16:10:00Z",
      },
      {
        requestCode: "req-bbbbbb",
        destination: "Slack #ops",
        finalText: "Exact approved text B",
        edited: false,
        approvedBy: "Ana Ruiz",
        approvedAt: "2026-12-19T16:20:00Z",
      },
    ]);

    const section = screen.getByTestId("task-outbound-messages");
    expect(section).toBeTruthy();
    expect(screen.getByText("req-aaaaaa")).toBeTruthy();
    expect(screen.getByText("req-bbbbbb")).toBeTruthy();
    expect(screen.getByText("Exact approved text A")).toBeTruthy();
    expect(screen.getByText("Exact approved text B")).toBeTruthy();
    expect(screen.getByText(/Bea Gil/)).toBeTruthy();
    expect(screen.getByText(/Ana Ruiz/)).toBeTruthy();
    expect(screen.getByText("Approved, pending send")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Basecamp thread" }));
    expect(openExternal).toHaveBeenCalledWith("https://3.basecamp.com/1/buckets/2/messages/5");

    fireEvent.click(screen.getByRole("button", { name: "See sent message" }));
    expect(openExternal).toHaveBeenCalledWith("https://3.basecamp.com/1/buckets/2/messages/5#__recording_99");
  });

  it("refuses javascript: and data: URLs in destinationUrl and sentUrl", () => {
    mountDetail([
      {
        requestCode: "req-js1111",
        destination: "Unsafe Basecamp",
        destinationUrl: "javascript:alert(1)",
        finalText: "Approved text 1",
        approvedBy: "Bea Gil",
        sentUrl: "data:text/html,<script>alert(1)</script>",
      },
      {
        requestCode: "req-data22",
        destination: "Unsafe Slack",
        destinationUrl: "data:text/html,<script>alert(2)</script>",
        finalText: "Approved text 2",
        approvedBy: "Ana Ruiz",
        sentUrl: "javascript:alert(2)",
      },
    ]);

    expect(screen.getByText("Unsafe Basecamp").tagName).toBe("SPAN");
    expect(screen.getByText("Unsafe Slack").tagName).toBe("SPAN");
    expect(screen.queryByRole("button", { name: "Unsafe Basecamp" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Unsafe Slack" })).toBeNull();
    expect(screen.queryByRole("button", { name: "See sent message" })).toBeNull();
    expect(screen.getAllByText("Approved, pending send")).toHaveLength(2);

    fireEvent.click(screen.getByText("Unsafe Basecamp"));
    fireEvent.click(screen.getByText("Unsafe Slack"));
    expect(openExternal).not.toHaveBeenCalled();
  });
});
