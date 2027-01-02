import { useCallback, useEffect, useState } from "react";
import { create } from "zustand";
import { api } from "@/lib/api";
import type { APIResponse } from "@/types/auth";

/**
 * Pases de URL (barrido de seguridad, 6-oct-2026).
 *
 * Un `<img>` no manda cabeceras, así que la web llevaba el token de acceso en
 * la URL, y una URL acaba en los logs de cualquier proxy. El servidor ya no lo
 * acepta ahí: por la URL va un pase corto (30 min) que sólo sirve para leer
 * adjuntos (`media`).
 *
 * El de adjuntos se pide al entrar y se renueva antes de caducar, porque
 * `mediaSrc` es síncrono: una imagen no puede esperar a pedirlo. El stream no
 * lo necesita —lo abre el core, con cabecera— y el escritorio tampoco.
 */
export type URLScope = "media";

interface Ticket {
  ticket: string;
  expiresAt: number;
}

const useTickets = create<{ media: Ticket | null }>(() => ({ media: null }));

/** Margen: un pase al que le queda menos que esto se renueva. */
const MARGIN_MS = 10 * 60 * 1000;

const vigente = (t: Ticket | null): t is Ticket => !!t && t.expiresAt - Date.now() > MARGIN_MS;

/** Pide un pase al servidor. */
async function fetchTicket(scope: URLScope): Promise<Ticket> {
  const res = await api.post<APIResponse<{ ticket: string; expiresAt: string }>>(
    `/api/v1/auth/url-ticket?scope=${scope}`,
    {},
    true,
  );
  if (!res.success || !res.data) throw new Error(res.error ?? "url-ticket-failed");
  return { ticket: res.data.ticket, expiresAt: Date.parse(res.data.expiresAt) };
}

/** Un pase del alcance pedido, del almacén si aún vale, o uno nuevo. */
export async function urlTicket(scope: URLScope): Promise<string> {
  const cached = useTickets.getState().media;
  if (vigente(cached)) return cached.ticket;
  const t = await fetchTicket(scope);
  useTickets.setState({ media: t });
  return t.ticket;
}

/** El pase de adjuntos que haya ahora, sin esperar. */
export function currentMediaTicket(): string | null {
  return useTickets.getState().media?.ticket ?? null;
}

/**
 * Mantiene el pase de adjuntos de la web: lo pide al entrar y lo renueva antes
 * de que caduque. Devuelve si ya se puede pintar; si pedirlo falla, también
 * (mejor imágenes rotas que una pantalla en blanco), y lo vuelve a intentar.
 */
export function useMediaTicket(enabled: boolean): boolean {
  const tiene = useTickets((s) => !!s.media);
  const [fallo, setFallo] = useState(false);
  useEffect(() => {
    if (!enabled) return;
    let vivo = true;
    const pedir = () =>
      urlTicket("media")
        .then(() => vivo && setFallo(false))
        .catch(() => vivo && setFallo(true));
    void pedir();
    const id = setInterval(pedir, 60_000);
    return () => {
      vivo = false;
      clearInterval(id);
    };
  }, [enabled]);
  return !enabled || tiene || fallo;
}

/**
 * Whether an attachment could not be loaded, and when it is worth asking again:
 * with another ticket (the one it was asked with had expired, or there was
 * none) or when the network is back. It asks by itself: nobody has to draw the
 * text again. `fail` takes the ticket the attachment was asked with.
 */
export function useMediaFailure(url: string | undefined): [failed: boolean, fail: (ticket: string | null) => void] {
  const [failure, setFailure] = useState<{ url?: string; ticket: string | null } | null>(null);
  useEffect(() => {
    if (!failure) return;
    const again = () => setFailure(null);
    const ifAnother = () => currentMediaTicket() !== failure.ticket && again();
    // It can have been renewed while this one was on its way.
    ifAnother();
    const stop = useTickets.subscribe(ifAnother);
    window.addEventListener("online", again);
    return () => {
      stop();
      window.removeEventListener("online", again);
    };
  }, [failure]);
  const fail = useCallback((ticket: string | null) => setFailure({ url, ticket }), [url]);
  return [failure !== null && failure.url === url, fail];
}
