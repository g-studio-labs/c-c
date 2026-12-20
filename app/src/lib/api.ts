import { isTauri } from "@/lib/platform";
import { phraseFor } from "@/lib/server-errors";
import { convertHeicInForm } from "@/lib/heic";

import type { APIResponse, AuthRefreshResponse } from "@/types/auth";
import { useAuthStore } from "@/store/auth.store";
import { useConnectionStore } from "@/store/connection.store";

const BASE_URL = import.meta.env.VITE_API_URL ?? "https://cac.guz-studio.dev";

const REQUEST_TIMEOUT_MS = 12_000;

type RequestOptions = RequestInit & { auth?: boolean };

let refreshPromise: Promise<string | null> | null = null;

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

function errorDeApi(codigo: string, mensaje: string): ErrorDeApi {
  const e: ErrorDeApi = new Error(phraseFor(codigo, mensaje));
  e.code = codigo;
  return e;
}

/** El código que trajo un error del servidor, si lo trajo. */
export function codigoDe(e: unknown): string {
  return (e as ErrorDeApi | null)?.code ?? "";
}

/** What every transport returns: status plus the raw body, nothing else. */
interface Reply {
  status: number;
  body: string;
}

/**
 * Requests go through the Rust core, not the webview.
 *
 * The webview's connection pool is the reason the app could look frozen: a call
 * over a socket the server had already closed never settled, and nothing in JS
 * can inspect or evict that pool. Rust owns this one — idle sockets are retired
 * on our schedule and every request has a hard deadline.
 *
 * The `fetch` path below is the fallback for running the UI outside Tauri (a
 * plain browser during development), where `invoke` doesn't exist.
 */
const inTauri = isTauri;

async function send(
  url: string,
  method: string,
  headers: Record<string, string>,
  body?: string,
): Promise<Reply> {
  if (inTauri) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<Reply>("api_request", {
      req: {
        method,
        url,
        headers: Object.entries(headers),
        body: body ?? null,
        timeoutMs: REQUEST_TIMEOUT_MS,
      },
    });
  }

  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), REQUEST_TIMEOUT_MS);
  try {
    const res = await fetch(url, { method, headers, body, signal: ctrl.signal });
    return { status: res.status, body: await res.text() };
  } finally {
    clearTimeout(timer);
  }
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

async function tryRefresh(): Promise<string | null> {
  // En el escritorio renueva el core, que es quien tiene el refresh: una sola
  // vez por proceso, y guardando el par nuevo antes de usarlo. El token llega
  // al store por el evento `core://session`.
  if (inTauri) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<string | null>("core_refresh");
    } catch {
      return null;
    }
  }
  if (refreshPromise) return refreshPromise;

  refreshPromise = (async () => {
    const { refreshToken, session, setAuth, clearAuth } = useAuthStore.getState();
    if (!refreshToken) { clearAuth(); return null; }

    try {
      const reply = await send(`${BASE_URL}/api/v1/auth/refresh`, "POST", {
        "Content-Type": "application/json",
        Authorization: `Bearer ${refreshToken}`,
      });
      const json = parse(reply) as APIResponse<AuthRefreshResponse>;
      // Sólo un refresh que no vale cierra la sesión: 401 (caducado, revocado,
      // o reutilizado y dado por robado). Desde que el refresh pasa por la base
      // un 500 es el servidor que no pudo mirar, y echar a alguien por eso es
      // convertir un hipo de Postgres en un logout masivo: se queda la sesión y
      // la siguiente acción vuelve a intentarlo.
      if (reply.status === 401) { clearAuth(); return null; }
      if (reply.status >= 400 || !json.success || !json.data) return null;

      setAuth(session!, json.data.accessToken, json.data.refreshToken);
      return json.data.accessToken;
    } catch {
      // Network/timeout (e.g. stale socket after idle) is transient — keep the
      // session so a later action can retry instead of logging the user out.
      return null;
    } finally {
      refreshPromise = null;
    }
  })();

  return refreshPromise;
}


/**
 * Una llamada con sesión, por el core.
 *
 * El core pone el token, renueva si caducó y repite la llamada, y reintenta
 * una vez si el socket estaba muerto: lo que en la web hace `request` más
 * abajo, aquí ya viene hecho. Vuelve la respuesta tal cual, con su estado.
 */
