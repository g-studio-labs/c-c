import { afterEach, describe, expect, it, vi } from "vitest";

import type { VoiceEvent } from "cac-web";

import { createBrowserEngine } from "./browser";

/**
 * Un `livekit-client` de mentira, con lo justo para que el motor hable con él:
 * una sala que guarda sus oyentes para poder dispararlos desde la prueba.
 */
const Source = { Camera: "camera", Microphone: "microphone", ScreenShare: "screen_share", ScreenShareAudio: "screen_share_audio" };
const RoomEvent = {
  ParticipantConnected: "participantConnected",
  ParticipantDisconnected: "participantDisconnected",
  ActiveSpeakersChanged: "activeSpeakersChanged",
  TrackMuted: "trackMuted",
  TrackUnmuted: "trackUnmuted",
  TrackSubscribed: "trackSubscribed",
  TrackUnsubscribed: "trackUnsubscribed",
  LocalTrackPublished: "localTrackPublished",
  LocalTrackUnpublished: "localTrackUnpublished",
  RoomMetadataChanged: "roomMetadataChanged",
  Disconnected: "disconnected",
};
// Un enum numérico de TS, con su vuelta: así lo trae `livekit-client`.
const DisconnectReason: Record<string | number, string | number> = {};
for (const [n, v] of [["UNKNOWN_REASON", 0], ["CLIENT_INITIATED", 1], ["PARTICIPANT_REMOVED", 4], ["ROOM_DELETED", 5]] as const) {
  DisconnectReason[n] = v;
  DisconnectReason[v] = n;
}

function remoto(identity: string, name = identity) {
  return { identity, name, setVolume: vi.fn(), getTrackPublication: () => undefined };
}

/** Una pista abierta: un aparato que graba hasta que alguien la para. */
function device() {
  return { mute: vi.fn(async () => {}), stop: vi.fn() };
}

/** Lo que espera a que la prueba lo suelte: un permiso sin contestar, una negociación. */
function held<T = void>() {
  let letGo!: (v: T) => void;
  let fail!: (e: unknown) => void;
  const promise = new Promise<T>((ok, no) => ((letGo = ok), (fail = no)));
  return { promise, letGo, fail };
}

class FakeRoom {
  static last: FakeRoom;
  handlers = new Map<string, ((...a: unknown[]) => void)[]>();
  metadata = "";
  remoteParticipants = new Map<string, ReturnType<typeof remoto>>();
  localParticipant = {
    identity: "u-ana",
    mic: device(),
    camera: device(),
    screen: [device(), device()],
    createTracks: vi.fn(async (o: { video?: unknown }): Promise<unknown[]> => [
      o.video ? this.localParticipant.camera : this.localParticipant.mic,
    ]),
    createScreenTracks: vi.fn(async (_o: unknown): Promise<unknown[]> => this.localParticipant.screen),
    publishTrack: vi.fn(async (_t: unknown) => {}),
    unpublishTrack: vi.fn(async (_t: unknown) => {}),
    setMicrophoneEnabled: vi.fn(async (_on: boolean) => {}),
    setCameraEnabled: vi.fn(async (_on: boolean) => {}),
    setScreenShareEnabled: vi.fn(async (_on: boolean) => {}),
    getTrackPublication: (_s?: unknown): unknown => undefined,
  };
  opts: Record<string, unknown> | undefined;
  constructor(opts?: Record<string, unknown>) {
    this.opts = opts;
    FakeRoom.last = this;
  }
  on(ev: string, cb: (...a: unknown[]) => void) {
    this.handlers.set(ev, [...(this.handlers.get(ev) ?? []), cb]);
    return this;
  }
  fire(ev: string, ...a: unknown[]) {
    for (const cb of this.handlers.get(ev) ?? []) cb(...a);
  }
  connect = vi.fn(async () => {});
  startAudio = vi.fn(async () => {});
  disconnect = vi.fn(async () => this.fire(RoomEvent.Disconnected, DisconnectReason.CLIENT_INITIATED));
  getActiveDevice = () => undefined;
  switchActiveDevice = vi.fn(async () => true);
}

const fakeLK = {
  Room: FakeRoom,
  RoomEvent,
  DisconnectReason,
  Track: { Source, Kind: { Audio: "audio", Video: "video" } },
};

