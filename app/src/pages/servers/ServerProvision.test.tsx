import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

/**
 * Aplicar un playbook desde la app.
 *
 * Lo que se fija:
 * 1. Lo que viaja a cac son **nombres**: ni el valor de una variable, ni la
 *    contraseña de sudo, ni lo leído de 1Password. Los valores sólo van a Rust.
 * 2. Lo que se lee de 1Password se manda a Rust como referencia, sin valor.
 * 3. Aplicar se confirma diciendo qué, contra qué y qué variables.
 * 4. Al acabar se cierra en cac con el resumen y la cola; parar es «parado».
 * 5. Sin lo obligatorio (una variable, la contraseña de sudo) no se aplica.
 * 6. Una ejecución que quedó a medias de antes se para y se cierra como
 *    interrumpida; una viva, al volver a la pestaña, no.
 */

const { api } = vi.hoisted(() => ({ api: { get: vi.fn(), post: vi.fn(), patch: vi.fn() } }));
vi.mock("@/lib/api", () => ({ api }));
const { invoke, channels } = vi.hoisted(() => ({ invoke: vi.fn(), channels: [] as { onmessage?: (e: unknown) => void }[] }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke,
  Channel: class {
    onmessage?: (e: unknown) => void;
    constructor() {
      channels.push(this);
    }
  },
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));
const { confirmar, toast } = vi.hoisted(() => ({
  confirmar: vi.fn(),
  toast: { info: vi.fn(), error: vi.fn(), success: vi.fn() },
}));
vi.mock("@/components/ConfirmDialog", () => ({ useConfirm: () => confirmar }));
vi.mock("sonner", () => ({ toast }));
vi.mock("./ServerLayout", () => ({
  useServerContext: () => ({ server: { id: "srv-1", name: "tds", host: "1.2.3.4", agentPort: 9090 } }),
}));

const { default: ServerProvision, live } = await import("./ServerProvision");
const { POLL_MS } = await import("@/components/servers/ProvisioningRequests");
const { useProvisionStore } = await import("@/store/provision.store");
const { useAuthStore } = await import("@/store/auth.store");
const { useGuideStore } = await import("@/store/guide.store");
const enCommon = (await import("@/locales/en/common.json")).default;

const manifest = {
  version: 1,
  venv: ".venv",
  inventory: "ansible/inventory.ini",
  discovered: false,
  playbooks: [
    {
      id: "tds", file: "ansible/playbooks/config-tds-rrhh.yml", name: "Configurar tds-rh", description: "", hosts: "tds",
      become: true, becomePasswordRef: null,
      vars: [
        { name: "deploy_public_key", description: "", from: "op://dwit/tds_deploy_user/public key", secret: false, required: true },
        { name: "api_token", description: "", from: null, secret: true, required: true },
      ],
    },
  ],
};

function tauri({ ansiblePlaybook = "/p/.venv/bin/ansible-playbook" as string | null } = {}) {
  invoke.mockImplementation(async (cmd: string) => {
    switch (cmd) {
      case "ansible_manifest":
        return manifest;
      case "ansible_tools":
        return { platformSupported: true, reason: "", ansiblePlaybook, op: "/usr/bin/op" };
      case "ansible_inventory":
        return [{ name: "tds-rh", groups: ["tds"], ansibleHost: "tds" }];
      case "ansible_run":
        return "run-1";
      case "ansible_cancel":
        return null;
    }
    throw new Error(`comando inesperado ${cmd}`);
  });
}

const SECRET = "valor-secreto-del-token";
const SUDO = "contraseña-de-sudo";

beforeEach(() => {
  // La guía es modal: con ella abierta no se ve nada de la página.
  useGuideStore.setState({ seen: { "u-admin:provision": true } });
  channels.length = 0;
  live.backendRunId = null;
  useProvisionStore.setState({ prefs: { "srv-1": { projectDir: "/p", limit: "", playbookId: "" } }, inFlight: null, lines: [], history: {} });
  useAuthStore.setState({ session: null } as never);
  api.get.mockReset().mockResolvedValue({ success: true, data: [] });
  api.post.mockReset().mockResolvedValue({ success: true, data: { id: "run-cac-1" } });
  api.patch.mockReset().mockResolvedValue({ success: true });
  confirmar.mockReset().mockResolvedValue(true);
  toast.info.mockReset();
  toast.error.mockReset();
  toast.success.mockReset();
  invoke.mockReset();
  tauri();
});
afterEach(() => {
  vi.useRealTimers();
  cleanup();
});

