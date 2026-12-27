import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

// El portal del cliente: pinta lo que el servidor le da, busca, abre una ficha
// y responde. Nada más del armazón se carga aquí.
const { portal, orgs } = vi.hoisted(() => ({
  portal: {
    fetchClientSpaces: vi.fn(),
    fetchClientItems: vi.fn(),
    fetchClientItem: vi.fn(),
    fetchClientFile: vi.fn(),
    replyAsClient: vi.fn(),
  },
  orgs: { clientOnly: true, fetchOrgs: vi.fn(), reset: vi.fn() },
}));
vi.mock("@/lib/client-portal", () => portal);
vi.mock("@/store/orgs.store", () => ({
  useOrgsStore: Object.assign((sel: (s: typeof orgs) => unknown) => sel(orgs), { getState: () => orgs }),
}));
vi.mock("@/components/markdown/Markdown", () => ({ default: ({ children }: { children: string }) => <p>{children}</p> }));

const { default: ClientPortal } = await import("./ClientPortal");

const item = { id: "i1", folio: "AC-1", title: "Broken form", status: "in_progress", createdAt: "2026-01-05T10:00:00Z", updatedAt: "2026-01-05T10:00:00Z" };
const detail = {
  ...item,
  description: "It fails on submit",
  images: [],
  comments: [{ id: "c1", author: "team", authorName: "Sam", mine: false, body: "Looking at it", createdAt: item.createdAt, images: [] }],
};
const mount = () => render(<MemoryRouter><ClientPortal /></MemoryRouter>);

beforeEach(() => {
  orgs.clientOnly = true;
  orgs.fetchOrgs.mockResolvedValue(undefined);
  portal.fetchClientSpaces.mockResolvedValue([{ id: "s1", name: "Website", color: "", orgName: "Acme" }]);
  portal.fetchClientItems.mockResolvedValue({ items: [item], total: 1 });
  portal.fetchClientItem.mockResolvedValue(detail);
  portal.replyAsClient.mockResolvedValue({
    ...detail,
    comments: [...detail.comments, { id: "c2", author: "client", mine: true, body: "Thanks", createdAt: item.createdAt, images: [] }],
  });
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("client portal", () => {
  it("lists, searches, opens an item and replies", async () => {
    mount();
    fireEvent.click(await screen.findByText("Broken form"));
    expect(await screen.findByText("It fails on submit")).toBeTruthy();
    expect(screen.getByText("Sam")).toBeTruthy();

    const send = screen.getByRole("button", { name: "Send" }) as HTMLButtonElement;
    expect(send.disabled).toBe(true);
    fireEvent.change(screen.getByLabelText("Write a reply"), { target: { value: " Thanks " } });
    fireEvent.click(send);
    await waitFor(() => expect(portal.replyAsClient).toHaveBeenCalledWith("s1", "i1", "Thanks", []));
    expect(await screen.findByText("You")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: /Back/ }));
    fireEvent.change(screen.getByLabelText("Search"), { target: { value: "form" } });
    await waitFor(() => expect(portal.fetchClientItems).toHaveBeenCalledWith("s1", "form"));
  });

  it("offers the team app only to someone who also has one", async () => {
    mount();
    await screen.findByText("Broken form");
    expect(screen.queryByText("Back to cac")).toBeNull();
    cleanup();
    orgs.clientOnly = false;
    mount();
    expect(await screen.findByText("Back to cac")).toBeTruthy();
  });

  it("says so when nothing is assigned", async () => {
    portal.fetchClientSpaces.mockResolvedValue([]);
    mount();
    expect(await screen.findByText("You don't have any space assigned.")).toBeTruthy();
  });
});