async function entrar(antes?: (r: FakeRoom) => void) {
  const eventos: VoiceEvent[] = [];
  const engine = createBrowserEngine(async () => fakeLK as never);
  // La sala se crea dentro de `join`; lo que ya había antes de conectar se
  // prepara en cuanto existe, antes de que `connect` conteste.
  engine.listen((e) => eventos.push(e));
  const p = engine.join("wss://rtc.example", "jwt", true);
  await Promise.resolve();
  await Promise.resolve();
  if (antes) antes(FakeRoom.last);
  const yo = await p;
  return { engine, eventos, room: FakeRoom.last, yo };
}

describe("el motor del navegador", () => {
  // Quien entra con la grabación en marcha no ve ningún «cambio» del
  // metadata: ya estaba puesto. El mutante que mata: no leer el inicial.
  it("quien llega tarde ve el REC que ya estaba", async () => {
    const { eventos } = await entrar((r) => {
      r.metadata = JSON.stringify({ recording: { id: "rec-1", by: "u-bea", since: "2026-10-08T00:00:00Z" } });
    });
    expect(eventos).toContainEqual({
      kind: "recording", active: true, id: "rec-1", by: "u-bea", since: "2026-10-08T00:00:00Z",
    });
  });

  // Los nombres de los motivos son los del motor de Rust: el store sólo
  // conoce ésos. El mutante que mata: emitir `PARTICIPANT_REMOVED` tal cual.
  it("que te saquen se dice como lo dice el motor de escritorio", async () => {
    const { eventos, room } = await entrar();
    room.fire(RoomEvent.Disconnected, DisconnectReason.PARTICIPANT_REMOVED);
    expect(eventos[eventos.length - 1]).toEqual({ kind: "disconnected", reason: "ParticipantRemoved" });
  });

  // Salir tú no es un error que enseñar.
  it("salir no avisa de nada", async () => {
    const { engine, eventos } = await entrar();
    const antes = eventos.length;
    await engine.leave();
    expect(eventos.slice(antes).filter((e) => e.kind === "disconnected")).toEqual([]);
  });

  // «Quién habla» es de los demás; lo tuyo va aparte. Mezclarlos encendería
  // tu propio recuadro con el criterio del servidor (ver `hablandoYo`).
  it("quién habla no te incluye, y lo tuyo va aparte", async () => {
    const { eventos, room } = await entrar();
    room.fire(RoomEvent.ActiveSpeakersChanged, [{ identity: "u-ana" }, { identity: "guest:g1" }]);
    expect(eventos).toContainEqual({ kind: "speaking", identities: ["guest:g1"] });
    expect(eventos).toContainEqual({ kind: "selfSpeaking", speaking: true });
  });

  // El audio de los demás no suena solo: necesita un elemento. Sin esto la
  // llamada conecta y no se oye a nadie.
  it("el audio de los demás se cuelga de la página para que suene", async () => {
    const { room } = await entrar();
    const el = document.createElement("audio");
    const track = { kind: "audio", attach: vi.fn(() => el), detach: vi.fn() };
    const p = remoto("guest:g1");
    room.fire(RoomEvent.TrackSubscribed, track, { trackSid: "TR_1", source: Source.Microphone }, p);
    expect(track.attach).toHaveBeenCalled();
    expect(document.body.contains(el)).toBe(true);
    room.fire(RoomEvent.TrackUnsubscribed, track, { trackSid: "TR_1", source: Source.Microphone }, p);
    expect(document.body.contains(el)).toBe(false);
  });

  // Sordo es no oír a nadie, tampoco a quien entra después.
  it("con la sordera puesta, quien entra llega en silencio", async () => {
    const { engine, room } = await entrar();
    engine.setDeaf(true);
    const p = remoto("guest:g2");
    room.fire(RoomEvent.ParticipantConnected, p);
    expect(p.setVolume).toHaveBeenCalledWith(0, Source.Microphone);
  });

  // Dejar de compartir desde el navegador tiene que llegar al store.
  it("tu pantalla retirada desde el navegador se avisa", async () => {
    const { eventos, room } = await entrar();
    room.fire(RoomEvent.LocalTrackUnpublished, { source: Source.ScreenShare });
    expect(eventos[eventos.length - 1]).toEqual({ kind: "video", identity: "u-ana", source: "Screen", enabled: false });
  });

  // Los que ya estaban dentro aparecen al entrar, con su nombre.
  it("los que ya estaban aparecen al entrar", async () => {
    const { eventos } = await entrar((r) => {
      r.remoteParticipants.set("guest:g1", remoto("guest:g1", "Ana López"));
    });
    expect(eventos).toContainEqual({ kind: "joined", identity: "guest:g1", name: "Ana López" });
  });
});

