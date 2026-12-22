import i18next from "i18next";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { answers, asked } from "@/test-core";

/**
 * Qué se lee de una respuesta con error, y qué se hace con ella.
 *
 * El servidor manda dos campos con dos oficios: `message` es la frase para leer
 * —«That list belongs to another organization»— y `error` la etiqueta para el
 * código —`inbox-other-org`—. Se estaba enseñando la etiqueta, así que un 409
 * perfectamente explicado llegaba a la pantalla como «Error: inbox-other-org».
 *
 * Lo otro que se fija aquí es la trampa que casi me llevo por delante:
 * `expired-token` viaja con `message: "Unauthorized"`. Si el texto que se
 * enseña y el que se compara fueran el mismo valor, empezar a mostrar la frase
 * habría dejado de reconocer el token caducado, y quien se quedó sin sesión
 * vería un «Unauthorized» suelto.
 *
 * Renovar es cosa del core (`core/tests/shared_session.rs`): aquí se mira lo que
 * la app hace con lo que él contesta.
 */

const { startCoreSession } = await import("./core-session");
const { api, refreshAccessToken } = await import("@/lib/api");
const { useAuthStore } = await import("@/store/auth.store");
const { useConnectionStore } = await import("@/store/connection.store");

const reply = (status: number, body: unknown) => ({ status, body: JSON.stringify(body) });
const names = () => asked.map(([method]) => method);

beforeEach(async () => {
  for (const key of Object.keys(answers)) delete answers[key];
  await startCoreSession();
  asked.length = 0;
  useConnectionStore.setState({ failures: 0 });
  useAuthStore.setState({ session: { id: "u-1", username: "ana" } as never, accessToken: "un-token" });
});
afterEach(() => vi.unstubAllGlobals());

describe("el texto que llega a la pantalla", () => {
  it("es la frase, no la etiqueta del código", async () => {
    answers.request = reply(409, {
      success: false,
      message: "That list belongs to another organization.",
      error: "inbox-other-org",
    });
    await expect(api.get("/x")).rejects.toThrow("That list belongs to another organization.");
  });

  /**
   * Endpoints viejos que sólo mandan la etiqueta.
   *
   * Esto afirmaba que se enseñaba **la etiqueta** —«no-channel»— con el
   * argumento de que era mejor que un «Request failed» que no dice nada. Sigue
   * siendo el mismo argumento, sólo que ahora hay algo mejor todavía: la
   * etiqueta es la clave del catálogo, así que sale la frase entera y en el
   * idioma de quien mira. Ver `phraseFor` en `server-errors.ts`.
   */
  it("si no hay frase, la etiqueta se traduce en vez de enseñarse cruda", async () => {
    answers.request = reply(400, { success: false, error: "no-channel" });
    await expect(api.get("/x")).rejects.toThrow(i18next.t("errors:no-channel"));
    await expect(api.get("/x")).rejects.not.toThrow("no-channel");
  });

  it("y si no hay ninguna de las dos, algo se dice", async () => {
    answers.request = reply(500, { success: false });
    await expect(api.get("/x")).rejects.toThrow("Request failed");
  });
});

describe("una sesión que se acabó", () => {
  // La comparación va contra `error`, no contra el texto que se enseña.
  it("se reconoce aunque la frase diga otra cosa", async () => {
    answers.request = reply(401, { success: false, message: "Unauthorized", error: "expired-token" });
    await expect(api.get("/x")).rejects.toThrow("session-expired");
  });

  it("y cuando lo dice el core, que no pudo renovar, no es un fallo de red", async () => {
    answers.request = async () => {
      throw Object.assign(new Error("Your session has expired"), { code: "session-expired", status: 401 });
    };
    await expect(api.get("/x")).rejects.toThrow("session-expired");
    expect(useConnectionStore.getState().failures).toBe(0);
  });

  it("no haber llegado al servidor sí lo es", async () => {
    answers.request = async () => {
      throw Object.assign(new Error("no route"), { code: "network-error", status: 0 });
    };
    await expect(api.get("/x")).rejects.toThrow("network-error");
    expect(useConnectionStore.getState().failures).toBe(1);
  });

  // Un 401 que no es por caducidad no saca a nadie.
  it("otro 401 es un error como otro", async () => {
    answers.request = reply(401, { success: false, message: "Unauthorized", error: "invalid-token" });
    await expect(api.get("/x")).rejects.not.toThrow("session-expired");
  });
});

describe("quién manda la petición", () => {
  it("con sesión, el core: la página ni ve el token", async () => {
    const fetchMock = vi.fn();
    vi.stubGlobal("fetch", fetchMock);
    answers.request = reply(200, { success: true, data: [1] });
    await expect(api.post("/x", { a: 1 }, true)).resolves.toEqual({ success: true, data: [1] });
    expect(asked).toEqual([["request", "POST", "/x", '{"a":1}', true]]);
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it("sin sesión, la página, que no puede esperar al core", async () => {
    const fetchMock = vi.fn(async (_url: string, _init: RequestInit) => new Response('{"success":true}'));
    vi.stubGlobal("fetch", fetchMock);
    await api.get("/api/v1/public", false);
    expect(names()).toEqual([]);
    expect(JSON.stringify(fetchMock.mock.calls[0][1]?.headers)).not.toContain("Authorization");
  });
});

/**
 * Una subida la manda la página, con el token del core. Si caducó se renueva
 * diciendo **cuál** falló, y se repite una vez con el que dé.
 */
describe("una subida", () => {
  const expired = () => new Response('{"success":false,"error":"expired-token"}', { status: 401 });
  const tokens = (fetchMock: ReturnType<typeof vi.fn>) =>
    fetchMock.mock.calls.map(([, init]) => (init as { headers: Record<string, string> }).headers.Authorization);

  it("con el token caducado se repite con el que dé el core", async () => {
    const fetchMock = vi.fn().mockResolvedValueOnce(expired());
    fetchMock.mockImplementationOnce(async () => {
      return new Response('{"success":true}');
    });
    vi.stubGlobal("fetch", fetchMock);
    answers.refresh = (refused: string) => {
      useAuthStore.setState({ accessToken: "nuevo" });
      return refused === "un-token" ? "nuevo" : undefined;
    };
    await expect(api.postForm("/files", new FormData())).resolves.toEqual({ success: true });
    expect(tokens(fetchMock)).toEqual(["Bearer un-token", "Bearer nuevo"]);
  });

  it("y si no da ninguno, la sesión se acabó", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => expired()));
    answers.refresh = undefined;
    await expect(api.postForm("/files", new FormData())).rejects.toThrow("session-expired");
  });
});

it("renovar a mano dice qué token hay ahora", async () => {
  answers.refresh = "nuevo";
  await expect(refreshAccessToken()).resolves.toBe("nuevo");
  expect(asked).toEqual([["refresh", "un-token"]]);
});
