import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";

/**
 * Signing in and approving the desktop with a passkey, on the web: what is sent,
 * the suggestion in the username field, and what the person is told.
 */
const { post, get, create } = vi.hoisted(() => ({ post: vi.fn(), get: vi.fn(), create: vi.fn() }));
vi.mock("@/lib/api", async (original) => ({
  ...(await original<typeof import("@/lib/api")>()),
  api: { post, get: vi.fn(), patch: vi.fn() },
}));
vi.mock("@/lib/platform", () => ({ isWebBuild: true, isTauri: false, isWeb: true }));
vi.mock("@/hooks/use-auth", () => ({ useAuth: () => ({ login: vi.fn() }), startSession: vi.fn() }));

const { default: Login } = await import("./Login");
const { default: DesktopAuthorize } = await import("./DesktopAuthorize");
const { startSession } = await import("@/hooks/use-auth");

const bytes = (...n: number[]) => new Uint8Array(n).buffer;
const assertion = {
  id: "AQI",
  rawId: bytes(1, 2),
  type: "public-key",
  response: { clientDataJSON: bytes(3), authenticatorData: bytes(4), signature: bytes(251, 255), userHandle: bytes(5) },
  getClientExtensionResults: () => ({}),
};
const wire = {
  id: "AQI",
  rawId: "AQI",
  type: "public-key",
  response: { clientDataJSON: "Aw", authenticatorData: "BA", signature: "-_8", userHandle: "BQ" },
  clientExtensionResults: {},
};
const challenge = (id: string) => ({
  success: true,
  data: { ceremonyId: id, options: { publicKey: { challenge: "Bwg", rpId: "cac.example", userVerification: "required" } } },
});
const ok = (data: unknown) => ({ success: true, data });

let conditional = false;
const realLocation = window.location;
const replace = vi.fn();

beforeEach(() => {
  conditional = false;
  post.mockReset();
  get.mockReset();
  replace.mockReset();
  vi.mocked(startSession).mockReset();
  vi.stubGlobal("PublicKeyCredential", { isConditionalMediationAvailable: async () => conditional });
  Object.defineProperty(navigator, "credentials", { configurable: true, value: { get, create } });
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  Object.defineProperty(window, "location", { configurable: true, value: realLocation });
});

const login = () =>
  render(
    <MemoryRouter initialEntries={["/login"]}>
      <Routes>
        <Route path="/login" element={<Login />} />
        <Route path="/overview" element={<p>inside</p>} />
      </Routes>
    </MemoryRouter>,
  );
const button = () => screen.getByRole("button", { name: /Sign in with a passkey/ }) as HTMLButtonElement;

