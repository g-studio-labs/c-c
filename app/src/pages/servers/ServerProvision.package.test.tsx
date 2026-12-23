import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

const { api } = vi.hoisted(() => ({ api: { get: vi.fn(), post: vi.fn(), patch: vi.fn(), put: vi.fn() } }));
vi.mock("@/lib/api", () => ({ api }));
const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke, Channel: class {} }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));
const { confirmMock, toast } = vi.hoisted(() => ({ confirmMock: vi.fn(), toast: { info: vi.fn(), error: vi.fn(), success: vi.fn() } }));
vi.mock("@/components/ConfirmDialog", () => ({ useConfirm: () => confirmMock }));
vi.mock("sonner", () => ({ toast }));
vi.mock("./ServerLayout", () => ({
  useServerContext: () => ({ server: { id: "srv-1", orgId: "org-1", name: "web-1" } }),
}));

const { default: ServerProvision } = await import("./ServerProvision");
const { useProvisionStore } = await import("@/store/provision.store");
const { useAuthStore } = await import("@/store/auth.store");
const { useGuideStore } = await import("@/store/guide.store");
const i18next = (await import("i18next")).default;
await import("@/lib/i18n");
const en = (await import("@/locales/en/common.json")).default;

const playbook = (id: string, name: string, risk = "change") => ({ id, name, file: `${id}.yml`, risk });
const versions = [
  { seq: 3, hash: "h3", playbooks: [playbook("new-one", "Only in three")] },
  { seq: 2, hash: "h2", playbooks: [playbook("base", "Baseline", "read")] },
];
const pkg = { id: "p1", name: "infra", current: versions[0] };
const effective = (pinned: boolean) => ({
  serverId: "srv-1", configSeq: 4, playbooks: [], vars: {}, opRefs: {}, requires: [], perServer: [], missing: [],
  connection: { name: "web-1", host: "h", sshPort: 22, sshUser: "ops" },
  ...(pinned ? { package: { id: "p1", name: "infra", seq: 2, hash: "h2" } } : {}),
});

function serve({ pinned = true, packages = [pkg] as unknown[] } = {}) {
  api.get.mockImplementation(async (url: string) => {
    if (url.includes("/config/effective")) return { success: true, data: effective(pinned) };
    if (url.endsWith("/provisioning-packages")) return { success: true, data: packages };
    if (url.endsWith("/provisioning-packages/p1")) return { success: true, data: { ...pkg, versions } };
    return { success: true, data: [] };
  });
}

const button = (name: string) => screen.getByRole("button", { name }) as HTMLButtonElement;

beforeEach(async () => {
  await i18next.changeLanguage("en");
  useProvisionStore.setState({ prefs: { "srv-1": { projectDir: "/folder", limit: "", playbookId: "" } }, inFlight: null, lines: [], history: {} });
  useAuthStore.setState({ session: { id: "u1", superadmin: true } } as never);
  useGuideStore.setState({ seen: { "u1:provision": true } });
  api.get.mockReset();
  api.put.mockReset().mockResolvedValue({ success: true, data: {} });
  invoke.mockReset().mockRejectedValue(new Error("no tauri"));
  confirmMock.mockReset().mockResolvedValue(true);
});
afterEach(cleanup);