/**
 * La supresión de ruido en la web: el navegador la hace, y el interruptor de
 * los ajustes la apaga igual que en el escritorio (ruido y ganancia; el eco se
 * queda siempre). Antes de entrar, en las opciones de la sala; dentro de la
 * llamada, reiniciando la pista del micro.
 */
describe("la supresión de ruido en la web", () => {
  const capturaDe = (r: FakeRoom) => r.opts?.audioCaptureDefaults as Record<string, unknown>;

  it("por defecto encendida, con el eco siempre puesto", async () => {
    const { room } = await entrar();
    expect(capturaDe(room)).toMatchObject({ noiseSuppression: true, autoGainControl: true, echoCancellation: true });
  });

  it("apagada antes de entrar, la sala nace sin ella (y con el eco)", async () => {
    const engine = createBrowserEngine(async () => fakeLK as never);
    await engine.join("wss://rtc.example", "jwt", false);
    expect(capturaDe(FakeRoom.last)).toMatchObject({ noiseSuppression: false, autoGainControl: false, echoCancellation: true });
  });

  it("dentro de la llamada se aplica en caliente al micro", async () => {
    const restartTrack = vi.fn(async () => {});
    const { engine, room } = await entrar((r) => {
      r.localParticipant.getTrackPublication = (s?: unknown) =>
        s === Source.Microphone ? { track: { restartTrack } } : undefined;
    });
    void room;
    engine.setNoiseSuppression(false);
    expect(restartTrack).toHaveBeenCalledWith(expect.objectContaining({ noiseSuppression: false, echoCancellation: true }));
  });
});

/**
 * Lo que el core da por hecho del motor (`VoiceEngine` en `core/src/voice.rs`).
 */
describe("what the core counts on", () => {
  it("goes in with the microphone closed", async () => {
    const { room } = await entrar();
    const { mic, publishTrack, setMicrophoneEnabled } = room.localParticipant;
    expect(publishTrack).toHaveBeenCalledWith(mic);
    expect(mic.mute.mock.invocationCallOrder[0]).toBeLessThan(publishTrack.mock.invocationCallOrder[0]);
    expect(setMicrophoneEnabled).not.toHaveBeenCalled();
  });

  it("without a microphone it says why", async () => {
    await expect(
      entrar((r) => {
        r.localParticipant.createTracks.mockRejectedValue(Object.assign(new Error("x"), { name: "NotFoundError" }));
      }),
    ).rejects.toThrow("voice-no-mic");
  });

  // The core hangs up the connection that came late as well, and by then there
  // may be another room.
  it("hanging up an entry that came late leaves the new room alone", async () => {
    const engine = createBrowserEngine(async () => fakeLK as never);
    let connect = () => {};
    const slow = engine.join("wss://rtc.example", "one", true);
    await Promise.resolve();
    await Promise.resolve();
    const first = FakeRoom.last;
    first.connect.mockImplementation(async () => {});
    first.startAudio.mockReturnValue(new Promise<void>((r) => (connect = r)));
    await engine.leave();
    const second = await engine.join("wss://rtc.example", "two", true).then(() => FakeRoom.last);
    connect();
    await expect(slow).rejects.toThrow();
    await engine.leave();
    expect(second.disconnect).not.toHaveBeenCalled();
    await engine.leave();
    expect(second.disconnect).toHaveBeenCalledTimes(1);
  });

  it("what an abandoned room says is not of the one there is now", async () => {
    const { engine, eventos, room } = await entrar();
    await engine.join("wss://rtc.example", "two", true);
    const before = eventos.length;
    room.fire(RoomEvent.ParticipantConnected, remoto("u-old"));
    room.fire(RoomEvent.Disconnected, DisconnectReason.PARTICIPANT_REMOVED);
    expect(eventos.slice(before)).toEqual([]);
  });

  it("tells the camera is on when it is, and why when it is not", async () => {
    const { engine, eventos, room } = await entrar();
    const before = eventos.length;
    engine.setCamera(true);
    await vi.waitFor(() =>
      expect(eventos.slice(before)).toEqual([{ kind: "video", identity: "u-ana", source: "Camera", enabled: true }]),
    );
    room.localParticipant.createScreenTracks.mockRejectedValue(Object.assign(new Error("x"), { name: "NotAllowedError" }));
    engine.shareScreen();
    await vi.waitFor(() =>
      expect(eventos[eventos.length - 1]).toEqual({ kind: "videoFailed", source: "Screen", code: "voice-share-refused-web" }),
    );
  });

  // Whoever turns it off before answering the permission wants it off.
  it("turning the camera off while it was coming on wins", async () => {
    const { engine, eventos, room } = await entrar();
    const before = eventos.length;
    const permission = held<unknown[]>();
    const { camera, createTracks, publishTrack } = room.localParticipant;
    createTracks.mockReturnValueOnce(permission.promise);
    engine.setCamera(true);
    await vi.waitFor(() => expect(createTracks).toHaveBeenCalledTimes(2));
    engine.setCamera(false);
    permission.letGo([camera]);
    await vi.waitFor(() =>
      expect(eventos.slice(before)).toEqual([{ kind: "video", identity: "u-ana", source: "Camera", enabled: false }]),
    );
    expect(camera.stop).toHaveBeenCalled();
    expect(publishTrack).not.toHaveBeenCalledWith(camera);
  });

  it("a camera that did not turn off is still told as on", async () => {
    const { engine, eventos, room } = await entrar();
    room.localParticipant.setCameraEnabled.mockRejectedValue(new Error("busy"));
    const before = eventos.length;
    engine.setCamera(false);
    await vi.waitFor(() => expect(eventos.slice(before).map((e) => e.kind)).toEqual(["video", "videoFailed"]));
    expect(eventos[before]).toMatchObject({ enabled: true });
  });
});