const boton = () => screen.getByRole("button", { name: /^(aplicar|apply|aplicando…|applying…)$/i }) as HTMLButtonElement;

async function rellenar() {
  render(<ServerProvision />);
  await screen.findByLabelText("api_token *");
  fireEvent.change(screen.getByLabelText("api_token *"), { target: { value: SECRET } });
  fireEvent.change(screen.getByLabelText(/(contraseña de sudo|sudo password)/i), { target: { value: SUDO } });
}

describe("aplicar un playbook", () => {
  it("a cac van nombres; los valores y la contraseña sólo a Rust, y lo de 1Password como referencia", async () => {
    await rellenar();
    fireEvent.click(boton());
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("ansible_run", expect.anything()));

    const body = api.post.mock.calls[0][1];
    expect(body).toEqual({
      kind: "playbook", project: "p", playbook: "ansible/playbooks/config-tds-rrhh.yml", target: "",
      varNames: ["deploy_public_key", "api_token"],
    });
    const spec = invoke.mock.calls.find((c) => c[0] === "ansible_run")![1].spec;
    expect(spec.vars).toEqual([
      { name: "deploy_public_key", from: "op://dwit/tds_deploy_user/public key", value: null, secret: false },
      { name: "api_token", from: null, value: SECRET, secret: true },
    ]);
    expect(spec.becomePassword).toBe(SUDO);

    // Lo que se confirma dice qué, contra qué y qué variables.
    expect(confirmar.mock.calls[0][0].description).toContain("deploy_public_key, api_token");

    // Al acabar, se cierra en cac con el resumen y la cola.
    act(() => {
      channels[0].onmessage!({ event: "line", data: { stream: "stdout", text: "PLAY RECAP ***" } });
      channels[0].onmessage!({ event: "line", data: { stream: "stdout", text: "tds-rh : ok=3 failed=0" } });
      channels[0].onmessage!({ event: "exit", data: { code: 0, cancelled: false } });
    });
    await waitFor(() => expect(api.patch).toHaveBeenCalled());
    expect(api.patch.mock.calls[0][0]).toBe("/api/v1/servers/srv-1/provisioning-runs/run-cac-1");
    expect(api.patch.mock.calls[0][1]).toMatchObject({ status: "succeeded", exitCode: 0, summary: "PLAY RECAP ***\ntds-rh : ok=3 failed=0" });

    // Ningún valor llegó a cac por ningún camino.
    const toCac = JSON.stringify([...api.post.mock.calls, ...api.patch.mock.calls]);
    expect(toCac).not.toContain(SECRET);
    expect(toCac).not.toContain(SUDO);
  });

  it("un playbook que falla en el acto no se queda «aplicando», y su salida se ve", async () => {
    // El aviso de que acabó llega antes de que `ansible_run` conteste.
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "ansible_run") {
        channels[0].onmessage!({ event: "line", data: { stream: "stderr", text: "fatal: [dwit_1_root]: UNREACHABLE!" } });
        channels[0].onmessage!({ event: "exit", data: { code: 4, cancelled: false } });
        return "run-1";
      }
      if (cmd === "ansible_manifest") return manifest;
      if (cmd === "ansible_tools") return { platformSupported: true, reason: "", ansiblePlaybook: "/p/.venv/bin/ansible-playbook", op: "/usr/bin/op" };
      if (cmd === "ansible_inventory") return [];
      return null;
    });
    await rellenar();
    fireEvent.click(boton());
    await waitFor(() => expect(api.patch).toHaveBeenCalled());
    expect(api.patch.mock.calls[0][1]).toMatchObject({ status: "failed", exitCode: 4 });
    expect(api.patch.mock.calls[0][1].logTail).toContain("UNREACHABLE");
    // Ya no «aplicando» (el botón se apaga sólo porque la contraseña de sudo
    // se borra tras cada ejecución, a propósito).
    await waitFor(() => expect(screen.getByRole("button", { name: /^(aplicar|apply)$/i })).toBeTruthy());
    expect(screen.queryByRole("button", { name: /^(parar|stop)$/i })).toBeNull();
    expect(useProvisionStore.getState().inFlight).toBeNull();
    expect(screen.getByText(/UNREACHABLE/)).toBeTruthy();
  });

  it("parar lo que Rust ya no tiene lo suelta", async () => {
    useProvisionStore.setState({ inFlight: { serverId: "srv-1", runId: "run-ido", backendRunId: "cac-ido" } });
    live.backendRunId = "cac-ido";
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "ansible_cancel") throw new Error("that run is not running");
      if (cmd === "ansible_manifest") return manifest;
      if (cmd === "ansible_tools") return { platformSupported: true, reason: "", ansiblePlaybook: "/p/.venv/bin/ansible-playbook", op: "/usr/bin/op" };
      return [];
    });
    render(<ServerProvision />);
    fireEvent.click(await screen.findByRole("button", { name: /^(parar|stop)$/i }));
    await waitFor(() => expect(useProvisionStore.getState().inFlight).toBeNull());
  });

  it("parar es «parado», no un fallo", async () => {
    await rellenar();
    fireEvent.click(boton());
    await waitFor(() => expect(channels).toHaveLength(1));
    act(() => channels[0].onmessage!({ event: "exit", data: { code: -15, cancelled: true } }));
    await waitFor(() => expect(api.patch).toHaveBeenCalled());
    expect(api.patch.mock.calls[0][1].status).toBe("cancelled");
  });

  it("sin una variable obligatoria o sin la contraseña de sudo no se aplica", async () => {
    render(<ServerProvision />);
    await screen.findByLabelText("api_token *");
    // Cada una por separado: con la contraseña y sin la variable…
    fireEvent.change(screen.getByLabelText(/(contraseña de sudo|sudo password)/i), { target: { value: SUDO } });
    expect(boton().disabled).toBe(true);
    // …con las dos, sí; y sin la contraseña otra vez, no.
    fireEvent.change(screen.getByLabelText("api_token *"), { target: { value: SECRET } });
    expect(boton().disabled).toBe(false);
    fireEvent.change(screen.getByLabelText(/(contraseña de sudo|sudo password)/i), { target: { value: "" } });
    expect(boton().disabled).toBe(true);
  });

  it("si no se confirma, no se apunta ni se corre nada", async () => {
    confirmar.mockResolvedValue(false);
    await rellenar();
    fireEvent.click(boton());
    await waitFor(() => expect(confirmar).toHaveBeenCalled());
    expect(api.post).not.toHaveBeenCalled();
    expect(invoke).not.toHaveBeenCalledWith("ansible_run", expect.anything());
  });

  it("cambiar de pestaña con una ejecución en marcha no la para", async () => {
    await rellenar();
    fireEvent.click(boton());
    await waitFor(() => expect(useProvisionStore.getState().inFlight?.runId).toBe("run-1"));
    cleanup();
    render(<ServerProvision />);
    await screen.findByLabelText("api_token *");
    expect(invoke).not.toHaveBeenCalledWith("ansible_cancel", expect.anything());
    expect(api.patch).not.toHaveBeenCalled();
  });

  it("sin ansible-playbook lo dice y no se aplica", async () => {
    tauri({ ansiblePlaybook: null });
    await rellenar();
    expect(screen.getByText(/(no se encuentra ansible-playbook|ansible-playbook not found)/i)).toBeTruthy();
    expect(boton().disabled).toBe(true);
  });

  it("lo que quedó a medias de antes se para y se cierra como interrumpido", async () => {
    useProvisionStore.setState({ inFlight: { serverId: "srv-1", runId: "run-viejo", backendRunId: "cac-viejo" } });
    render(<ServerProvision />);
    await waitFor(() => expect(api.patch).toHaveBeenCalled());
    expect(invoke).toHaveBeenCalledWith("ansible_cancel", { runId: "run-viejo" });
    expect(api.patch.mock.calls[0][0]).toBe("/api/v1/servers/srv-1/provisioning-runs/cac-viejo");
    expect(api.patch.mock.calls[0][1].status).toBe("interrupted");
    expect(useProvisionStore.getState().inFlight).toBeNull();
  });

  it("una que sigue viva, al volver a la pestaña, no se toca", async () => {
    live.backendRunId = "cac-vivo";
    useProvisionStore.setState({ inFlight: { serverId: "srv-1", runId: "run-vivo", backendRunId: "cac-vivo" } });
    render(<ServerProvision />);
    await screen.findByLabelText("api_token *");
    expect(invoke).not.toHaveBeenCalledWith("ansible_cancel", expect.anything());
    expect(api.patch).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: /^(parar|stop)$/i })).toBeTruthy();
  });
});

