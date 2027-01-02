import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";

/**
 * El panel de chat de la llamada: «Llamada» y «Canal», cada una donde le
 * toca. Lo que se pide y a qué puerta lo lleva el core (`core/tests/voice.rs`).
 */
vi.mock("@/components/voice/VoiceChat", () => ({
  default: () => <p>hilo del canal</p>,
  LinkifiedText: ({ text }: { text: string }) => <>{text}</>,
}));

const { default: CallChatPanel } = await import("./CallChatPanel");
const { useAuthStore } = await import("@/store/auth.store");
const { useCallChat } = await import("@/store/call-chat.store");

const messages = [
  { id: "m1", sessionId: "cs-1", authorUserId: "u-bea", authorName: "Bea", body: "hola", createdAt: "2026-10-16T10:00:00Z",
    reactions: [{ emoji: "👍", count: 1, mine: false, names: ["Ana"] }] },
  { id: "m2", sessionId: "cs-1", authorUserId: "u-yo", authorName: "Yo", body: "lo mío", createdAt: "2026-10-16T10:01:00Z", reactions: [] },
];
const setOpen = vi.fn();
const post = vi.fn(async () => {});
const withdraw = vi.fn(async () => {});

beforeEach(() => {
  vi.clearAllMocks();
  useCallChat.setState({ messages: messages as never, loading: false, setOpen, post, withdraw });
  useAuthStore.setState({ session: { id: "u-yo", username: "yo" }, accessToken: "t" } as never);
});
afterEach(cleanup);

const mount = (sessionId: string | null, spaceId: string | null, guest = false) =>
  render(<CallChatPanel sessionId={sessionId} spaceId={spaceId} guest={guest} spaceName="pixel" onClose={() => {}} />);

describe("el panel de chat de la llamada", () => {
  it("empieza en la llamada, y el canal está a una pestaña", () => {
    mount("cs-1", "esp-1");
    expect(screen.getByRole("tab", { name: "Call" }).getAttribute("aria-selected")).toBe("true");
    expect(screen.getByText("hola")).toBeTruthy();
    fireEvent.click(screen.getByRole("tab", { name: "Channel chat" }));
    expect(screen.getByText("hilo del canal")).toBeTruthy();
  });

  // Lo que llega mientras se lee no es nuevo; al irse a la otra pestaña, sí.
  it("dice al core cuándo se ve y cuándo deja de verse", () => {
    mount("cs-1", "esp-1");
    expect(setOpen.mock.calls).toEqual([[true]]);
    fireEvent.click(screen.getByRole("tab", { name: "Channel chat" }));
    expect(setOpen.mock.calls).toEqual([[true], [false]]);
  });

  it("sin llamada guardada, sólo el canal; sin canal, sólo la llamada", () => {
    mount(null, "esp-1");
    expect(screen.queryByRole("tab", { name: "Call" })).toBeNull();
    expect(screen.getByText("hilo del canal")).toBeTruthy();
    cleanup();
    mount("cs-1", null);
    expect(screen.queryByRole("tab", { name: "Channel chat" })).toBeNull();
  });

  it("lo escrito va a la llamada", () => {
    mount("cs-1", "esp-1");
    const box = screen.getByPlaceholderText("Message the call");
    fireEvent.change(box, { target: { value: "  apunto esto  " } });
    fireEvent.keyDown(box, { key: "Enter" });
    expect(post).toHaveBeenCalledWith("apunto esto");
  });

  it("sólo lo tuyo se retira", () => {
    mount("cs-1", "esp-1");
    const buttons = screen.getAllByRole("button", { name: "Withdraw" });
    expect(buttons).toHaveLength(1);
    fireEvent.click(buttons[0]);
    expect(withdraw).toHaveBeenCalledWith("m2");
  });
});

// Un invitado no tiene canal, ni llamada guardada que enseñar: sólo el chat.
// Ve las reacciones y no las pone.
describe("el chat del invitado", () => {
  it("sólo la llamada, sin poder reaccionar", () => {
    useAuthStore.setState({ session: null, accessToken: null } as never);
    mount(null, null, true);
    expect(screen.queryByRole("tab", { name: "Channel chat" })).toBeNull();
    expect(screen.getByText("hola")).toBeTruthy();
    expect((screen.getByRole("button", { name: /👍/ }) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.queryByRole("button", { name: "Withdraw" })).toBeNull();
  });
});
