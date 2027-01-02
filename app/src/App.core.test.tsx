import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";

/**
 * What a person sees while the core comes, and if it does not. Breakages it
 * catches: a blank page when the .wasm fails; the login shown for an instant
 * to someone who is in; a public page that waits for the core.
 */
vi.stubEnv("VITE_TARGET", "web");
vi.mock("@/pages/SharedDoc", () => ({ default: () => <p>the shared page</p> }));
vi.mock("@/pages/Login", () => ({ default: () => <p>the login</p> }));

// Every page of the app is read here once: inside the first test, reading them
// was most of its time and ran it out on a busy machine.
await import("@/App");

let answers: Record<string, unknown>;
async function open(path: string) {
  const { default: App } = await import("@/App");
  window.history.pushState({}, "", path);
  render(<App />);
}

beforeEach(async () => {
  vi.resetModules();
  ({ answers } = await import("@/test-core"));
});
afterEach(cleanup);

describe("while the core is not there", () => {
  it("the login waits for it", async () => {
    await open("/login");
    expect(screen.queryByText("the login")).toBeNull();
    expect(screen.getByRole("status")).toBeTruthy();
    expect(await screen.findByText("the login")).toBeTruthy();
  });

  it("if it does not load it says so, with a way to try again", async () => {
    answers.load = new Error("404");
    await open("/my-work");
    const notice = await screen.findByRole("alert");
    expect(notice.querySelector("button")).toBeTruthy();
    expect(screen.queryByText("the login")).toBeNull();
  });

  it("a public page does not ask for it", async () => {
    answers.load = new Error("404");
    await open("/shared#x");
    expect(await screen.findByText("the shared page")).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
