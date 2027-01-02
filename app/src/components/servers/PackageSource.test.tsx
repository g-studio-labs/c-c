import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

const { api } = vi.hoisted(() => ({ api: { get: vi.fn(), put: vi.fn() } }));
vi.mock("@/lib/api", () => ({ api }));
const { confirmMock } = vi.hoisted(() => ({ confirmMock: vi.fn() }));
vi.mock("@/components/ConfirmDialog", () => ({ useConfirm: () => confirmMock }));
vi.mock("sonner", () => ({ toast: { error: vi.fn(), success: vi.fn() } }));
// El desplegable de la app no se abre en jsdom; aquí sólo importa qué se elige.
vi.mock("@/components/ui/picker", () => ({
  default: ({ value, onChange, options, ...rest }: { value: string; onChange: (v: string) => void; options: { value: string; label: string }[]; "aria-label": string }) => (
    <select aria-label={rest["aria-label"]} value={value} onChange={(e) => onChange(e.target.value)}>
      <option value="" />
      {options.map((o) => (
        <option key={o.value} value={o.value}>{o.label}</option>
      ))}
    </select>
  ),
}));

const { default: PackageSource } = await import("./PackageSource");
const i18next = (await import("i18next")).default;
await import("@/lib/i18n");
const en = (await import("@/locales/en/common.json")).default.provisionSource;

const versions = [{ seq: 3, hash: "h3", playbooks: [] }, { seq: 2, hash: "h2", playbooks: [] }];
const server = { id: "srv-1", orgId: "org-1", name: "web-1" };
const onChanged = vi.fn();

beforeEach(async () => {
  await i18next.changeLanguage("en");
  api.get.mockReset().mockImplementation(async (url: string) =>
    url.endsWith("/p1") ? { data: { versions } } : { data: [{ id: "p1", name: "infra", current: versions[0] }] },
  );
  api.put.mockReset().mockResolvedValue({ success: true });
  confirmMock.mockReset().mockResolvedValue(true);
});
afterEach(cleanup);

const source = (busy = false) => <PackageSource server={server} pinned={null} canEdit busy={busy} onChanged={onChanged} />;

describe("package source", () => {
  it("pins the chosen version sending only the package, so the rest of the config is kept", async () => {
    render(source());
    expect(await screen.findByText(en.pickFirst)).toBeTruthy();
    fireEvent.change(screen.getByLabelText(en.package), { target: { value: "p1" } });
    await screen.findByRole("option", { name: /v2/ });
    fireEvent.change(screen.getByLabelText(en.version), { target: { value: "2" } });
    fireEvent.click(screen.getByRole("button", { name: en.pin.replace("{{seq}}", "2") }));
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    expect(api.put).toHaveBeenCalledWith(
      "/api/v1/servers/srv-1/config",
      { packageId: "p1", packageSeq: 2, note: "Package infra v2" },
      true,
    );
  });

  it("pins nothing until the change is confirmed", async () => {
    confirmMock.mockResolvedValue(false);
    render(source());
    fireEvent.change(await screen.findByLabelText(en.package), { target: { value: "p1" } });
    await screen.findByRole("option", { name: /v2/ });
    fireEvent.click(screen.getByRole("button", { name: en.pin.replace("{{seq}}", "3") }));
    await waitFor(() => expect(confirmMock).toHaveBeenCalled());
    await new Promise((r) => setTimeout(r, 0));
    expect(api.put).not.toHaveBeenCalled();
  });

  it("cannot be changed while something runs, and says so", async () => {
    render(source(true));
    expect(await screen.findByText(en.busy)).toBeTruthy();
  });

  it("says the list could not be read and reads it again on demand", async () => {
    api.get.mockRejectedValueOnce(new Error("down"));
    render(source());
    fireEvent.click(await screen.findByRole("button", { name: en.retry }));
    expect(await screen.findByLabelText(en.package)).toBeTruthy();
  });
});
