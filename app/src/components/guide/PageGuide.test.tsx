import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import PageGuide from "./PageGuide";
import { cardPosition } from "./Tour";
import { provisionGuide } from "@/components/servers/provision-guide";
import { useAuthStore } from "@/store/auth.store";
import { useGuideStore } from "@/store/guide.store";
import { ListChecks } from "lucide-react";
import i18next from "i18next";
import "@/lib/i18n";
import enCommon from "@/locales/en/common.json";

// La tarjeta de pedido de los ejemplos pide confirmar, como en la pantalla.
vi.mock("@/components/ConfirmDialog", () => ({ useConfirm: () => vi.fn() }));

// Lo que un ejemplo intente pedir al servidor o al motor queda apuntado.
const { api, invoke } = vi.hoisted(() => ({ api: { get: vi.fn(), post: vi.fn(), patch: vi.fn(), put: vi.fn() }, invoke: vi.fn() }));
vi.mock("@/lib/api", () => ({ api }));
vi.mock("@tauri-apps/api/core", () => ({ invoke, Channel: class {} }));

const screens = [
  { id: "a", icon: ListChecks, title: "First idea", body: "one" },
  { id: "b", icon: ListChecks, title: "Second idea", body: "two" },
];
const steps = [
  { target: "here", title: "Here it is", body: "x" },
  { target: "nowhere", title: "Not on screen", body: "y" },
  { target: "there", title: "And there", body: "z" },
];

const page = (blocked = false) => (
  <div>
    <div data-guide="here">here</div>
    <div data-guide="there">there</div>
    <PageGuide id="test" screens={screens} steps={steps} blocked={blocked} />
  </div>
);
const as = (id: string) => useAuthStore.setState({ session: { id } } as never);
const g = enCommon.guide;

beforeEach(async () => {
  await i18next.changeLanguage("en");
  useGuideStore.setState({ seen: {} });
  as("u1");
});
afterEach(cleanup);

describe("page guide", () => {
  it("shows up by itself once per person and can be reopened", () => {
    const first = render(page());
    expect(screen.getByText("First idea")).toBeTruthy();
    first.unmount();
    render(page());
    expect(screen.queryByText("First idea")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: g.open }));
    expect(screen.getByText("First idea")).toBeTruthy();
    cleanup();
    as("u2");
    render(page());
    expect(screen.getByText("First idea")).toBeTruthy();
  });

  it("is skipped with one click or with Escape", () => {
    render(page());
    fireEvent.click(screen.getByRole("button", { name: g.skip }));
    expect(screen.queryByText("First idea")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: g.open }));
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    expect(screen.queryByText("First idea")).toBeNull();
  });

  it("never covers a run: it does not open, and closes if one starts", () => {
    const view = render(page(true));
    expect(screen.queryByText("First idea")).toBeNull();
    expect((screen.getByRole("button", { name: g.open }) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText(g.blocked)).toBeTruthy();
    // Sin haber salido, no cuenta como vista.
    view.rerender(page(false));
    expect(screen.getByText("First idea")).toBeTruthy();
    view.rerender(page(true));
    expect(screen.queryByText("First idea")).toBeNull();
    view.rerender(page(false));
    expect(screen.queryByText("First idea")).toBeNull();
  });

  it("does not open by itself over a confirmation that is already there", () => {
    const view = render(
      <div>
        <div role="alertdialog">confirm</div>
        <PageGuide id="test" screens={screens} steps={steps} blocked={false} />
      </div>,
    );
    expect(screen.queryByText("First idea")).toBeNull();
    view.unmount();
    render(page());
    expect(screen.getByText("First idea")).toBeTruthy();
  });

  it("closes the tour with Escape", async () => {
    render(page());
    fireEvent.click(screen.getByRole("button", { name: g.next }));
    fireEvent.click(screen.getByRole("button", { name: g.show }));
    expect(screen.getByTestId("tour-spotlight")).toBeTruthy();
    fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    await waitFor(() => expect(screen.queryByTestId("tour-spotlight")).toBeNull());
  });

  it("does not point at a control that is there but empty", () => {
    render(
      <div>
        <div data-guide="here">here</div>
        <div data-guide="there" />
        <PageGuide id="test" screens={screens} steps={steps} blocked={false} />
      </div>,
    );
    fireEvent.click(screen.getByRole("button", { name: g.next }));
    fireEvent.click(screen.getByRole("button", { name: g.show }));
    expect(screen.getByText("Here it is")).toBeTruthy();
    expect(screen.getByRole("button", { name: g.done })).toBeTruthy();
  });

  it("goes from the slides to a tour of only the controls on screen", () => {
    render(page());
    fireEvent.click(screen.getByRole("button", { name: g.next }));
    fireEvent.click(screen.getByRole("button", { name: g.show }));
    expect(screen.getByText("Here it is")).toBeTruthy();
    expect(screen.getByTestId("tour-spotlight")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: g.next }));
    expect(screen.getByText("And there")).toBeTruthy();
    expect(screen.queryByText("Not on screen")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: g.done }));
    expect(screen.queryByTestId("tour-spotlight")).toBeNull();
  });
});