async function sendThroughCore(
  path: string,
  method: string,
  body: string | undefined,
  auth: boolean,
): Promise<Reply> {
  const { invoke } = await import("@tauri-apps/api/core");
  try {
    return await invoke<Reply>("core_request", { method, path, body: body ?? null, auth });
  } catch (e) {
    // El core contesta `session-expired` cuando no pudo renovar; lo demás es
    // que no hubo respuesta.
    if (String(e) === "session-expired") throw new Error("session-expired");
    useConnectionStore.getState().markFail("Can't reach the server");
    throw new Error("network-error");
  }
}

async function dispatchRequest<T>(
  path: string,
  options: RequestOptions,
  retry: boolean,
  parseBody: (reply: Reply) => T,
): Promise<T> {
  const { auth = false, ...init } = options;

  if (inTauri) {
    const reply = await sendThroughCore(
      path,
      (init.method as string) ?? "GET",
      typeof init.body === "string" ? init.body : undefined,
      auth,
    );
    return settleWith<T>(reply, parseBody, () => {
      // Sigue caducado después de que el core renovara y repitiera: no hay
      // más que hacer aquí. Sin sesión de por medio es un error como otro.
      if (auth) throw new Error("session-expired");
      return undefined;
    });
  }

  const headers: Record<string, string> = {
    "Content-Type": "application/json",
    ...(init.headers as Record<string, string>),
  };

  if (auth) {
    const token = useAuthStore.getState().accessToken;
    if (token) headers["Authorization"] = `Bearer ${token}`;
  }

  let reply: Reply;
  try {
    reply = await send(
      `${BASE_URL}${path}`,
      (init.method as string) ?? "GET",
      headers,
      typeof init.body === "string" ? init.body : undefined,
    );
  } catch {
    // Transport failure. Retry once on a fresh connection before surfacing it,
    // so a single dead socket heals itself instead of reaching the user.
    if (retry) return dispatchRequest<T>(path, options, false, parseBody);
    useConnectionStore.getState().markFail("Can't reach the server");
    throw new Error("network-error");
  }
  return settleWith<T>(reply, parseBody, async () => {
    if (!auth || !retry) return undefined;
    const newToken = await tryRefresh();
    if (newToken) return dispatchRequest<T>(path, options, false, parseBody);
    throw new Error("session-expired");
  });
}

async function request<T>(path: string, options: RequestOptions = {}, retry = true): Promise<T> {
  return dispatchRequest<T>(path, options, retry, (reply) => parse(reply) as T);
}

async function requestText(path: string, auth = true): Promise<string> {
  return dispatchRequest<string>(path, { method: "GET", auth }, true, (reply) => reply.body);
}

/**
 * Qué hacer con una respuesta: marcar la conexión, y devolver el cuerpo o
 * lanzar el error del servidor.
 *
 * `onExpired` decide qué pasa con un `expired-token`: la web renueva y repite;
 * el escritorio ya lo intentó en el core. Si devuelve `undefined`, el error
 * sale como cualquier otro.
 */
async function settleWith<T>(
  reply: Reply,
  parseBody: (reply: Reply) => T,
  onExpired: () => Promise<T | undefined> | T | undefined,
): Promise<T> {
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

    if (detalle === "expired-token") {
      const again = await onExpired();
      if (again !== undefined) return again;
    }

    throw errorDeApi(detalle, errorMsg);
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
      const newToken = await tryRefresh();
      if (newToken) return sendForm<T>(method, path, form, false);
      throw new Error("session-expired");
    }
    throw errorDeApi(detalle, errorMsg);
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
    const reply = await send(`${BASE_URL}/api/v1/auth/me`, "GET", {
      Authorization: `Bearer ${token}`,
    });
    const json = parse(reply);
    if (reply.status < 400 && json?.success && json?.data) {
      useAuthStore.getState().setSession(json.data);
      // El idioma que trae la sesión manda sobre el guardado aquí: ver
      // `locale-sync.ts`. Importado en caliente porque este módulo es el que
      // aquél importa, y al revés sería un ciclo.
      void import("@/lib/locale-sync").then((m) => m.adoptServerLocale(json.data));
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

/**
 * Cerrar la sesión **también en el servidor**: revoca el refresh y todos los
 * que salieron de él. Antes salir sólo borraba el `localStorage`, y un refresh
 * copiado seguía valiendo siete días.
 *
 * Mejor esfuerzo: sin red, o con el servidor caído, se sale igual en local.
 */
export async function revokeSession(refreshToken: string | null | undefined): Promise<void> {
  if (!refreshToken) return;
  try {
    await send(`${BASE_URL}/api/v1/auth/logout`, "POST", {
      "Content-Type": "application/json",
      Authorization: `Bearer ${refreshToken}`,
    });
  } catch {
    // Salir no puede fallar por esto.
  }
}

