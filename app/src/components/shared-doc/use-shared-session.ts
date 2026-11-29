import { useCallback, useEffect, useRef, useState } from "react";

import {
  fetchActivity,
  fetchSharedDoc,
  loadName,
  saveName,
  SharedDocGone,
  type PublicMessage,
  type PublicPoint,
  type SharedDoc,
} from "@/lib/shared-doc";
import { mergeMessages } from "@/lib/shared-points";

/** Cada cuánto pregunta una página abierta si hay algo nuevo (plan v2, D8). */
export const POLL_MS = 20_000;

const pointsOf = (doc: SharedDoc) => Object.fromEntries(doc.pages.map((p) => [p.id, p.points ?? []]));

/**
 * Lo que una página compartida tiene vivo: el árbol, los mensajes, el estado
 * de cada punto y si la página cambió desde que se pintó.
 *
 * El sondeo corre sólo con un enlace de responder y sólo con la pestaña a la
 * vista: una oculta no pregunta, y al volver pregunta enseguida. No se abre un
 * stream: sería una puerta de larga vida sin token de usuario, y 20 s bastan
 * para una conversación de propuestas.
 */
export function useSharedSession(token: string) {
  const [doc, setDoc] = useState<SharedDoc | null>(null);
  const [failure, setFailure] = useState<"gone" | "failed" | null>(null);
  const [messages, setMessages] = useState<PublicMessage[]>([]);
  const [points, setPoints] = useState<Record<string, PublicPoint[]>>({});
  const [changed, setChanged] = useState(false);
  const [name, setNameState] = useState(() => (token ? (loadName(token) ?? "") : ""));
  const cursor = useRef(0);

  const open = useCallback(async () => {
    const d = await fetchSharedDoc(token);
    const seen = d.messages ?? [];
    cursor.current = Math.max(d.cursor ?? 0, ...seen.map((m) => m.seq));
    setDoc(d);
    setMessages(mergeMessages([], seen));
    setPoints(pointsOf(d));
    setChanged(false);
    return d;
  }, [token]);

  useEffect(() => {
    if (!token) {
      setFailure("gone");
      return;
    }
    open().catch((e) => setFailure(e instanceof SharedDocGone ? "gone" : "failed"));
  }, [token, open]);

  const respond = doc?.mode === "respond";

  const poll = useCallback(async () => {
    if (!doc) return;
    try {
      const a = await fetchActivity(token, cursor.current);
      cursor.current = Math.max(cursor.current, a.cursor);
      setMessages((have) => mergeMessages(have, a.messages));
      const next = Object.fromEntries(a.pages.map((p) => [p.id, p.points]));
      setPoints((have) => (JSON.stringify(have) === JSON.stringify(next) ? have : next));
      const shown = new Map(doc.pages.map((p) => [p.id, p.bodyHash]));
      setChanged(a.pages.length !== shown.size || a.pages.some((p) => !shown.has(p.id) || (shown.get(p.id) && shown.get(p.id) !== p.bodyHash)));
    } catch (e) {
      // Un enlace revocado con la página abierta; lo demás se reintenta solo.
      if (e instanceof SharedDocGone) setFailure("gone");
    }
  }, [doc, token]);

  const pollRef = useRef(poll);
  pollRef.current = poll;

  useEffect(() => {
    if (!respond) return;
    const tick = () => {
      if (document.visibilityState === "visible") void pollRef.current();
    };
    const timer = setInterval(tick, POLL_MS);
    document.addEventListener("visibilitychange", tick);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", tick);
    };
  }, [respond]);

  const setName = useCallback(
    (value: string) => {
      saveName(token, value);
      setNameState(value);
    },
    [token],
  );

  const addMessage = useCallback((m: PublicMessage) => setMessages((have) => mergeMessages(have, [m])), []);

  return { doc, failure, messages, points, changed, name, setName, addMessage, poll, reload: open };
}
