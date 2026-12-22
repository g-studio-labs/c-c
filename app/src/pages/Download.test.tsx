import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

vi.mock("@/lib/app-downloads", async (real) => ({
  ...(await real<typeof import("@/lib/app-downloads")>()),
  fetchLatestDownloads: () => new Promise(() => {}),
}));

async function open() {
  vi.resetModules();
  const { default: Download } = await import("./Download");
  render(
    <MemoryRouter>
      <Download />
    </MemoryRouter>,
  );
}

beforeEach(() => localStorage.clear());
afterEach(cleanup);

/** Una página pública no arranca el core, que es quien dice quién está dentro. */
describe("the button under the downloads", () => {
  it("takes someone who is in back to cac", async () => {
    localStorage.setItem(
      "cac-auth",
      JSON.stringify({ state: { session: { id: "u1", username: "ana" }, accessToken: "a", refreshToken: "r" }, version: 0 }),
    );
    await open();
    expect(screen.getByRole("button", { name: "Back to cac" })).toBeTruthy();
  });

  it("takes anyone else to sign in", async () => {
    await open();
    expect(screen.getByRole("button", { name: "Go to sign in" })).toBeTruthy();
  });
});
