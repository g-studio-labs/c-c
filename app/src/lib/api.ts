import { core, isSessionExpired, type Reply } from "@/lib/core/bridge";
import { phraseFor } from "@/lib/server-errors";
import { convertHeicInForm } from "@/lib/heic";

import { useAuthStore } from "@/store/auth.store";
import { useConnectionStore } from "@/store/connection.store";

const BASE_URL = import.meta.env.VITE_API_URL ?? "https://cac.guz-studio.dev";

type RequestOptions = { method?: string; body?: string; auth?: boolean };

/**
 * El error del servidor, con su código puesto además de su frase.
 *
 * La frase es para leer y está **traducida**, así que reconocer un caso concreto
 * mirándola funciona en un idioma y falla en el otro — y falla en silencio, que
 * es el peor sitio donde puede estar ese fallo. El código no se traduce.
 *
 * Sigue siendo un `Error` corriente: quien no necesite el código lo trata como
 * siempre.
 */
export interface ErrorDeApi extends Error {
  code?: string;
}

export function serverError(codigo: string, mensaje: string): ErrorDeApi {
  const e: ErrorDeApi = new Error(phraseFor(codigo, mensaje));
  e.code = codigo;
  return e;
}

/** El código que trajo un error del servidor, si lo trajo. */
export function codigoDe(e: unknown): string {
  return (e as ErrorDeApi | null)?.code ?? "";
}

/** Body parsing is the caller's job everywhere; empty bodies are normal. */
function parse(reply: Reply): any {
  if (!reply.body) return {};
  try {
    return JSON.parse(reply.body);
  } catch {
    return { error: reply.body.slice(0, 200) };
  }
}

/**
 * Renueva el core, que es quien tiene el refresh: una sola vez aunque lo pidan
 * muchos, y guardando el par nuevo antes de usarlo. Se le dice con qué token
 * falló: si ya hay otro, es ése, y no gasta uno más.
 */
async function tryRefresh(refused = useAuthStore.getState().accessToken): Promise<string | null> {
  try {
    return await core.refresh(refused);
  } catch {
    return null;
  }
}

/**
 * Toda llamada va por el core, en el escritorio y en la web.
 *
 * El core pone el token, renueva si caducó y repite la llamada, y reintenta
 * una vez si el socket estaba muerto. Vuelve la respuesta tal cual, con su
 * estado.
 */
async function dispatchRequest<T>(
  path: string,
  { method = "GET", body, auth = false }: RequestOptions,
  parseBody: (reply: Reply) => T,
): Promise<T> {
  let reply: Reply;
  try {
    reply = await core.request(method, path, body, auth);
  } catch (e) {
    // El core no pudo renovar; lo demás es que no hubo respuesta.
    if (isSessionExpired(e)) throw new Error("session-expired");
    useConnectionStore.getState().markFail("Can't reach the server");
    throw new Error("network-error");
  }
  return settle<T>(reply, parseBody, auth);
}

async function request<T>(path: string, options: RequestOptions = {}): Promise<T> {
  return dispatchRequest<T>(path, options, (reply) => parse(reply) as T);
}

async function requestText(path: string, auth = true): Promise<string> {
  return dispatchRequest<string>(path, { auth }, (reply) => reply.body);
}

/**
 * Qué hacer con una respuesta: marcar la conexión, y devolver el cuerpo o
 * lanzar el error del servidor.
 */
function settle<T>(reply: Reply, parseBody: (reply: Reply) => T, auth: boolean): T {
  // A 5xx is a degraded backend, not a successful round trip — a reachable
  // gateway in front of a dead API would otherwise read as healthy.
  if (reply.status >= 500) useConnectionStore.getState().markFail(`Server error (${reply.status})`);
  else useConnectionStore.getState().markOk();

  if (reply.status >= 400) {
    const json = parse(reply);
    /**
     * Dos campos con dos oficios, y hay que no confundirlos.
     *
     * `message` es la frase para leer —«That list belongs to another
     * organization»— y `error` la etiqueta para el código —`inbox-other-org`—.
     * Lo que se enseñaba era la etiqueta, así que un 409 perfectamente
     * explicado llegaba a la pantalla como «Error: inbox-other-org».
     *
     * Y el `detalle` se lee **aparte**, no del texto que se enseña. Con un solo
     * valor para las dos cosas, empezar a mostrar la frase habría dejado de
     * reconocer `expired-token` —que viaja con `message: "Unauthorized"`— y
     * nadie habría vuelto a renovar sesión: se cerraría sola en silencio.
     */
    const detalle: string = json?.error ?? "";
    const errorMsg: string = json?.message ?? json?.error ?? "Request failed";

    // Sigue caducado después de que el core renovara y repitiera: no hay más
    // que hacer aquí. Sin sesión de por medio es un error como otro.
    if (detalle === "expired-token" && auth) throw new Error("session-expired");

    throw serverError(detalle, errorMsg);
  }

  return parseBody(reply);
}

// postForm sends multipart/form-data (attachments). Stays on `fetch`: uploads are
// user-initiated and short-lived, so they don't hit the stale-socket problem the
// Rust transport exists to solve, and pushing 30 MB through the IPC bridge would
// cost more than it buys. Does NOT set Content-Type so the browser adds the
// boundary.
//
// Every upload passes here, so this is where HEIC becomes JPEG (lib/heic.ts):
// the server stores a HEIC as a plain file and never decodes it. Once, before
// the first attempt, not on every retry.
async function postForm<T>(path: string, form: FormData, retry = true): Promise<T> {
  return sendForm<T>("POST", path, await convertHeicInForm(form), retry);
}

