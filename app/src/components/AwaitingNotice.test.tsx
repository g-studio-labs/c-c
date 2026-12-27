import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";

const { api } = vi.hoisted(() => ({ api: { get: vi.fn() } }));
vi.mock("@/lib/api", () => ({ api }));

const { default: AwaitingNotice } = await import("./AwaitingNotice");

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("awaiting notice", () => {
  it("says why nothing shows yet", async () => {
    api.get.mockResolvedValue({ data: { waiting: true, email: "pat@example.com", canEmail: true } });
    render(<AwaitingNotice />);
    expect((await screen.findByRole("status")).textContent).toContain("pat@example.com isn't confirmed yet");
  });

  it("says so when the server cannot send email", async () => {
    api.get.mockResolvedValue({ data: { waiting: true, email: "pat@example.com", canEmail: false } });
    render(<AwaitingNotice />);
    expect((await screen.findByRole("status")).textContent).toContain("can't send email");
  });

  it("is silent otherwise", async () => {
    api.get.mockResolvedValue({ data: { waiting: false, canEmail: true } });
    render(<AwaitingNotice />);
    await waitFor(() => expect(api.get).toHaveBeenCalled());
    expect(screen.queryByRole("status")).toBeNull();
  });
});