describe("correr una autorizada", () => {
  const v2 = {
    version: 2, venv: ".venv", inventory: "", discovered: false,
    playbooks: [
      { id: "k8s", file: "playbooks/k8s-site.yml", name: "Kubernetes", description: "", hosts: "k8s", become: true, risk: "change", verify: "k8s-verify", rollback: "manual", vars: [] },
      { id: "k8s-verify", file: "playbooks/k8s-verify.yml", name: "Verificar k8s", description: "", hosts: "k8s", become: true, risk: "read", vars: [] },
    ],
  };
  const effective = {
    serverId: "srv-1", configSeq: 5, playbooks: ["k8s"], vars: {}, opRefs: {}, requires: [], perServer: [], missing: [],
    connection: { name: "gstd", host: "1.2.3.4", sshPort: 7337, sshUser: "ops" },
  };
  const req = (over: Record<string, unknown> = {}) => ({
    id: "rq-1", serverId: "srv-1", playbook: "k8s", project: "ansible", risk: "change", verify: "k8s-verify", rollback: "manual",
    configSeq: 5, reason: "", requestedBy: "u-1", requestedByName: "Jose", source: "app", status: "approved", flags: [],
    autoApproved: false, createdAt: new Date().toISOString(), ...over,
  });

  function serveV2(request: ReturnType<typeof req>) {
    invoke.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "ansible_manifest": return v2;
        case "ansible_tools": return { platformSupported: true, reason: "", ansiblePlaybook: "/p/.venv/bin/ansible-playbook", op: "/usr/bin/op" };
        case "ansible_plan_gaps": return { vars: [], secrets: [] };
        case "ansible_run_with_config": return { runId: `rust-${channels.length}`, varNames: [], target: "gstd" };
      }
      throw new Error(`comando inesperado ${cmd}`);
    });
    api.get.mockImplementation(async (url: string) => {
      if (url.includes("/config/effective")) return { success: true, data: effective };
      if (url.endsWith("/provisioning-requests")) return { success: true, data: [request] };
      return { success: true, data: [] };
    });
    let n = 0;
    api.post.mockImplementation(async () => ({ success: true, data: { id: `run-cac-${++n}` } }));
  }
  const started = () => api.post.mock.calls.filter((c) => String(c[0]).endsWith("/provisioning-runs")).map((c) => c[1].playbook);

  // Una autorizada cuyo Rust muere antes de lanzar Ansible (1Password no
  // contestó) no tocó el servidor: se cierra como «no arrancó» para que cac
  // devuelva la petición a aprobada con su autorización, en vez de gastarla
  // (jose, 3-nov-2026). Roturas que atrapa: cerrarla como un fallo normal
  // (sin `notStarted`); o marcar «no arrancó» un fallo con Ansible corrido.
  it("una que muere antes de arrancar Ansible se cierra como «no arrancó»", async () => {
    serveV2(req());
    invoke.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "ansible_manifest": return v2;
        case "ansible_tools": return { platformSupported: true, reason: "", ansiblePlaybook: "/p/.venv/bin/ansible-playbook", op: "/usr/bin/op" };
        case "ansible_plan_gaps": return { vars: [], secrets: [] };
        case "ansible_run_with_config": throw new Error("cloudflare_dns_token: 1Password refused the connection");
      }
      throw new Error(`comando inesperado ${cmd}`);
    });
    render(<ServerProvision />);
    fireEvent.click(await screen.findByRole("button", { name: /^(correr ahora|run now)$/i }));
    await waitFor(() => expect(api.patch).toHaveBeenCalledTimes(1));
    expect(api.patch.mock.calls[0][0]).toBe("/api/v1/servers/srv-1/provisioning-runs/run-cac-1");
    expect(api.patch.mock.calls[0][1]).toMatchObject({ status: "failed", notStarted: true });
    expect(String(api.patch.mock.calls[0][1].summary)).toContain("1Password");
  });

  it("una que corrió y falló no dice que no arrancó", async () => {
    serveV2(req());
    render(<ServerProvision />);
    fireEvent.click(await screen.findByRole("button", { name: /^(correr ahora|run now)$/i }));
    await waitFor(() => expect(channels.length).toBe(1));
    act(() => channels[0].onmessage!({ event: "exit", data: { code: 2, cancelled: false } }));
    await waitFor(() => expect(api.patch).toHaveBeenCalledTimes(1));
    expect(api.patch.mock.calls[0][1]).toMatchObject({ status: "failed", exitCode: 2 });
    expect(api.patch.mock.calls[0][1].notStarted).toBeFalsy();
  });

  // Rotura que atrapa: arrancar la verificación antes de que cac haya cerrado
  // la ejecución. Cerrarla es lo que pasa la petición a «verificando»; si la
  // verificación llega antes, el backend contesta 409 y la petición se queda
  // «verificando» para siempre (swarm y k8s en gstd, 2-nov-2026).
  it("la verificación arranca cuando cac ya cerró la ejecución del playbook", async () => {
    serveV2(req());
    let close: (v: unknown) => void = () => {};
    api.patch.mockImplementationOnce(() => new Promise((r) => (close = r)));
    render(<ServerProvision />);
    fireEvent.click(await screen.findByRole("button", { name: /^(correr ahora|run now)$/i }));
    await waitFor(() => expect(channels.length).toBe(1));
    expect(started()).toEqual(["k8s"]);

    act(() => channels[0].onmessage!({ event: "exit", data: { code: 0, cancelled: false } }));
    await waitFor(() => expect(api.patch).toHaveBeenCalledTimes(1));
    // Con el cierre en el aire, la verificación todavía no sale.
    await new Promise((r) => setTimeout(r, 20));
    expect(started()).toEqual(["k8s"]);

    await act(async () => close({ success: true }));
    await waitFor(() => expect(started()).toEqual(["k8s", "k8s-verify"]));
  });

  // Rotura que atrapa: volver a aplicar el playbook (o no hacer nada) al
  // rescatar una que se quedó «verificando» sin verificación.
  it("una que se quedó verificando corre sólo su verificación", async () => {
    serveV2(req({ status: "verifying", runId: "run-viejo" }));
    render(<ServerProvision />);
    fireEvent.click(await screen.findByRole("button", { name: /^(correr la verificación|run the verification)$/i }));
    await waitFor(() => expect(started()).toEqual(["k8s-verify"]));
    expect(invoke.mock.calls.filter((c) => c[0] === "ansible_run_with_config").map((c) => c[1].playbookId)).toEqual(["k8s-verify"]);
  });

  // command-and-control-311: a playbook added on disk after the tab opened is
  // picked up by re-reading the manifest instead of blaming a risk change.
  it("re-reads the folder manifest when the playbook is missing and runs it once found", async () => {
    const v2Updated = {
      ...v2,
      playbooks: [
        ...v2.playbooks,
        {
          id: "cac-secrets",
          file: "playbooks/cac-secrets.yml",
          name: "CAC Secrets",
          description: "",
          hosts: "k8s",
          become: true,
          risk: "change",
          verify: "",
          rollback: "manual",
          vars: [{ name: "secret_bundle", description: "", from: null, secret: false, required: false }],
        },
      ],
    };
    let manifestReads = 0;
    serveV2(req({ playbook: "cac-secrets", risk: "change", verify: "" }));
    invoke.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "ansible_manifest":
          manifestReads += 1;
          return manifestReads === 1 ? v2 : v2Updated;
        case "ansible_tools":
          return { platformSupported: true, reason: "", ansiblePlaybook: "/p/.venv/bin/ansible-playbook", op: "/usr/bin/op" };
        case "ansible_plan_gaps":
          return { vars: [], secrets: [] };
        case "ansible_run_with_config":
          return { runId: `rust-${channels.length}`, varNames: [], target: "gstd" };
      }
      throw new Error(`unexpected command ${cmd}`);
    });

    render(<ServerProvision />);
    fireEvent.click(await screen.findByRole("button", { name: /^(correr ahora|run now)$/i }));
    await waitFor(() => expect(started()).toEqual(["cac-secrets"]));
    expect(manifestReads).toBe(2);
    expect(toast.error).not.toHaveBeenCalled();
    expect(confirmar.mock.calls[0][0].title).toContain("CAC Secrets");
    const runBody = api.post.mock.calls.find((c) => String(c[0]).endsWith("/provisioning-runs"))![1];
    expect(runBody.varNames).toContain("secret_bundle");
  });

  it("reports a missing playbook separately after re-reading the folder manifest without consuming the grant", async () => {
    let manifestReads = 0;
    serveV2(req({ playbook: "cac-secrets", risk: "change", verify: "" }));
    invoke.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "ansible_manifest":
          manifestReads += 1;
          return v2;
        case "ansible_tools":
          return { platformSupported: true, reason: "", ansiblePlaybook: "/p/.venv/bin/ansible-playbook", op: "/usr/bin/op" };
        case "ansible_plan_gaps":
          return { vars: [], secrets: [] };
      }
      throw new Error(`unexpected command ${cmd}`);
    });

    render(<ServerProvision />);
    fireEvent.click(await screen.findByRole("button", { name: /^(correr ahora|run now)$/i }));
    await waitFor(() => expect(toast.error).toHaveBeenCalledTimes(1));
    expect(manifestReads).toBe(2);
    expect(toast.error).toHaveBeenCalledWith(enCommon.provision.playbookNotInManifest.replace("{{playbook}}", "cac-secrets"));
    expect(toast.error).not.toHaveBeenCalledWith(enCommon.provision.riskChanged.replace("{{playbook}}", "cac-secrets"));
    expect(confirmar).not.toHaveBeenCalled();
    expect(started()).toEqual([]);
    expect(invoke).not.toHaveBeenCalledWith("ansible_run_with_config", expect.anything());
  });

  it("reports when the playbook risk changed in the manifest without consuming the grant", async () => {
    serveV2(req({ playbook: "k8s", risk: "read" }));
    render(<ServerProvision />);
    fireEvent.click(await screen.findByRole("button", { name: /^(correr ahora|run now)$/i }));
    await waitFor(() => expect(toast.error).toHaveBeenCalledTimes(1));
    expect(toast.error).toHaveBeenCalledWith(enCommon.provision.riskChanged.replace("{{playbook}}", "k8s"));
    expect(toast.error).not.toHaveBeenCalledWith(enCommon.provision.playbookNotInManifest.replace("{{playbook}}", "k8s"));
    expect(confirmar).not.toHaveBeenCalled();
    expect(started()).toEqual([]);
    expect(invoke).not.toHaveBeenCalledWith("ansible_run_with_config", expect.anything());
  });

  // command-and-control-712: while the Provisioning tab is open, an MCP request
  // and its later CLI execution show up without switching tabs.
  it("shows an MCP request with its Approve button and refreshes run history live without switching tabs", async () => {
    vi.useFakeTimers();
    useAuthStore.setState({ session: { id: "u-admin", superadmin: true } } as never);
    let requests: unknown[] = [];
    let runs: unknown[] = [];
    invoke.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "ansible_manifest": return v2;
        case "ansible_tools": return { platformSupported: true, reason: "", ansiblePlaybook: "/p/.venv/bin/ansible-playbook", op: "/usr/bin/op" };
        case "ansible_plan_gaps": return { vars: [], secrets: [] };
      }
      return [];
    });
    api.get.mockImplementation(async (url: string) => {
      if (url.includes("/config/effective")) return { success: true, data: effective };
      if (url.endsWith("/provisioning-requests")) return { success: true, data: requests };
      if (url.endsWith("/provisioning-runs")) return { success: true, data: runs };
      return { success: true, data: [] };
    });

    render(<ServerProvision />);
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(screen.queryByRole("button", { name: enCommon.provisionRequests.approve })).toBeNull();

    requests = [req({ id: "rq-712", playbook: "foundry-harness-site", source: "mcp", status: "awaiting_approval" })];
    await act(async () => {
      await vi.advanceTimersByTimeAsync(POLL_MS);
    });
    expect(screen.getByText("foundry-harness-site")).toBeTruthy();
    expect(screen.getByRole("button", { name: enCommon.provisionRequests.approve })).toBeTruthy();

    runs = [
      {
        id: "run-cli-1",
        serverId: "srv-1",
        kind: "playbook",
        project: "ansible",
        playbook: "foundry-harness-site",
        target: "gstd",
        varNames: "",
        startedBy: "u-admin",
        startedByName: "Jose",
        startedAt: new Date().toISOString(),
        status: "succeeded",
        source: "cli",
        configSeq: 5,
      },
    ];
    requests = [req({ id: "rq-712", playbook: "foundry-harness-site", source: "mcp", status: "succeeded", runId: "run-cli-1" })];
    await act(async () => {
      await vi.advanceTimersByTimeAsync(POLL_MS);
    });
    expect(screen.getByText(enCommon.provisionRequests.status.succeeded)).toBeTruthy();
    expect(screen.getByText(enCommon.provision.fromTerminal)).toBeTruthy();
  });
});
