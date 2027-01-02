import { afterEach, describe, expect, it, vi } from "vitest";
import { renderHook } from "@testing-library/react";

import { core } from "@/lib/core/bridge";
import { say } from "@/test-core";

/**
 * `org:role`: te cambiaron el papel en una organización. Se renueva el token y
 * se releen las organizaciones (que es lo que `adoptarMembresia` ordena), y se
 * dice cuál es el papel nuevo, no «te han añadido» (que es `org:membership`).
 *
 * Roturas que atrapa: no adoptar el cambio; contestar con el aviso de haber sido añadido; un aviso sin la
 * organización o sin el papel.
 */
const { adoptarMembresia, toast } = vi.hoisted(() => ({
  adoptarMembresia: vi.fn(),
  toast: { info: vi.fn(), error: vi.fn(), success: vi.fn(), message: vi.fn(), warning: vi.fn() },
}));
vi.mock("@/lib/membresia", () => ({ adoptarMembresia }));
vi.mock("sonner", () => ({ toast }));

const { useReportEvents } = await import("./use-report-events");
const { useAuthStore } = await import("@/store/auth.store");
await core.init("");

afterEach(() => {
  vi.clearAllMocks();
});

describe("el evento org:role", () => {
  it("renueva la pertenencia y dice el papel nuevo", async () => {
    useAuthStore.setState({ accessToken: "t" } as never);
    const { unmount } = renderHook(() => useReportEvents());
    say({ kind: "server", state: { event: "org:role", data: JSON.stringify({ orgId: "o1", orgName: "Portento", role: "viewer" }) } });

    expect(adoptarMembresia).toHaveBeenCalledTimes(1);
    expect(toast.info).toHaveBeenCalledTimes(1);
    const text = String(toast.info.mock.calls[0][0]);
    expect(text).toContain("Portento");
    expect(text).toContain("viewer");
    expect(text).not.toMatch(/added|añadido/i);
    unmount();
  });
});