/** Same transport, for endpoints that edit rather than create. */
async function patchForm<T>(path: string, form: FormData, retry = true): Promise<T> {
  return sendForm<T>("PATCH", path, await convertHeicInForm(form), retry);
}

async function sendForm<T>(
  method: "POST" | "PATCH",
  path: string,
  form: FormData,
  retry: boolean
): Promise<T> {
  const token = useAuthStore.getState().accessToken;
  const headers: Record<string, string> = {};
  if (token) headers["Authorization"] = `Bearer ${token}`;

  let res: Response;
  try {
    res = await fetch(`${BASE_URL}${path}`, { method, body: form, headers });
  } catch {
    if (retry) return sendForm<T>(method, path, form, false);
    useConnectionStore.getState().markFail("Can't reach the server");
    throw new Error("network-error");
  }
  if (res.status >= 500) useConnectionStore.getState().markFail(`Server error (${res.status})`);
  else useConnectionStore.getState().markOk();

  // Una respuesta que no es JSON —el 404 en texto plano de una ruta que no
  // existe, la página de error de un proxy— no puede acabar en el «SyntaxError:
  // The string did not match the expected pattern» de WebKit, que no dice nada
  // (6-oct-2026). Se dice el código HTTP.
  const json = await res.json().catch(() => null);
  if (json === null) throw new Error(`HTTP ${res.status}`);
  if (!res.ok) {
    /**
     * Dos campos con dos oficios, y hay que no confundirlos.
     *
     * `message` es la frase para leer —«That list belongs to another
     * organization»— y `error` la etiqueta para el código —`inbox-other-org`—.
     * Lo que se enseñaba era la etiqueta, así que un 409 perfectamente
     * explicado llegaba a la pantalla como «Error: inbox-other-org».
     *
     * Y el `detalle` se lee **aparte**, no del texto que se enseña. Con un solo
     * valor para las dos cosas, empezar a mostrar la frase habría dejado de
     * reconocer `expired-token` —que viaja con `message: "Unauthorized"`— y
     * nadie habría vuelto a renovar sesión: se cerraría sola en silencio.
     */
    const detalle: string = json?.error ?? "";
    const errorMsg: string = json?.message ?? json?.error ?? "Request failed";
    if (detalle === "expired-token" && retry) {
      const newToken = await tryRefresh(token);
      if (newToken) return sendForm<T>(method, path, form, false);
      throw new Error("session-expired");
    }
    throw serverError(detalle, errorMsg);
  }
  return json as T;
}

/** Absolute URL for a backend path (e.g. signed image proxy URLs in a webview). */
export const apiUrl = (path: string) => `${BASE_URL}${path}`;

/**
 * If the persisted access token predates the `orgs` claim (minted before the
 * backend added organizations), force one refresh so org-scoped lists aren't
 * silently empty until the token expires. No-op for new-format tokens.
 */
export async function ensureOrgClaim(): Promise<void> {
  const token = useAuthStore.getState().accessToken;
  if (!token) return;
  try {
    const payload = JSON.parse(atob(token.split(".")[1] ?? ""));
    if (payload && "orgs" in payload) return; // already new-format
  } catch {
    return;
  }
  await tryRefresh();
}

/**
 * Force a new access token from the refresh token. Exported for the event
 * stream: when the stream is rejected as unauthorized there may be no API call
 * pending to trigger the usual refresh, and without one the app would sit with
 * live updates off until the user did something.
 */
export function refreshAccessToken(): Promise<string | null> {
  return tryRefresh();
}

/**
 * Refresh the persisted session from /auth/me so late-added fields (e.g. the
 * `superadmin` flag) populate for sessions minted before they existed — without
 * forcing a re-login. Best-effort; silent on failure.
 */
export async function refreshSession(): Promise<void> {
  const token = useAuthStore.getState().accessToken;
  if (!token) return;
  try {
    const session = await core.me(token);
    if (session) {
      useAuthStore.getState().setSession(session);
      // El idioma que trae la sesión manda sobre el guardado aquí: ver
      // `locale-sync.ts`. Importado en caliente porque este módulo es el que
      // aquél importa, y al revés sería un ciclo.
      void import("@/lib/locale-sync").then((m) => m.adoptServerLocale(session));
    }
  } catch {
    // best-effort
  }
}

export const api = {
  get: <T>(path: string, auth = true) =>
    request<T>(path, { method: "GET", auth }),

  getText: requestText,

  postForm,
  patchForm,

  post: <T>(path: string, body: unknown, auth = false) =>
    request<T>(path, { method: "POST", body: JSON.stringify(body), auth }),

  put: <T>(path: string, body: unknown, auth = true) =>
    request<T>(path, { method: "PUT", body: JSON.stringify(body), auth }),

  patch: <T>(path: string, body: unknown, auth = true) =>
    request<T>(path, { method: "PATCH", body: JSON.stringify(body), auth }),

  delete: <T>(path: string, auth = true) =>
    request<T>(path, { method: "DELETE", auth }),
};