describe("provisioning from a package", () => {
  it("offers the playbooks of the pinned version, not of the newest one", async () => {
    serve();
    render(<ServerProvision />);
    expect(await screen.findByText("Baseline")).toBeTruthy();
    expect(screen.queryByText("Only in three")).toBeNull();
    expect(screen.getByText(en.provisionSource.pinned.replace("{{name}}", "infra").replace("{{seq}}", "2"))).toBeTruthy();
    expect(screen.getByText(en.provisionSource.newer.replace("{{seq}}", "3"))).toBeTruthy();
    expect(screen.getByText(en.provision.riskHelp.read)).toBeTruthy();
    expect(api.put).not.toHaveBeenCalled();
  });

  it("does not use the folder, and says what rehearsing from the package will do", async () => {
    serve();
    render(<ServerProvision />);
    await screen.findByText("Baseline");
    expect(screen.queryByLabelText(en.provision.project)).toBeNull();
    expect(screen.getByText(en.provisionSource.prepares)).toBeTruthy();
    expect(button(en.provisionSource.pin.replace("{{seq}}", "2")).disabled).toBe(true);
    expect(screen.getByText(en.provisionSource.alreadyPinned)).toBeTruthy();
  });

  /** Un motor de mentira: la copia vive en `/copy` y Ansible acaba bien en el acto. */
  function engine({ risk = "read" } = {}) {
    const manifest = { version: 2, inventory: "", discovered: false, playbooks: [{ id: "base", file: "base.yml", name: "Baseline", risk, vars: [] }] };
    invoke.mockReset().mockImplementation(async (cmd: string, args: { onEvent?: { onmessage: (e: unknown) => void } }) => {
      if (cmd === "package_prepare") return "/copy";
      if (cmd === "ansible_manifest") return manifest;
      if (cmd === "ansible_tools") return { platformSupported: true, reason: "", ansiblePlaybook: null, op: null };
      if (cmd === "ansible_plan_gaps") return { vars: [], secrets: [] };
      if (cmd === "ansible_check_report") return { exitCode: 0 };
      if (cmd === "ansible_run_with_config") {
        queueMicrotask(() => args.onEvent!.onmessage({ event: "exit", data: { code: 0, cancelled: false } }));
        return { runId: "r" };
      }
      return null;
    });
  }
  const called = (cmd: string) => invoke.mock.calls.filter(([name]) => name === cmd).map(([, args]) => args);

  // Roturas que atrapa: ensayar sobre la carpeta, sin avisar de lo que se
  // instala, sin decir qué versión se ensayó o dejando la copia en disco.
  it("rehearses on a copy of the pinned version, reports its hash and deletes it", async () => {
    serve();
    engine();
    api.post.mockReset().mockResolvedValue({ success: true, data: { id: "req-1" } });
    render(<ServerProvision />);
    await screen.findByText("Baseline");
    await waitFor(() => expect(button(en.provision.rehearse).disabled).toBe(false));
    fireEvent.click(button(en.provision.rehearse));
    await waitFor(() => expect(called("package_release")).toEqual([{ dir: "/copy" }]));
    expect(confirmMock.mock.calls[0][0].description).toContain(en.provisionSource.prepares);
    expect(called("package_prepare")).toEqual([{ orgId: "org-1", packageId: "p1", seq: 2, hash: "h2" }]);
    expect(api.post.mock.calls[0][1]).toMatchObject({ project: "infra", risk: "read", configSeq: 4 });
    expect(called("ansible_run_with_config")[0]).toMatchObject({ projectDir: "/copy", check: true });
    expect(api.put).toHaveBeenCalledWith("/api/v1/servers/srv-1/provisioning-requests/req-1/check", { exitCode: 0, packageHash: "h2" }, true);
  });

  const approved = (packageHash: string) => ({
    id: "req-1", playbook: "base", project: "infra", risk: "change", verify: "", rollback: "", status: "approved", configSeq: 4, packageHash,
    flags: [], requestedByName: "Ana", createdAt: new Date().toISOString(), grantExpiresAt: new Date(Date.now() + 600_000).toISOString(),
  });
  function serveGrant(packageHash: string) {
    serve();
    const base = api.get.getMockImplementation()!;
    api.get.mockImplementation(async (url: string) => {
      if (url.endsWith("/versions/2")) return { success: true, data: { ...versions[1], source: "mcp", playbooks: [playbook("base", "Baseline")] } };
      if (url.endsWith("/provisioning-requests")) return { success: true, data: [approved(packageHash)] };
      return base(url);
    });
  }

  // Roturas que atrapa: gastar la autorización sin el hash (el backend la
  // rechaza), no decir que la versión la publicó un agente o dejar la copia.
  it("runs an approved request from the package and says an agent published it", async () => {
    serveGrant("h2");
    engine({ risk: "change" });
    api.post.mockReset().mockResolvedValue({ success: true, data: { id: "run-1" } });
    api.patch.mockReset().mockResolvedValue({ success: true, data: {} });
    render(<ServerProvision />);
    fireEvent.click(await screen.findByRole("button", { name: en.provisionRequests.runNow }));
    await waitFor(() => expect(called("package_release")).toHaveLength(1));
    expect(confirmMock.mock.calls[0][0].description).toContain(en.provisionSource.byToken);
    expect(api.post.mock.calls[0][1]).toMatchObject({ requestId: "req-1", project: "infra", packageHash: "h2" });
    expect(called("ansible_run_with_config")[0]).toMatchObject({ projectDir: "/copy", check: false });
  });

  it("does not run a request approved for another version of the package", async () => {
    serveGrant("other");
    engine({ risk: "change" });
    render(<ServerProvision />);
    fireEvent.click(await screen.findByRole("button", { name: en.provisionRequests.runNow }));
    await waitFor(() => expect(toast.error).toHaveBeenCalledWith(en.provisionSource.approvedOther));
    expect(called("package_prepare")).toEqual([]);
  });

  it("does not paint the folder's playbooks even when the folder answers", async () => {
    serve();
    const folder = { version: 2, inventory: "", discovered: false, playbooks: [{ id: "x", file: "x.yml", name: "From the folder", vars: [] }] };
    // La carpeta contesta tarde, cuando ya se sabe que el servidor tiene paquete.
    let answer: (m: unknown) => void = () => {};
    const late = new Promise((r) => (answer = r));
    invoke.mockReset().mockImplementation(async (cmd: string) => (cmd === "ansible_manifest" ? late : null));
    render(<ServerProvision />);
    await screen.findByText("Baseline");
    answer(folder);
    await new Promise((r) => setTimeout(r, 0));
    expect(screen.queryByText("From the folder")).toBeNull();
    expect(screen.getAllByLabelText(en.provision.playbook)).toHaveLength(1);
  });

  it("removes the package by sending only an empty package id, after confirming", async () => {
    serve();
    confirmMock.mockResolvedValueOnce(false);
    render(<ServerProvision />);
    await screen.findByText("Baseline");
    fireEvent.click(button(en.provisionSource.unpin));
    await waitFor(() => expect(confirmMock).toHaveBeenCalledTimes(1));
    expect(api.put).not.toHaveBeenCalled();
    fireEvent.click(button(en.provisionSource.unpin));
    await waitFor(() => expect(api.put).toHaveBeenCalledTimes(1));
    expect(api.put).toHaveBeenCalledWith("/api/v1/servers/srv-1/config", { packageId: "", note: en.provisionSource.unpinNote }, true);
  });

  it("explains an organization with no packages and leaves the folder as the advanced option", async () => {
    serve({ pinned: false, packages: [] });
    render(<ServerProvision />);
    expect(await screen.findByText(en.provisionSource.emptyTitle)).toBeTruthy();
    expect(screen.getByText(en.provisionSource.emptyBody)).toBeTruthy();
    expect(screen.getByText(en.provisionSource.folderAdvanced)).toBeTruthy();
  });

  it("takes a typed folder when it is confirmed, not on every keystroke", async () => {
    serve({ pinned: false, packages: [] });
    render(<ServerProvision />);
    const input = await screen.findByLabelText(en.provision.project);
    fireEvent.change(input, { target: { value: "/typed/path" } });
    expect(useProvisionStore.getState().prefs["srv-1"].projectDir).toBe("/folder");
    fireEvent.keyDown(input, { key: "Enter" });
    expect(useProvisionStore.getState().prefs["srv-1"].projectDir).toBe("/typed/path");
  });

  it("does not let someone who is not an admin change the source", async () => {
    useAuthStore.setState({ session: { id: "u1", superadmin: false } } as never);
    serve();
    render(<ServerProvision />);
    await screen.findByText("Baseline");
    expect(screen.queryByRole("button", { name: en.provisionSource.unpin })).toBeNull();
    expect(screen.getAllByText(en.provisionSource.adminOnly).length).toBeGreaterThan(0);
  });
});
