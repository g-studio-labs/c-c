import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";

import { answerLibrary, asksOf } from "@/test-library";

const { state } = vi.hoisted(() => ({
  state: { current: {} as Record<string, unknown> },
}));

const openPage = vi.fn(async () => {});
const openDoc = vi.fn(async () => {});
const closePage = vi.fn();
const requestTab = vi.fn();
const closeTask = vi.fn();

vi.mock("@/lib/api", () => ({
  api: { get: vi.fn(), post: vi.fn(), patch: vi.fn(), delete: vi.fn() },
  apiUrl: (p: string) => p,
}));
vi.mock("@/lib/media", () => ({
  isPdfAttachment: () => false,
  linkClickAction: () => "edit",
  mediaSrc: (u?: string) => u,
  openAttachment: vi.fn(),
  attachmentPath: (u?: string) => u ?? null,
}));
vi.mock("@/store/tasks.store", () => ({
  useTasksStore: Object.assign(
    (sel: (s: Record<string, unknown>) => unknown) => sel(state.current),
    {
      getState: () => ({
        openTask: vi.fn(async () => {}),
        openDoc,
        activeDoc: null,
      }),
    },
  ),
}));
vi.mock("@/store/doc-pages.store", () => ({
  useDocPages: {
    getState: () => ({ openPage, closePage, requestTab }),
  },
}));
vi.mock("@/store/auth.store", () => {
  const authState = { session: { id: "u-1" }, accessToken: "tok" };
  return {
    useAuthStore: Object.assign((sel: (s: typeof authState) => unknown) => sel(authState), {
      getState: () => authState,
      subscribe: () => () => {},
    }),
  };
});
vi.mock("@/components/markdown/MarkdownEditor", () => ({
  default: ({
    placeholder,
    docLinks,
    onChange,
    value,
  }: {
    placeholder?: string;
    docLinks?: (q: string) => Promise<{ href: string; title: string; where?: string }[]>;
    onChange: (v: string) => void;
    value: string;
  }) => (
    <div data-testid={placeholder ? "comment-editor" : "desc-editor"} data-has-doc-links={docLinks ? "true" : "false"}>
      <textarea
        aria-label={placeholder ? "comment-input" : "desc-input"}
        value={value}
        onChange={async (e) => {
          const val = e.target.value;
          onChange(val);
          if (docLinks && val.includes("[[")) {
            const q = val.split("[[").pop() ?? "";
            const hits = await docLinks(q);
            if (hits[0]) {
              onChange(`[${hits[0].title}](${hits[0].href})`);
            }
          }
        }}
      />
    </div>
  ),
}));
vi.mock("@/components/UserPicker", () => ({ default: () => null }));
vi.mock("@/components/ConfirmDialog", () => ({ useConfirm: () => async () => true }));
vi.mock("@/components/PromptDialog", () => ({ usePrompt: () => async () => "" }));

const { default: TaskDetailDrawer } = await import("@/components/TaskDetailDrawer");
const { useOrgsStore } = await import("@/store/orgs.store");

const PAGE_ID = "22222222-2222-2222-2222-222222222222";
const FOREIGN_PAGE_ID = "99999999-9999-9999-9999-999999999999";

function mountTask(taskOverrides: Record<string, unknown> = {}, detailOverrides: Record<string, unknown> = {}) {
  state.current = {
    openTaskId: "t-1",
    detail: {
      task: {
        id: "t-1",
        seq: 8,
        title: "Deploy check",
        description: `See [Old Name](/tasks?doc=space:sp-1&page=${PAGE_ID}) and [Foreign](/tasks?doc=space:sp-9&page=${FOREIGN_PAGE_ID})`,
        priority: "normal",
        status: "pending",
        listId: "li-1",
        orgId: "o-1",
        visibility: "internal",
        createdAt: new Date().toISOString(),
        updatedAt: new Date().toISOString(),
        ...taskOverrides,
      },
      attachments: [],
      comments: [
        {
          id: "c-1",
          authorUserId: "u-1",
          authorName: "Alice",
          visibility: "internal",
          kind: "user",
          body: `Thread note: [Stale Title](/tasks?doc=space:sp-1&page=${PAGE_ID})`,
          attachments: [],
          createdAt: new Date().toISOString(),
          updatedAt: new Date().toISOString(),
        },
      ],
      subtasks: [],
      tags: [],
      assignees: [],
      listName: "tasks",
      spaceName: "cac",
      ref: "cc-8",
      status: { id: "li-1/pending", name: "Open", kind: "open", color: "#888", listId: "li-1" },
      pages: [
        {
          pageId: PAGE_ID,
          title: "Live Renamed Runbook",
          ownerKind: "space",
          ownerId: "sp-1",
          path: "Platform › Guides",
          url: `/tasks?doc=space:sp-1&page=${PAGE_ID}`,
        },
      ],
      ...detailOverrides,
    },
    loadingDetail: false,
    detailError: null,
    closeTask,
    updateTask: vi.fn(async () => {}),
    deleteTask: vi.fn(),
    addComment: vi.fn(async () => {}),
    editComment: vi.fn(async () => {}),
    deleteComment: vi.fn(),
    uploadAttachment: vi.fn(),
    deleteAttachment: vi.fn(),
    createTag: vi.fn(),
    tags: [],
    statusesOf: async () => [],
    createSubtask: vi.fn(),
    openTask: vi.fn(async () => {}),
    refreshOpenTask: vi.fn(),
    tree: [],
  };
  return render(<TaskDetailDrawer />);
}