/**
 * Lo que se abre se cierra, acabe como acabe. `disconnect()` de LiveKit sólo
 * para lo publicado: lo que se quedó a medias seguiría grabando.
 */
describe("nothing stays open", () => {
  const denied = () => Object.assign(new Error("x"), { name: "NotAllowedError" });

  /** Una entrada parada justo donde diga `at`. */
  async function enteringWith(at: (r: FakeRoom) => void) {
    const engine = createBrowserEngine(async () => fakeLK as never);
    const entry = engine.join("wss://rtc.example", "one", true);
    const ended = entry.then(() => "in", (e: Error) => e.message);
    await Promise.resolve();
    await Promise.resolve();
    at(FakeRoom.last);
    return { engine, ended, room: FakeRoom.last, me: FakeRoom.last.localParticipant };
  }

  it("the microphone that could not be published is closed, and it says why", async () => {
    const { ended, me } = await enteringWith((r) =>
      r.localParticipant.publishTrack.mockRejectedValue(new Error("insufficient permissions")),
    );
    expect(await ended).toBe("insufficient permissions");
    expect(me.mic.stop).toHaveBeenCalled();
  });

  it("nor does the one that could not be closed before publishing it", async () => {
    const { ended, me } = await enteringWith((r) => r.localParticipant.mic.mute.mockRejectedValue(new Error("mute")));
    expect(await ended).toBe("mute");
    expect(me.mic.stop).toHaveBeenCalled();
    expect(me.publishTrack).not.toHaveBeenCalled();
  });

  it("hanging up while the permission is on screen closes what it opens", async () => {
    const permission = held<unknown[]>();
    const { engine, ended, me } = await enteringWith((r) =>
      r.localParticipant.createTracks.mockReturnValue(permission.promise),
    );
    await vi.waitFor(() => expect(me.createTracks).toHaveBeenCalled());
    await engine.leave();
    permission.letGo([me.mic]);
    expect(await ended).toBe("voice-abandoned");
    expect(me.mic.stop).toHaveBeenCalled();
    expect(me.publishTrack).not.toHaveBeenCalled();
  });

  // Publicar puede tardar quince segundos en rendirse: no se le espera.
  it.each([
    ["hanging up", (engine: ReturnType<typeof createBrowserEngine>) => void engine.leave()],
    ["moving to another room", (engine: ReturnType<typeof createBrowserEngine>) => void engine.join("wss://rtc.example", "two", true)],
    ["being cut off", (_: unknown, room: FakeRoom) => room.fire(RoomEvent.Disconnected, DisconnectReason.ROOM_DELETED)],
  ])("%s while it is being published closes it at once", async (_, go) => {
    const { engine, me, room } = await enteringWith((r) =>
      r.localParticipant.publishTrack.mockReturnValue(new Promise(() => {})),
    );
    await vi.waitFor(() => expect(me.publishTrack).toHaveBeenCalled());
    expect(me.mic.stop).not.toHaveBeenCalled();
    go(engine, room);
    expect(me.mic.stop).toHaveBeenCalled();
  });

  // Dada por buena, el core la colgaría, y para entonces la sala es otra.
  it("an entry that was published after moving on is not taken as good, and the new room stays", async () => {
    const publishing = held();
    const { engine, ended, me } = await enteringWith((r) =>
      r.localParticipant.publishTrack.mockReturnValue(publishing.promise),
    );
    await vi.waitFor(() => expect(me.publishTrack).toHaveBeenCalled());
    await engine.leave();
    await engine.join("wss://rtc.example", "two", true);
    const second = FakeRoom.last;
    publishing.letGo();
    expect(await ended).toBe("voice-abandoned");
    await engine.leave(); // the core's, for the late one
    expect(second.disconnect).not.toHaveBeenCalled();
  });

  it("whoever hung up while it connected is not asked for the microphone", async () => {
    const connecting = held();
    const { engine, ended, me } = await enteringWith((r) => r.startAudio.mockReturnValue(connecting.promise));
    await engine.leave();
    connecting.letGo();
    expect(await ended).toBe("voice-abandoned");
    expect(me.createTracks).not.toHaveBeenCalled();
  });

  it("whoever hung up before LiveKit loaded does not go in, and the next call is left alone", async () => {
    const loading = held<never>();
    const load = vi.fn(async () => fakeLK as never).mockReturnValueOnce(loading.promise);
    const engine = createBrowserEngine(load);
    const ended = engine.join("wss://rtc.example", "one", true).then(() => "in", (e: Error) => e.message);
    await engine.leave();
    await engine.join("wss://rtc.example", "two", true);
    const second = FakeRoom.last;
    loading.fail(new Error("offline"));
    expect(await ended).toBe("offline");
    await engine.leave(); // the core's, for the late one
    expect(second.disconnect).not.toHaveBeenCalled();

    const other = held<never>();
    const again = createBrowserEngine(() => other.promise);
    const late = again.join("wss://rtc.example", "three", true).then(() => "in", (e: Error) => e.message);
    await again.leave();
    other.letGo(fakeLK as never);
    expect(await late).toBe("voice-abandoned");
    expect(FakeRoom.last).toBe(second);
  });

  const camera = { source: "Camera", on: (e: ReturnType<typeof createBrowserEngine>) => e.setCamera(true), ask: "createTracks" } as const;
  const screen = { source: "Screen", on: (e: ReturnType<typeof createBrowserEngine>) => e.shareScreen(), ask: "createScreenTracks" } as const;
  const tracksOf = (r: FakeRoom, source: string) =>
    source === "Camera" ? [r.localParticipant.camera] : r.localParticipant.screen;

  it.each([camera, screen])("$source: what could not be published is closed and taken out", async ({ source, on }) => {
    const { engine, eventos, room } = await entrar();
    const tracks = tracksOf(room, source);
    room.localParticipant.publishTrack.mockImplementation(async (t) => {
      if (t === tracks[tracks.length - 1]) throw new Error("insufficient permissions");
    });
    on(engine);
    await vi.waitFor(() =>
      expect(eventos[eventos.length - 1]).toEqual({ kind: "videoFailed", source, code: "insufficient permissions" }),
    );
    for (const track of tracks) {
      expect(track.stop).toHaveBeenCalled();
      expect(room.localParticipant.unpublishTrack).toHaveBeenCalledWith(track);
    }
  });

  it.each([camera, screen])("$source: hanging up while choosing closes what was chosen", async ({ source, on, ask }) => {
    const { engine, room } = await entrar();
    const tracks = tracksOf(room, source);
    const permission = held<unknown[]>();
    room.localParticipant[ask].mockReturnValue(permission.promise);
    on(engine);
    await vi.waitFor(() => expect(room.localParticipant[ask]).toHaveBeenLastCalledWith(expect.anything()));
    await engine.leave();
    permission.letGo(tracks);
    await vi.waitFor(() => tracks.forEach((track) => expect(track.stop).toHaveBeenCalled()));
    for (const track of tracks) expect(room.localParticipant.publishTrack).not.toHaveBeenCalledWith(track);
  });

  it.each([camera, screen])("$source: hanging up while it is published closes it at once", async ({ source, on }) => {
    const { engine, room } = await entrar();
    const tracks = tracksOf(room, source);
    room.localParticipant.publishTrack.mockReturnValue(new Promise(() => {}));
    on(engine);
    await vi.waitFor(() => expect(room.localParticipant.publishTrack).toHaveBeenCalledWith(tracks[0]));
    void engine.leave();
    for (const track of tracks) expect(track.stop).toHaveBeenCalled();
  });

  it("closing the dialog of the camera leaves nothing and says why", async () => {
    const { engine, eventos, room } = await entrar();
    room.localParticipant.createTracks.mockRejectedValue(denied());
    engine.setCamera(true);
    await vi.waitFor(() =>
      expect(eventos[eventos.length - 1]).toEqual({ kind: "videoFailed", source: "Camera", code: "voice-camera-denied-web" }),
    );
    expect(room.localParticipant.publishTrack).toHaveBeenCalledTimes(1);
  });

  it("the camera that is already published is turned on again, not opened twice", async () => {
    const { engine, room } = await entrar((r) => {
      r.localParticipant.getTrackPublication = (s?: unknown) => (s === Source.Camera ? {} : undefined);
    });
    engine.setCamera(true);
    await vi.waitFor(() => expect(room.localParticipant.setCameraEnabled).toHaveBeenCalledWith(true, undefined));
    expect(room.localParticipant.createTracks).toHaveBeenCalledTimes(1);
  });

  // Quitar el silencio, cambiar de micrófono o el ruido vuelven a pedir el
  // aparato, y LiveKit lo abre aunque la sala ya no esté.
  it.each([
    ["unmuting", (r: FakeRoom, until: Promise<void>) => void r.localParticipant.setMicrophoneEnabled.mockReturnValue(until), (e: ReturnType<typeof createBrowserEngine>) => e.setMic(true)],
    ["another microphone", (r: FakeRoom, until: Promise<void>) => void r.switchActiveDevice.mockReturnValue(until as never), (e: ReturnType<typeof createBrowserEngine>) => void e.setDevice("mic", "usb")],
    ["the noise", (r: FakeRoom, until: Promise<void>) => void (r.localParticipant.getTrackPublication = (): unknown => ({ track: { restartTrack: () => until } })), (e: ReturnType<typeof createBrowserEngine>) => e.setNoiseSuppression(false)],
  ])("%s that ends after hanging up is closed again", async (_, hold, act) => {
    const { engine, room } = await entrar();
    const { mic } = room.localParticipant;
    const reopening = held();
    hold(room, reopening.promise);
    act(engine);
    await engine.leave();
    mic.stop.mockClear();
    reopening.letGo();
    await vi.waitFor(() => expect(mic.stop).toHaveBeenCalled());
  });
});

