import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
// Con router: la fila de cada repo lleva un enlace a su actividad (R9).
import { pick } from "@/test-pick";
import { MemoryRouter } from "react-router-dom";

/**
 * La pestaña GitHub de la org.
 *
 * Lo que se fija:
 * 1. Sin la App en el servidor, se dice, y no hay botón que no lleve a nada.
 * 2. Conectar abre en el navegador la URL que da el backend (con su `state`).
 * 3. Un repo se enlaza a un espacio de **esta** org con tareas: ni los de otra
 *    org ni la sala «general» se ofrecen.
 * 4. `#12` a secas no se puede encender en un repo sin enlazar.
 * 5. Quien no es admin lo ve, pero no lo cambia.
 */

const { ask } = vi.hoisted(() => ({ ask: vi.fn() }));
vi.mock("@/lib/core/org", async (real) => ({ ...(await real<object>()), askOrg: ask }));
/** What the core answers to each question; the one missing answers nothing. */
const answers: Record<string, unknown> = {};
const { openUrl } = vi.hoisted(() => ({ openUrl: vi.fn() }));
// Abrir fuera pasa por `lib/platform` (escritorio o navegador); aquí se mira
// que se pida, no cómo se abre.
vi.mock("@/lib/platform", () => ({ isTauri: false, isWeb: true, openExternal: openUrl }));
vi.mock("sonner", () => ({ toast: { info: vi.fn(), error: vi.fn(), success: vi.fn() } }));

const { default: OrgGitHub } = await import("./OrgGitHub");
const { useOrgsStore } = await import("@/store/orgs.store");
const { useTasksStore } = await import("@/store/tasks.store");

const repo = (over: Record<string, unknown> = {}) => ({
  id: "r-1", installationId: 5, repoId: 100, fullName: "dwit/api", orgId: "org-1", spaceId: "", bareRefs: false, ...over,
});

const estado = (over: Record<string, unknown> = {}) => ({
  configured: true, installations: [{ id: "i-1", installationId: 5, accountLogin: "dwit", orgId: "org-1" }], repos: [repo()], unbound: [], ...over,
});

beforeEach(() => {
  useOrgsStore.setState({ currentOrgId: "org-1" } as never);
  useTasksStore.setState({
    tree: [
      { id: "sp-1", orgId: "org-1", name: "Producto", color: "", folders: [], lists: [] },
      { id: "sp-g", orgId: "org-1", name: "General", color: "", kind: "general", folders: [], lists: [] },
      { id: "sp-x", orgId: "org-2", name: "Ajeno", color: "", folders: [], lists: [] },
    ],
  } as never);
  for (const name of Object.keys(answers)) delete answers[name];
  ask.mockReset().mockImplementation(async (question: { ask: string }) => answers[question.ask]);
  openUrl.mockReset();
});
afterEach(cleanup);

