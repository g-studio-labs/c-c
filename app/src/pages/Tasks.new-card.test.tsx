import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

/** «+ tarea» al pie de una columna pregunta quién la ve, esté donde esté la lista. */

const { api } = vi.hoisted(() => ({
  api: { get: vi.fn(), post: vi.fn(), patch: vi.fn(), delete: vi.fn(), postForm: vi.fn() },
}));
vi.mock("@/lib/api", () => ({ api, apiUrl: (p: string) => `http://localhost${p}` }));
vi.mock("@/components/ItemCalendar", () => ({ default: () => null }));

const { default: Tasks } = await import("./Tasks");
const { useTasksStore } = await import("@/store/tasks.store");
const { useOrgsStore } = await import("@/store/orgs.store");
const { PromptProvider } = await import("@/components/PromptDialog");
const { ConfirmProvider } = await import("@/components/ConfirmDialog");

const tree = [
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
];

const createTask = vi.fn();

beforeEach(() => {
  createTask.mockResolvedValue(undefined);
  api.get.mockReturnValue(new Promise(() => {}));
  useOrgsStore.setState({ currentOrgId: "org-1" });
  useTasksStore.setState({
    activeDoc: null,
    activeListId: "li-nested",
    boardView: "board",
    tree,
    createTask,
    board: { list: { id: "li-nested", name: "Apps" }, statuses: [{ id: "st-1", name: "Open", color: "#888", status: "open" }], tasks: [] },
  } as never);
});
afterEach(cleanup);

const screenOf = () =>
  render(
    <ConfirmProvider>
      <PromptProvider>
        <MemoryRouter initialEntries={["/tasks"]}>
          <Tasks />
        </MemoryRouter>
      </PromptProvider>
    </ConfirmProvider>,
  );
describe("a new card from the foot of a column", () => {
  it("asks who sees it for a list two folders down", async () => {
    screenOf();
    fireEvent.click(screen.getByRole("button", { name: /add task/i }));
    fireEvent.change(await screen.findByRole("textbox", { name: /title|task/i }), { target: { value: "Something" } });
    fireEvent.click(screen.getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Can the client see this?")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Internal" }));
    await waitFor(() => expect(createTask).toHaveBeenCalledWith("Something", "st-1", "internal"));
  });

  it("asks too when the tree has not arrived", async () => {
    useTasksStore.setState({ tree: [] } as never);
    screenOf();
    fireEvent.click(screen.getByRole("button", { name: /add task/i }));
    fireEvent.change(await screen.findByRole("textbox", { name: /title|task/i }), { target: { value: "Something" } });
    fireEvent.click(screen.getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Can the client see this?")).toBeTruthy();
    expect(createTask).not.toHaveBeenCalled();
  });
});