describe("sign in with a passkey", () => {
  it("sends the answer of the browser and opens the session", async () => {
    post.mockImplementation(async (path: string) =>
      path.endsWith("/options") ? challenge("c1") : ok({ accessToken: "a" }),
    );
    get.mockResolvedValue(assertion);
    login();
    fireEvent.click(button());
    await screen.findByText("inside");

    const asked = get.mock.calls[0][0];
    expect(new Uint8Array(asked.publicKey.challenge)).toEqual(new Uint8Array([7, 8]));
    expect(asked.publicKey.userVerification).toBe("required");
    expect(asked.mediation).toBeUndefined();
    expect(post).toHaveBeenLastCalledWith(
      "/api/v1/auth/passkey/login",
      { ceremonyId: "c1", credential: wire, client: "web" },
      false,
    );
    expect(startSession).toHaveBeenCalledWith({ accessToken: "a" });
    expect(get).toHaveBeenCalledTimes(1);
  });

  it("offers it in the username field, and the button replaces that offer", async () => {
    conditional = true;
    post.mockImplementation(async (path: string) =>
      path.endsWith("/options") ? challenge("c1") : ok({ accessToken: "a" }),
    );
    let aborted: AbortSignal | undefined;
    get.mockImplementation((options) => {
      if (options.mediation === "conditional") {
        aborted = options.signal;
        return new Promise(() => {});
      }
      return Promise.resolve(assertion);
    });
    login();
    expect(document.querySelector("#username")!.getAttribute("autocomplete")).toBe("username webauthn");
    await waitFor(() => expect(get).toHaveBeenCalledTimes(1));
    expect(aborted!.aborted).toBe(false);

    fireEvent.click(button());
    await screen.findByText("inside");
    expect(aborted!.aborted).toBe(true);
  });

  it("signs in from the suggestion alone", async () => {
    conditional = true;
    post.mockImplementation(async (path: string) =>
      path.endsWith("/options") ? challenge("c1") : ok({ accessToken: "a" }),
    );
    get.mockResolvedValue(assertion);
    login();
    await screen.findByText("inside");
    expect(get.mock.calls[0][0].mediation).toBe("conditional");
  });

  it("says why it failed and stays", async () => {
    post.mockImplementation(async (path: string) => {
      if (path.endsWith("/options")) return challenge("c1");
      throw Object.assign(new Error("x"), { code: "passkey-failed" });
    });
    get.mockResolvedValue(assertion);
    login();
    fireEvent.click(button());
    await screen.findByText("That passkey did not work.");
    expect(button().disabled).toBe(false);
  });

  it("says so when the person closes the prompt", async () => {
    post.mockResolvedValue(challenge("c1"));
    get.mockRejectedValue(new DOMException("no", "NotAllowedError"));
    login();
    fireEvent.click(button());
    await screen.findByText(/closed before finishing/);
  });

  it("is not offered by a browser without passkeys", () => {
    vi.stubGlobal("PublicKeyCredential", undefined);
    login();
    expect(screen.queryByRole("button", { name: /passkey/ })).toBeNull();
    expect(document.querySelector("#username")!.getAttribute("autocomplete")).toBe("username");
  });
});

describe("authorise the desktop with a passkey", () => {
  const info = ok({ deviceName: "laptop", deviceOs: "linux", appVersion: "1", createdAt: "x", expiresAt: "y", status: "pending" });
  const mount = (redirect: string | { code: string }) => {
    Object.defineProperty(window, "location", {
      configurable: true,
      value: { hash: "#req-1", pathname: "/app/desktop-authorize", search: "", replace },
    });
    vi.spyOn(window.history, "replaceState").mockImplementation(() => {});
    post.mockImplementation(async (path: string) => {
      if (path.endsWith("/inspect")) return info;
      if (path.endsWith("/options")) return challenge("d1");
      if (typeof redirect === "string") return ok({ redirect });
      throw Object.assign(new Error(redirect.code), redirect);
    });
    get.mockResolvedValue(assertion);
    render(
      <MemoryRouter>
        <DesktopAuthorize />
      </MemoryRouter>,
    );
  };
  const authorise = async () => fireEvent.click(await screen.findByRole("button", { name: /Authorize with a passkey/ }));

  it("approves this request with the passkey and returns to the app", async () => {
    mount("http://127.0.0.1:5000/callback?code=c&state=s");
    await authorise();
    await waitFor(() => expect(replace).toHaveBeenCalledWith("http://127.0.0.1:5000/callback?code=c&state=s"));
    expect(post).toHaveBeenCalledWith("/api/v1/auth/desktop/passkey/options", { requestId: "req-1" }, false);
    expect(post).toHaveBeenLastCalledWith(
      "/api/v1/auth/desktop/passkey/approve",
      { requestId: "req-1", ceremonyId: "d1", credential: wire },
      false,
    );
  });

  it("does not follow a redirect that is not the app", async () => {
    mount("https://evil.example/callback?code=c");
    await authorise();
    await screen.findByRole("alert");
    expect(replace).not.toHaveBeenCalled();
  });

  it("shows that the request died", async () => {
    mount({ code: "request-expired" });
    await authorise();
    await screen.findByText(/This request no longer works/);
  });
});
