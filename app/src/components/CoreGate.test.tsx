import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { useCoreStart } from "@/lib/core-session";
import CoreGate from "./CoreGate";

const { startCore } = vi.hoisted(() => ({ startCore: vi.fn(async () => {}) }));
vi.mock("@/lib/core-session", async () => {
  const { create } = await import("zustand");
  return { useCoreStart: create(() => ({ status: "failed" })), startCore };
});

afterEach(() => {
  cleanup();
  startCore.mockClear();
  vi.unstubAllGlobals();
});

/** «Check your connection» is no help to whoever has WebAssembly turned off. */
describe("the core did not start", () => {
  it("asks to look at the connection when the browser could have run it", () => {
    render(<CoreGate>inside</CoreGate>);
    expect(startCore).toHaveBeenCalled();
    expect(screen.getByRole("alert").textContent).toMatch(/connection/);
  });

  it("says that WebAssembly is off when it is", () => {
    vi.stubGlobal("WebAssembly", undefined);
    render(<CoreGate>inside</CoreGate>);
    expect(screen.getByRole("alert").textContent).toMatch(/WebAssembly/);
  });

  // An engine before Safari 17.4 corrupts the memory of the core: it must not
  // get to start, whatever its state says.
  it("does not start it in a browser that compiles it wrong", () => {
    vi.stubGlobal("Promise", new Proxy(Promise, { has: (target, key) => key !== "withResolvers" && key in target }));
    useCoreStart.setState({ status: "starting" });
    render(<CoreGate>inside</CoreGate>);
    expect(screen.getByRole("alert").textContent).toMatch(/Safari 17\.4/);
    expect(screen.queryByRole("button")).toBeNull();
    expect(startCore).not.toHaveBeenCalled();
  });
});