beforeEach(() => {
  cleanup();
  answerLibrary();
  openPage.mockClear();
  openDoc.mockClear();
  closeTask.mockClear();
  useOrgsStore.setState({ currentOrgId: "o-1" });
});
afterEach(cleanup);

describe("TaskDetailDrawer doc page links", () => {
  it("renders linked doc pages as chips with live renamed title and breadcrumb tooltip, and opens on click", async () => {
    mountTask();
    const chips = document.querySelectorAll('a[data-doc-page-chip="true"]');
    expect(chips).toHaveLength(2);
    for (const chip of chips) {
      expect(chip.textContent).toBe("Live Renamed Runbook");
      expect(chip.getAttribute("title")).toBe("Platform › Guides › Live Renamed Runbook");
    }
    // Cross-org page URL is NOT rendered as a resolved chip.
    expect(document.querySelector(`a[data-page-id="${FOREIGN_PAGE_ID}"]`)).toBeNull();
    expect(screen.getByText("Foreign").closest("a")?.getAttribute("data-doc-page-chip")).toBeNull();

    // Clicking a chip opens the doc page and begins closing the task drawer.
    fireEvent.click(chips[0]);
    expect(openPage).toHaveBeenCalledWith({ kind: "space", id: "sp-1" }, PAGE_ID);
    expect(openDoc).toHaveBeenCalledWith("space", "sp-1", "");
    await vi.waitFor(() => {
      expect(closeTask).toHaveBeenCalled();
    });
  });

  it("queries org-scoped doc pages when typing [[ in description and comment editors", async () => {
    answerLibrary(() => ({
      value: [
        {
          id: PAGE_ID,
          title: "Live Renamed Runbook",
          ownerName: "Platform",
          path: "Platform › Guides",
          url: `/tasks?doc=space:sp-1&page=${PAGE_ID}`,
        },
      ],
    }));
    mountTask();

    // Comment editor has docLinks enabled on internal tasks.
    const commentEditor = screen.getByTestId("comment-editor");
    expect(commentEditor.getAttribute("data-has-doc-links")).toBe("true");
    fireEvent.change(screen.getByLabelText("comment-input"), { target: { value: "[[Live" } });
    await vi.waitFor(() => {
      expect(asksOf("findDocPages")).toContainEqual({ orgId: "o-1", query: "Live" });
    });

    // Description editor also has docLinks enabled on internal tasks.
    fireEvent.click(screen.getAllByText("Edit")[0]);
    const descEditor = screen.getByTestId("desc-editor");
    expect(descEditor.getAttribute("data-has-doc-links")).toBe("true");
  });

  it("disables doc-page picker on client-visible description and public comments, allows on internal notes", () => {
    mountTask({ projectId: "proj-1", visibility: "public" });

    // Public comment composer disables [[ picker.
    expect(screen.getByTestId("comment-editor").getAttribute("data-has-doc-links")).toBe("false");

    // Switching to internal note enables [[ picker.
    fireEvent.click(screen.getByText("The client reads this"));
    expect(screen.getByTestId("comment-editor").getAttribute("data-has-doc-links")).toBe("true");

    // Description editor on a client-visible task disables [[ picker.
    fireEvent.click(screen.getAllByText("Edit")[0]);
    expect(screen.getByTestId("desc-editor").getAttribute("data-has-doc-links")).toBe("false");
  });
});