describe("the meter", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  // Pregunta varias veces por segundo, y el permiso puede tardar en contestarse.
  it("opens one microphone however many times it is asked, and closes it when nobody looks", async () => {
    vi.useFakeTimers();
    const permission = held();
    const opened: { stop: ReturnType<typeof vi.fn> }[] = [];
    const getUserMedia = vi.fn(async () => {
      await permission.promise;
      const track = { stop: vi.fn(), readyState: "live", label: "Mic", getSettings: () => ({}) };
      opened.push(track);
      return { getAudioTracks: () => [track] };
    });
    vi.stubGlobal("navigator", { mediaDevices: { getUserMedia } });
    vi.stubGlobal("MediaStream", class {});
    vi.stubGlobal("AudioContext", class {
      sampleRate = 48000;
      createAnalyser = () => ({ fftSize: 0, getFloatTimeDomainData: () => {} });
      createMediaStreamSource = () => ({ connect: () => {} });
      close = async () => {};
    });
    const engine = createBrowserEngine(async () => fakeLK as never);
    const readings = [engine.micLevel(), engine.micLevel(), engine.micLevel()];
    permission.letGo();
    for (const reading of await Promise.all(readings)) expect(reading.error).toBeNull();
    expect(opened).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(3000);
    expect(opened[0].stop).toHaveBeenCalled();
  });
});
