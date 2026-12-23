import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";

/** The person's passkeys on their profile: what each action asks and sends. */
const { post, get, patch, create, assert } = vi.hoisted(() => ({
  post: vi.fn(),
  get: vi.fn(),
  patch: vi.fn(),
  create: vi.fn(),
  assert: vi.fn(),
}));
vi.mock("@/lib/api", async (original) => ({
  ...(await original<typeof import("@/lib/api")>()),
  api: { post, get, patch },
}));

const { PasskeysSection } = await import("./PasskeysSection");

const bytes = (...n: number[]) => new Uint8Array(n).buffer;
const attestation = {
  id: "AQI",
  rawId: bytes(1, 2),
  type: "public-key",
  response: { clientDataJSON: bytes(3), attestationObject: bytes(4), getTransports: () => ["internal"] },
  getClientExtensionResults: () => ({}),
};
const assertion = {
  ...attestation,
  response: { clientDataJSON: bytes(3), authenticatorData: bytes(4), signature: bytes(5), userHandle: null },
};
const registration = {
  ceremonyId: "r1",
  options: {
    publicKey: {
      challenge: "Bwg",
      user: { id: "CQ", name: "ana", displayName: "Ana" },
      excludeCredentials: [{ type: "public-key", id: "AQI" }],
    },
  },
};
const proof = { ceremonyId: "p1", options: { publicKey: { challenge: "Bwg", allowCredentials: [{ type: "public-key", id: "AQI" }] } } };
const mine = [{ id: "k1", name: "Laptop", createdAt: "2026-01-02T12:00:00Z" }];

beforeEach(() => {
  post.mockReset().mockImplementation(async (path: string) => ({
    success: true,
    data: path.endsWith("proof-options") ? proof : path.endsWith("passkeys/options") ? registration : {},
  }));
  get.mockReset().mockResolvedValue({ success: true, data: mine });
  patch.mockReset().mockResolvedValue({ success: true });
  create.mockReset().mockResolvedValue(attestation);
  assert.mockReset().mockResolvedValue(assertion);
  vi.stubGlobal("PublicKeyCredential", {});
  Object.defineProperty(navigator, "credentials", { configurable: true, value: { create, get: assert } });
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const dialog = () => within(screen.getByRole("dialog"));
const type = (label: string, value: string) =>
  fireEvent.change(dialog().getByLabelText(label), { target: { value } });
const open = async (name: RegExp) => {
  render(<PasskeysSection />);
  await screen.findByText("Laptop");
  fireEvent.click(screen.getByRole("button", { name }));
};

describe("my passkeys", () => {
  it("lists them with when they were used", async () => {
    render(<PasskeysSection />);
    await screen.findByText("Laptop");
    expect(screen.getByText(/Not used yet/)).toBeTruthy();
    expect(get).toHaveBeenCalledWith("/api/v1/auth/passkeys", true);
  });

  it("adds one after the password, under the name given", async () => {
    await open(/Add a passkey/);
    const submit = dialog().getByRole("button", { name: "Continue" }) as HTMLButtonElement;
    expect(submit.disabled).toBe(true);
    type("Name", " 1Password ");
    type("Your password", "secret-password");
    fireEvent.click(submit);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

    expect(post).toHaveBeenNthCalledWith(1, "/api/v1/auth/passkeys/options", { password: "secret-password" }, true);
    const asked = create.mock.calls[0][0].publicKey;
    expect(new Uint8Array(asked.user.id)).toEqual(new Uint8Array([9]));
    expect(new Uint8Array(asked.excludeCredentials[0].id)).toEqual(new Uint8Array([1, 2]));
    expect(post).toHaveBeenNthCalledWith(
      2,
      "/api/v1/auth/passkeys",
      {
        ceremonyId: "r1",
        name: "1Password",
        credential: {
          id: "AQI",
          rawId: "AQI",
          type: "public-key",
          response: { clientDataJSON: "Aw", attestationObject: "BA", transports: ["internal"] },
          clientExtensionResults: {},
        },
      },
      true,
    );
    expect(get).toHaveBeenCalledTimes(2);
  });

  it("removes one only after confirming with the password or a passkey", async () => {
    await open(/Remove Laptop/);
    expect(post).not.toHaveBeenCalled();
    fireEvent.click(dialog().getByRole("button", { name: /with a passkey/ }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(post).toHaveBeenLastCalledWith(
      "/api/v1/auth/passkeys/k1/remove",
      expect.objectContaining({ ceremonyId: "p1" }),
      true,
    );
  });

  it("keeps the dialog and says why when the proof is refused", async () => {
    await open(/Remove Laptop/);
    post.mockRejectedValue(Object.assign(new Error("x"), { code: "reauth-failed" }));
    type("Your password", "wrong-password");
    fireEvent.click(dialog().getByRole("button", { name: "Remove" }));
    await screen.findByText(/Could not confirm it is you/);
    expect(screen.getByRole("dialog")).toBeTruthy();
  });

  it("renames without asking for anything else", async () => {
    await open(/Rename Laptop/);
    expect(dialog().queryByLabelText("Your password")).toBeNull();
    type("Name", "Phone");
    fireEvent.click(dialog().getByRole("button", { name: "Save" }));
    await waitFor(() => expect(patch).toHaveBeenCalledWith("/api/v1/auth/passkeys/k1", { name: "Phone" }, true));
  });
});
