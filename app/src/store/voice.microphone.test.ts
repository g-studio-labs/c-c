import { beforeEach, describe, expect, it, vi } from "vitest";

// La tienda y el motor del navegador de verdad, sobre un `livekit-client` de
// mentira que apunta lo que recibiría otro participante de cada sala.
const { post, sfu } = vi.hoisted(() => ({
  post: vi.fn(),
  sfu: {
    /** Cada vez que el micrófono quedó abierto o cerrado para los demás. */
    seen: [] as string[],
    /** Lo que tarda el permiso en contestar. */
    permission: null as Promise<void> | null,
    denied: false,
    /** A qué volumen se oye a quien ya estaba. */
    volume: 1,
    disconnect: null as ((reason: number) => void) | null,
  },
}));
vi.mock("@/lib/platform", () => ({ isWebBuild: true, isTauri: false, isWeb: true, openExternal: vi.fn() }));
vi.mock("@/lib/api", () => ({ api: { post, get: vi.fn(), delete: vi.fn(async () => ({ success: true })) } }));
vi.mock("livekit-client", () => {
  const named = new Proxy({}, { get: (_t, name) => String(name) });
  class Room {
    name = "";
    metadata = "";
    remoteParticipants = new Map([["u-bea", { identity: "u-bea", name: "Bea", getTrackPublication: () => undefined, setVolume: (volume: number) => (sfu.volume = volume) }]]);
    published = false;
    localParticipant = {
      identity: "u-ana",
      getTrackPublication: () => undefined,
      setMicrophoneEnabled: async (on: boolean) => {
        if (!on && !this.published) return;
        if (on && sfu.permission) await sfu.permission;
        if (on && sfu.denied) throw Object.assign(new Error("denied"), { name: "NotAllowedError" });
        this.published = true;
        sfu.seen.push(`${this.name} ${on ? "open" : "closed"}`);
      },
    };
    on(event: string, listener: (reason: number) => void) {
      if (event === "Disconnected") sfu.disconnect = listener;
      return this;
    }
    connect = async (_url: string, token: string) => {
      this.name = token;
    };
    startAudio = async () => {};
    disconnect = async () => {};
  }
  return { Room, RoomEvent: named, DisconnectReason: { 4: "PARTICIPANT_REMOVED" }, Track: { Source: named, Kind: named } };
});

import { useVoice } from "./voice.store";

const voice = () => useVoice.getState();

/** Entra con el pase retenido hasta que la prueba lo suelta. */
async function whileConnecting(space: string, choose: () => Promise<void>) {
  let release = () => {};
  post.mockImplementationOnce(async () => {
    await new Promise<void>((resolve) => (release = resolve));
    return pass(space);
  });
  const joining = voice().entrar(space);
  await vi.waitFor(() => expect(voice().estado).toBe("entrando"));
  await choose();
  release();
  await joining;
}

const pass = (space: string) => ({ success: true, data: { url: "wss://rtc.example", token: space, room: space } });

beforeEach(async () => {
  post.mockImplementation(async (path: string) => pass(path.split("/")[4]));
  sfu.permission = null;
  sfu.denied = false;
  sfu.volume = 1;
  await voice().salir();
  sfu.seen = [];
});

// Lo que la persona elige sobre su micrófono manda, esté o no dentro ya.
describe("el micrófono, visto desde otro participante", () => {
  // La rotura que atrapa: que se entre sin que nadie te oiga.
  it("quien no tocó nada entra con él abierto", async () => {
    await voice().entrar("a");
    expect(sfu.seen).toEqual(["a open"]);
    expect(voice().mic).toBe(true);
  });

  // La rotura que atrapa: abrirlo al terminar de conectar sin mirar lo elegido.
  it("quien se silencia mientras conecta entra silenciado", async () => {
    await whileConnecting("a", () => voice().alternarMic());
    expect(sfu.seen).toEqual([]);
    expect([voice().estado, voice().mic, voice().mudos["u-ana"]]).toEqual(["dentro", false, true]);
    await voice().alternarMic();
    expect(sfu.seen).toEqual(["a open"]);
  });

  it("quien se ensordece mientras conecta entra sordo y silenciado", async () => {
    await whileConnecting("a", () => voice().alternarSordera());
    expect(sfu.seen).toEqual([]);
    expect([voice().estado, voice().mic, voice().sordo]).toEqual(["dentro", false, true]);
    expect(sfu.volume).toBe(0);
  });

  it("sigue cerrado al cambiar de sala, tras un corte y al reintentar", async () => {
    await voice().entrar("a");
    await voice().alternarMic();
    sfu.seen = [];
    await voice().entrar("b");
    expect(voice().mic).toBe(false);
    await voice().entrarEnReunion("m1");
    expect(voice().mic).toBe(false);
    sfu.disconnect!(4);
    expect(voice().estado).toBe("fuera");
    post.mockResolvedValueOnce({ success: false, error: "no" });
    await voice().entrar("a");
    await voice().entrar("a");
    expect([voice().estado, voice().mic]).toEqual(["dentro", false]);
    expect(sfu.seen).toEqual([]);
  });

  // La puerta de los invitados lo cierra antes de entrar.
  it("un invitado que lo cerró antes de entrar no lo abre ni un momento", async () => {
    await voice().alternarMic();
    await voice().entrarComoInvitado({ url: "wss://rtc.example", token: "meet", room: "meet", identity: "g1", name: "Ana", pass: "p", title: "Demo" });
    expect(sfu.seen).toEqual([]);
    expect([voice().estado, voice().mic]).toEqual(["dentro", false]);
  });

  // La rotura que atrapa: arrastrarlo para siempre a la siguiente llamada.
  it("colgar a mano lo olvida", async () => {
    await voice().entrar("a");
    await voice().alternarMic();
    await voice().salir();
    sfu.seen = [];
    await voice().entrar("b");
    expect(sfu.seen).toEqual(["b open"]);
  });

  // El navegador pregunta por el permiso al abrirlo, y ahí se puede tardar.
  it("cerrarlo mientras el permiso no contesta lo deja cerrado", async () => {
    let allow = () => {};
    sfu.permission = new Promise((resolve) => (allow = resolve));
    const joining = voice().entrar("a");
    await vi.waitFor(() => expect(voice().yo).toBe("u-ana"));
    await vi.waitFor(() => expect(voice().estado).toBe("dentro"));
    await voice().alternarMic();
    allow();
    await joining;
    expect(sfu.seen[sfu.seen.length - 1]).toBe("a closed");
    expect(voice().mic).toBe(false);
  });

  // La rotura que atrapa: decir «se te oye» sin micrófono.
  it("si al abrirlo se niega el permiso, sigue cerrado y se dice", async () => {
    await whileConnecting("a", () => voice().alternarMic());
    sfu.denied = true;
    await voice().alternarMic();
    expect([voice().estado, voice().mic]).toEqual(["dentro", false]);
    expect(voice().error).toBeTruthy();
  });
});
