import { codigoDe } from "@/lib/api";
import { askOrg } from "@/lib/core/org";

/**
 * La campana en este dispositivo (W2): suscribir el navegador a Web Push.
 *
 * Sólo en la versión web. El escritorio ya avisa con sus notificaciones del
 * sistema mientras está abierto; esto es para cuando no lo está, y para el
 * teléfono. El service worker que recibe los avisos es `public/sw.js`.
 */

const PUSH_ACTIVE_KEY = "cac-push-active";
const PUSH_OWNER_KEY = "cac-push-owner";

/** Si este navegador sabe recibir avisos con la app cerrada. */
export function pushSupported(): boolean {
  return (
    typeof window !== "undefined" &&
    "serviceWorker" in navigator &&
    "PushManager" in window &&
    "Notification" in window
  );
}

/** Registra el service worker. Una vez, al arrancar la web. */
export async function registerServiceWorker(): Promise<ServiceWorkerRegistration | null> {
  if (!pushSupported()) return null;
  try {
    return await navigator.serviceWorker.register(`${import.meta.env.BASE_URL}sw.js`, {
      scope: import.meta.env.BASE_URL,
    });
  } catch {
    return null;
  }
}

/**
 * Si este dispositivo tiene los avisos encendidos. Se recuerda aparte de la
 * suscripción del navegador para que la pestaña abierta sepa no duplicar: con
 * push encendido, el aviso del sistema lo pone el service worker.
 */
export function pushActiveHere(): boolean {
  try {
    return localStorage.getItem(PUSH_ACTIVE_KEY) === "1";
  } catch {
    return false;
  }
}

function recordar(activo: boolean) {
  try {
    localStorage.removeItem(PUSH_OWNER_KEY);
    if (activo) localStorage.setItem(PUSH_ACTIVE_KEY, "1");
    else localStorage.removeItem(PUSH_ACTIVE_KEY);
  } catch {
    // Sin almacenamiento sólo se pierde el «no duplicar»: los avisos llegan igual.
  }
}

/** La llave VAPID del servidor, o vacía si el servidor no tiene push. */
export const serverPushKey = (): Promise<string> => askOrg<string>({ ask: "pushKey" });

/** `push-not-yours` if it is of somebody else who did not sign out. */
const save = (subscription: PushSubscription) => askOrg({ ask: "savePush", subscription: subscription.toJSON() });

/** La llave pública en el formato que pide `pushManager.subscribe`. */
export function keyToBytes(base64url: string): Uint8Array {
  const pad = "=".repeat((4 - (base64url.length % 4)) % 4);
  const b64 = (base64url + pad).replace(/-/g, "+").replace(/_/g, "/");
  const raw = atob(b64);
  const out = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) out[i] = raw.charCodeAt(i);
  return out;
}

export type PushState = "unsupported" | "off-server" | "denied" | "off" | "on";

/** En qué punto está este dispositivo. */
export async function pushState(): Promise<PushState> {
  if (!pushSupported()) return "unsupported";
  if (Notification.permission === "denied") return "denied";
  const reg = await navigator.serviceWorker.getRegistration(import.meta.env.BASE_URL);
  const sub = await reg?.pushManager.getSubscription();
  return sub ? "on" : "off";
}

/**
 * Encender los avisos aquí: permiso del sistema, suscripción del navegador y
 * alta en el servidor. Si el servidor no la acepta se deshace la del
 * navegador, para no quedar «suscrito» a nada.
 */
export async function enablePush(): Promise<PushState> {
  if (!pushSupported()) return "unsupported";
  const key = await serverPushKey();
  if (!key) return "off-server";
  if ((await Notification.requestPermission()) !== "granted") return "denied";
  const reg = (await registerServiceWorker()) ?? (await navigator.serviceWorker.ready);
  const subscribe = () =>
    reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: keyToBytes(key) as BufferSource });
  let sub = await subscribe();
  try {
    try {
      await save(sub);
    } catch (error) {
      if (codigoDe(error) !== "push-not-yours") throw error;
      // The server never changes the owner. This one is dropped and another
      // asked for: a new endpoint, only of who asks now; the old one dies.
      await sub.unsubscribe();
      sub = await subscribe();
      await save(sub);
    }
  } catch (error) {
    await sub.unsubscribe();
    throw error;
  }
  recordar(true);
  return "on";
}

/** Apagar los avisos aquí: baja en el servidor y en el navegador. */
export async function disablePush(): Promise<PushState> {
  recordar(false);
  if (!pushSupported()) return "unsupported";
  const reg = await navigator.serviceWorker.getRegistration(import.meta.env.BASE_URL);
  const sub = await reg?.pushManager.getSubscription();
  if (sub) {
    await askOrg({ ask: "dropPush", endpoint: sub.endpoint }).catch(() => {});
    await sub.unsubscribe();
  }
  return "off";
}

/**
 * Sends the existing subscription again, so the server ties it to the session
 * signed in now: closing a device is what stops its pushes. It never subscribes
 * anything new, nor gives one person's subscription to another.
 */
export async function renewPush(userId: string): Promise<void> {
  try {
    if (!pushSupported() || !pushActiveHere()) return;
    const owner = localStorage.getItem(PUSH_OWNER_KEY);
    if (owner && owner !== userId) return;
    const reg = await navigator.serviceWorker.getRegistration(import.meta.env.BASE_URL);
    const sub = await reg?.pushManager.getSubscription();
    if (!sub) return;
    await save(sub);
    localStorage.setItem(PUSH_OWNER_KEY, userId);
  } catch {
    // The next start tries again.
  }
}
