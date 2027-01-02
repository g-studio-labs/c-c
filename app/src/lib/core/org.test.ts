import { beforeEach, describe, expect, it, vi } from "vitest";

/** What a refusal of the core becomes for a screen: an error with its `code`,
 *  which is what it decides by, and the phrase there is to read. */
const { asking } = vi.hoisted(() => ({ asking: vi.fn() }));
vi.mock("@/lib/core/bridge", () => ({ core: { org: { ask: asking, lookAt: vi.fn(async () => {}) } } }));

const { askOrg } = await import("./org");
const { useConnectionStore } = await import("@/store/connection.store");

const refusal = async (code: string, status: number, message = "As the server says it") => {
  asking.mockRejectedValue({ code, status, message });
  return askOrg({ ask: "loadOrgs" }).then(
    () => expect.fail("it was not refused"),
    (error: Error & { code: string }) => error,
  );
};

const markOk = vi.fn();
const markFail = vi.fn();
beforeEach(() => {
  asking.mockReset();
  markOk.mockReset();
  markFail.mockReset();
  useConnectionStore.setState({ markOk, markFail });
});

describe("a refusal of the core", () => {
  // Breakage: either one told with a phrase of the server instead of its code,
  // which is what whoever shows it looks up.
  it("keeps the code as the message without network or without a session", async () => {
    for (const [code, status] of [["network-error", 0], ["session-expired", 401]] as const) {
      const error = await refusal(code, status);
      expect(error).toBeInstanceOf(Error);
      expect([error.message, error.code]).toEqual([code, code]);
    }
  });

  it("is told by its phrase, or by the one of the server when nobody knows it", async () => {
    expect((await refusal("org:skills.errReservedSlug", 0)).message).not.toContain("errReservedSlug");
    const unknown = await refusal("made-up-code", 409);
    expect([unknown.message, unknown.code]).toEqual(["As the server says it", "made-up-code"]);
  });

  // Breakage: a refusal of the server passing for a cut connection, or a cut
  // one not being told.
  it("only counts as a broken link without network or with the server down", async () => {
    await refusal("network-error", 0);
    expect(markFail).toHaveBeenCalledTimes(1);
    await refusal("db-down", 503);
    expect(markFail).toHaveBeenCalledTimes(2);
    expect(markOk).not.toHaveBeenCalled();
    await refusal("forbidden", 403);
    expect(markOk).toHaveBeenCalledTimes(1);
    expect(markFail).toHaveBeenCalledTimes(2);
  });
});