describe("provisioning guide content", () => {
  const t = ((key: string) => i18next.t(key as "common:guide.open")) as never;

  it("teaches no impossible steps on a phone", () => {
    const phone = provisionGuide(t, true);
    expect(phone.screens.map((s) => s.id)).toEqual(["what", "phone", "phoneApprove"]);
    expect(phone.steps.map((s) => s.target)).toEqual(["requests", "history"]);
    expect(phone.steps[0].body).toBe(enCommon.provisionGuide.tour.requests.phoneBody);
  });

  // Roturas que atrapa: un paso sin su componente, o un ejemplo que se deja
  // pulsar (aprobaría o fijaría de mentira y hablaría con cac).
  it("shows the real component of each step, labelled and inert", () => {
    const { screens: list } = provisionGuide(t, false);
    expect(list.every((s) => !!s.example)).toBe(true);
    render(<PageGuide id="test" screens={list} steps={[]} blocked={false} />);
    for (const id of ["choose", "rehearse", "approve"]) {
      fireEvent.click(screen.getByRole("button", { name: g.next }));
      const example = screen.getByText(g.example).nextElementSibling!;
      expect(example.hasAttribute("inert")).toBe(true);
      const shows = { choose: enCommon.provisionSource.pinned.replace("{{name}}", "infra").replace("{{seq}}", "2"), rehearse: "TASK [firewall]", approve: enCommon.provisionRequests.approve };
      expect(example.textContent).toContain(shows[id as keyof typeof shows]);
    }
    fireEvent.click(screen.getByRole("button", { name: g.next }));
    expect(screen.getByText(g.example).nextElementSibling!.textContent).toContain(g.sampleFailure);
  });

  it("shows every example without asking the server or the engine for anything", () => {
    const { screens: list } = provisionGuide(t, false);
    render(<PageGuide id="test" screens={list} steps={[]} blocked={false} />);
    for (let n = 1; n < list.length; n++) fireEvent.click(screen.getByRole("button", { name: g.next }));
    for (const call of [api.get, api.post, api.patch, api.put, invoke]) expect(call).not.toHaveBeenCalled();
  });

  it("has a written title and body for every screen and step, in both languages", async () => {
    for (const lang of ["en", "es"]) {
      await i18next.changeLanguage(lang);
      for (const phone of [false, true]) {
        const { screens: s, steps: st } = provisionGuide(t, phone);
        for (const item of [...s, ...st]) {
          expect(item.title).not.toContain("provisionGuide");
          expect(item.body).not.toContain("provisionGuide");
        }
      }
    }
  });
});

describe("tour card", () => {
  const view = { width: 390, height: 800 };

  it("goes beside a tall control when there is room, instead of covering it", () => {
    const wide = { width: 1280, height: 800 };
    expect(cardPosition({ top: 20, bottom: 790, left: 16, right: 430 }, wide)).toMatchObject({ left: 442 });
    expect(cardPosition({ top: 20, bottom: 790, left: 850, right: 1260 }, wide)).toMatchObject({ left: 486 });
  });

  it("stays inside a phone window, under the control or above it", () => {
    const under = cardPosition({ top: 10, bottom: 60, left: 300, right: 380 }, view);
    expect(under.left + under.width).toBeLessThanOrEqual(382);
    expect(under).toMatchObject({ top: 72 });
    expect(cardPosition({ top: 700, bottom: 780, left: 0, right: 100 }, view)).toMatchObject({ bottom: 112, left: 8 });
    expect(cardPosition({ top: 20, bottom: 790, left: 0, right: 390 }, view)).toMatchObject({ bottom: 8 });
  });
});
