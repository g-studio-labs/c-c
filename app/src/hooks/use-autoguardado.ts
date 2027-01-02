import { useCallback, useEffect, useRef, useState } from "react";

/**
 * Guardar solo, sin botón.
 *
 * La parte difícil no es el temporizador. Es que un guardado tarda, y mientras
 * viaja la persona sigue escribiendo: si al volver se adoptara la respuesta del
 * servidor, se perderían las pulsaciones de ese medio segundo — y se perderían
 * justo cuando alguien escribe rápido, que es cuando más duele. Por eso este
 * hook nunca devuelve texto: sólo dice en qué estado está el guardado, y quien
 * escribe sigue siendo la única fuente de lo escrito.
 *
 * La segunda: dos guardados a la vez llegan en cualquier orden, y el último en
 * llegar puede ser el más viejo. Se guarda de uno en uno, y si algo cambió
 * mientras tanto se vuelve a guardar al terminar.
 */

export type EstadoDeGuardado = "quieto" | "guardando" | "guardado" | "error";

/**
 * What a draft came out of: where its text goes, and over which version.
 *
 * It is one object for as long as the draft lasts, so a save under way keeps
 * hold of its own when the screen moves on to something else, and the version
 * it brings back never ends up in what is being looked at now.
 */
export interface DraftOrigin<Place> {
  place: Place;
  hash?: string;
  last: Promise<unknown>;
}

export const originOf = <Place,>(place: Place, hash?: string): DraftOrigin<Place> => ({ place, hash, last: Promise.resolve() });

/** One after another: the second goes over the version the first one left. */
export function saveInOrder<Place>(from: DraftOrigin<Place>, save: (place: Place, hash?: string) => Promise<string | undefined>): Promise<void> {
  const turn = from.last.then(async () => void (from.hash = await save(from.place, from.hash)));
  from.last = turn.catch(() => {});
  return turn;
}

/** Cada cuánto se guarda mientras se escribe. */
const ESPERA = 1500;

export function useAutoguardado(
  texto: string,
  /** `false`: no entró, y repetirlo no lo arregla (alguien guardó antes). */
  guardar: (texto: string) => Promise<void | false>,
  activo: boolean,
) {
  const [estado, setEstado] = useState<EstadoDeGuardado>("quieto");
  // Lo último que el servidor confirmó. Sirve para no mandar lo mismo dos veces
  // —el temporizador dispara por tiempo, no por cambio— y para saber si queda
  // algo pendiente cuando se apaga el editor.
  const confirmado = useRef(texto);
  const enVuelo = useRef(false);
  /** The text under way, and when it is over: whether it went in. */
  const sent = useRef({ text: texto, done: Promise.resolve(true) });
  const later = useRef<ReturnType<typeof setTimeout>>(undefined);
  // Cuántas veces el texto llegó de fuera.
  //
  // Un guardado que sale y vuelve apunta lo que mandó como «lo confirmado». Si
  // mientras viajaba alguien restauró una versión o se cambió de sección, esa
  // anotación es mentira: pisa lo que se acaba de adoptar y el hook cree que hay
  // cambios sin guardar, así que manda el texto nuevo por su cuenta. En un
  // cambio de pestaña eso significaba escribir una sección encima de otra.
  const epoca = useRef(0);
  const ultimo = useRef(texto);
  ultimo.current = texto;

  // `guardar` suele llegar como una función nueva en cada render. Guardarla en
  // una ref evita reiniciar el temporizador en cada pulsación, que es lo que
  // haría que no se guardase nunca mientras alguien escribe seguido.
  const guardarRef = useRef(guardar);
  guardarRef.current = guardar;

  const empujar = useCallback(async () => {
    if (enVuelo.current) return;
    if (ultimo.current === confirmado.current) return;
    enVuelo.current = true;
    setEstado("guardando");
    const enviado = ultimo.current;
    let over!: (wentIn: boolean) => void;
    sent.current = { text: enviado, done: new Promise((resolve) => (over = resolve)) };
    const miEpoca = epoca.current;
    let fue = false;
    let wentIn = false;
    try {
      wentIn = (await guardarRef.current(enviado)) !== false;
      // Llegó texto de fuera mientras esto viajaba: lo que se mandó ya no es la
      // referencia de nada, y anotarlo dispararía un guardado que nadie pidió.
      if (epoca.current !== miEpoca) return;
      confirmado.current = enviado;
      fue = true;
      setEstado("guardado");
    } catch {
      setEstado("error");
    } finally {
      enVuelo.current = false;
      over(wentIn);
    }
    // Cambió mientras viajaba: hay que volver a salir. Sin esto, lo escrito
    // durante el guardado se quedaría sin guardar hasta la siguiente pulsación
    // — y si esa pulsación no llega porque la persona terminó, se pierde.
    //
    // Se compara contra `enviado` y no contra `confirmado`: es una instantánea
    // de esta llamada, así que la cadena termina. Sin red `confirmado` no
    // avanza, y contra él no terminaría nunca — colgaba la pestaña.
    if (epoca.current !== miEpoca || ultimo.current === enviado) return;
    if (fue) return void empujar();
    // Tras un fallo no se insiste de inmediato. Pero lo escrito después no lo
    // ha intentado nadie, y su reloj pudo saltar con éste en el aire.
    clearTimeout(later.current);
    later.current = setTimeout(() => void empujar(), ESPERA);
  }, []);

  useEffect(() => {
    if (!activo) return;
    if (texto === confirmado.current) return;
    const id = setTimeout(() => void empujar(), ESPERA);
    return () => clearTimeout(id);
  }, [texto, activo, empujar]);

  // Al salir del editor no se espera al temporizador: cerrar y perder el último
  // segundo de escritura es exactamente el fallo que el autoguardado venía a
  // quitar.
  useEffect(() => {
    if (activo) return;
    void empujar();
  }, [activo, empujar]);

  // Ni cuando la pantalla entera se va: se navega a otro sitio con el editor
  // abierto y no hay nadie que lo apague.
  useEffect(
    () => () => {
      clearTimeout(later.current);
      void empujar();
    },
    [empujar],
  );

  /** Para cuando el texto cambia por otra vía: restaurar una versión, cambiar de sección. */
  const adoptar = useCallback((t: string) => {
    // What was written while a save was under way has not gone out yet, and
    // after this nobody would know of it.
    if (enVuelo.current && ultimo.current !== sent.current.text) void guardarRef.current(ultimo.current).catch(() => {});
    epoca.current += 1;
    confirmado.current = t;
    ultimo.current = t;
    setEstado("quieto");
  }, []);

  /** Sends what is left and says whether it all went in: closing over what did not would lose it. */
  const flush = useCallback(async () => {
    const started = epoca.current;
    for (;;) {
      if (!enVuelo.current) void empujar();
      const last = sent.current;
      if (!enVuelo.current) return true;
      if (!(await last.done)) return false;
      if (epoca.current !== started) return true;
    }
  }, [empujar]);

  return { estado, adoptar, guardarYa: empujar, flush };
}