describe("la pestaña GitHub", () => {
  it("sin la App en el servidor lo dice, y no ofrece conectar", async () => {
    answers.gitHub = estado({ configured: false });
    render(<MemoryRouter><OrgGitHub canManage /></MemoryRouter>);
    await waitFor(() => expect(screen.getByText(/(no tiene la github app|doesn't have the github app)/i)).toBeTruthy());
    expect(screen.queryByRole("button", { name: /(conectar|connect)/i })).toBeNull();
  });

  it("conectar abre en el navegador la URL del backend", async () => {
    answers.gitHub = estado({ installations: [], repos: [] });
    answers.gitHubLink = "https://github.com/apps/cac/installations/new?state=s";
    render(<MemoryRouter><OrgGitHub canManage /></MemoryRouter>);
    fireEvent.click(await screen.findByRole("button", { name: /^(conectar github|connect github)$/i }));
    await waitFor(() => expect(openUrl).toHaveBeenCalledWith("https://github.com/apps/cac/installations/new?state=s"));
    expect(ask).toHaveBeenCalledWith({ ask: "gitHubLink", orgId: "org-1" });
  });

  it("un repo se enlaza sólo a un espacio de esta org con tareas", async () => {
    answers.gitHub = estado();
    answers.updateRepo = repo({ spaceId: "sp-1" });
    render(<MemoryRouter><OrgGitHub canManage /></MemoryRouter>);
    const select = await screen.findByLabelText(/dwit\/api/);
    fireEvent.click(select);
    const ofrecidos = (await screen.findAllByRole("option")).map((o) => o.textContent);
    // «Sin enlazar» y Producto: ni el general (sin tareas) ni el de otra org.
    expect(ofrecidos).toHaveLength(2);
    expect(ofrecidos[1]).toBe("Producto");
    fireEvent.keyDown(select, { key: "Escape" });

    // Sin enlazar, `#12` a secas no se enciende.
    expect((screen.getByRole("checkbox", { name: /bare #12/ }) as HTMLInputElement).disabled).toBe(true);

    await pick(select, "Producto");
    await waitFor(() =>
      expect(ask).toHaveBeenCalledWith({ ask: "updateRepo", orgId: "org-1", repo: repo(), change: { spaceId: "sp-1" } }),
    );
    await waitFor(() => expect((screen.getByRole("checkbox", { name: /bare #12/ }) as HTMLInputElement).disabled).toBe(false));
  });

  it("quien no es admin lo ve pero no lo cambia", async () => {
    answers.gitHub = estado({ repos: [repo({ spaceId: "sp-1" })] });
    render(<MemoryRouter><OrgGitHub canManage={false} /></MemoryRouter>);
    const select = await screen.findByLabelText(/dwit\/api/);
    expect(select.hasAttribute("disabled") || select.getAttribute("aria-disabled") === "true" || select.hasAttribute("data-disabled")).toBe(true);
    expect((screen.getByRole("checkbox", { name: /bare #12/ }) as HTMLInputElement).disabled).toBe(true);
    expect(screen.queryByRole("button", { name: /(conectar|connect)/i })).toBeNull();
  });
});

/**
 * Los .md del repo en Documentación (docs as code): sólo con el repo atado,
 * se apagan con su casilla y se sincronizan a mano.
 * Mutantes: la casilla manda siempre `true`; el botón a otra ruta; enseñar
 * la casilla en un repo sin atar.
 */
describe("los docs de un repo", () => {
  it("sin atar no hay casilla de docs", async () => {
    answers.gitHub = estado();
    render(<MemoryRouter><OrgGitHub canManage /></MemoryRouter>);
    await screen.findByLabelText(/dwit\/api/);
    expect(screen.queryByRole("checkbox", { name: /Documentation/ })).toBeNull();
  });

  it("apagarlos lo manda, y «Sincronizar» pide la copia", async () => {
    const atado = repo({ spaceId: "sp-1", showDocs: true, docsSyncedAt: null, docsState: "" });
    answers.gitHub = estado({ repos: [atado] });
    answers.updateRepo = { ...atado, showDocs: false };
    answers.syncRepoDocs = { ...atado, docsState: "ok", docsSyncedAt: "2026-10-13T10:00:00Z" };
    render(<MemoryRouter><OrgGitHub canManage /></MemoryRouter>);

    fireEvent.click(await screen.findByRole("button", { name: /Sync now/ }));
    await waitFor(() =>
      expect(ask).toHaveBeenCalledWith({ ask: "syncRepoDocs", orgId: "org-1", repoId: "r-1" }),
    );

    fireEvent.click(screen.getByRole("checkbox", { name: /Documentation/ }));
    await waitFor(() =>
      expect(ask).toHaveBeenCalledWith({ ask: "updateRepo", orgId: "org-1", repo: answers.syncRepoDocs, change: { showDocs: false } }),
    );
  });
});

/**
 * Una cuenta de GitHub entera trae decenas de repos: se buscan por nombre, y
 * los atados a un espacio van primero.
 * Mutantes: el filtro sin efecto; sin ordenar los atados primero.
 */
describe("muchos repos", () => {
  it("se buscan por nombre, y los atados van primero", async () => {
    answers.gitHub = estado({
        repos: [
          repo({ id: "r-a", fullName: "dwit/aaa" }),
          repo({ id: "r-z", fullName: "dwit/zzz", spaceId: "sp-1", showDocs: true }),
          repo({ id: "r-m", fullName: "dwit/mmm" }),
        ],
      });
    render(<MemoryRouter><OrgGitHub canManage /></MemoryRouter>);
    await screen.findByLabelText(/dwit\/aaa/);
    const names = () => [...document.querySelectorAll("li .font-mono")].map((n) => n.textContent);
    expect(names()).toEqual(["dwit/zzz", "dwit/aaa", "dwit/mmm"]);

    fireEvent.change(screen.getByRole("searchbox", { name: /Find a repository/ }), { target: { value: "MM" } });
    expect(names()).toEqual(["dwit/mmm"]);
    fireEvent.change(screen.getByRole("searchbox", { name: /Find a repository/ }), { target: { value: "nada" } });
    expect(screen.getByText(/No repository with that name/)).toBeTruthy();
  });
});

/**
 * Una instalación sin org (GitHub no devolvió el `state`: la aprobó un owner
 * desde GitHub, como la de CrossfireTheChilamGroup el 5-nov-2026). El backend
 * sólo la manda a un superadmin en persona; aquí se fija que se ate
 * preguntando antes, con sus repos a la vista, y a la ruta de esta org.
 * Roturas que atrapa: atar sin preguntar, no enseñar los repos en la
 * pregunta, otra ruta, o enseñar la sección a quien no administra.
 */
describe("una instalación sin org", () => {
  const huerfana = { unbound: [{ installationId: 9, accountLogin: "CrossfireTheChilamGroup", repos: ["CrossfireTheChilamGroup/crossfire"] }] };

  it("se ata preguntando antes y enseñando sus repos", async () => {
    const { ConfirmProvider } = await import("@/components/ConfirmDialog");
    answers.gitHub = estado(huerfana);
    render(<ConfirmProvider><MemoryRouter><OrgGitHub canManage /></MemoryRouter></ConfirmProvider>);
    fireEvent.click(await screen.findByRole("button", { name: /^(atar a esta organización|link to this organization)$/i }));
    const dialog = await screen.findByRole("dialog");
    expect(dialog.textContent).toContain("CrossfireTheChilamGroup/crossfire");
    expect(ask).not.toHaveBeenCalledWith(expect.objectContaining({ ask: "adoptInstallation" }));
    const botones = Array.from(dialog.querySelectorAll("button")).filter((b) => /^(atar a esta organización|link to this organization)$/i.test(b.textContent ?? ""));
    fireEvent.click(botones[botones.length - 1]);
    await waitFor(() =>
      expect(ask).toHaveBeenCalledWith({ ask: "adoptInstallation", orgId: "org-1", installationId: 9 }),
    );
  });

  it("quien no administra no ve la sección", async () => {
    answers.gitHub = estado(huerfana);
    render(<MemoryRouter><OrgGitHub canManage={false} /></MemoryRouter>);
    await screen.findByLabelText(/dwit\/api/);
    expect(screen.queryByText(/CrossfireTheChilamGroup/)).toBeNull();
  });
});
