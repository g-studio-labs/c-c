import { beforeEach, expect, it, vi } from "vitest";

const error = vi.hoisted(() => vi.fn());
vi.mock("sonner", () => ({ toast: { error } }));

const { watchForBreakage } = await import("./broken");

const breaks = (reason: unknown) => window.dispatchEvent(Object.assign(new Event("unhandledrejection"), { reason }));

beforeEach(() => error.mockClear());

it("a broken core is told once, and gives back the turn the other tabs wait for", () => {
  const giveBackTurn = vi.fn(() => {
    throw new WebAssembly.RuntimeError("unreachable");
  });
  watchForBreakage(giveBackTurn);

  breaks(new Error("network-error"));
  expect(error).not.toHaveBeenCalled();

  breaks(new WebAssembly.RuntimeError("unreachable"));
  window.dispatchEvent(new ErrorEvent("error", { error: new WebAssembly.RuntimeError("unreachable") }));
  expect(giveBackTurn).toHaveBeenCalledTimes(1);
  expect(error).toHaveBeenCalledTimes(1);
  expect(error.mock.calls[0][1]).toMatchObject({ duration: Infinity, action: { label: expect.any(String) } });
});
