import { create } from "zustand";
import type { Recording as CoreRecording } from "cac-web";

import { apiUrl } from "@/lib/api";
import { askCall, mirror, tellCall } from "@/lib/core/calls";
import type { Whole } from "@/lib/core/answers";

/**
 * Las grabaciones, como las lleva el core: las de cada canal
 * (`call_lists.rs`) y la de la sala en la que estás (`call_recording.rs`).
 *
 * **El botón no enciende el chip REC.** Lo enciende el motor cuando el SFU
 * dice que el metadata de la sala cambió (`useVoice.recording`); empezar y
 * parar sólo giran hasta entonces. Ver `docs/grabacion.md`.
 */

export type RecordingStatus = "recording" | "finalizing" | "ready" | "partial" | "failed";
export type Recording = Omit<Whole<CoreRecording>, "status"> & { status: RecordingStatus };

interface RecordingsState {
  /** Por canal: si tiene Grabaciones. Sin `enabled` no se enseña la pestaña. */
  policy: Record<string, { enabled: boolean }>;
  /** Por canal: lo ya grabado. */
  bySpace: Record<string, Recording[]>;
  loading: Record<string, boolean>;
  /** La sala en la que estás se puede grabar. */
  enabled: boolean;
  /** Empezar o parar está en camino: el botón gira. */
  inFlight: boolean;
  /** Por qué no se pudo empezar o parar: el código. */
  error: string | null;
  /** Pulsaste y otra persona ya grababa: quién, o "" si no se sabe. */
  alreadyBy: string | null;

  loadPolicy: (spaceId: string) => Promise<void>;
  load: (spaceId: string) => Promise<void>;
  /** La fila sólo se va si el servidor la borró. Si no, dice por qué. */
  remove: (recordingId: string, spaceId: string) => Promise<void>;
  start: () => Promise<void>;
  stop: () => Promise<void>;
  clearAlready: () => void;
}

export const useRecordings = create<RecordingsState>(() => ({
  policy: {},
  bySpace: {},
  loading: {},
  enabled: false,
  inFlight: false,
  error: null,
  alreadyBy: null,

  loadPolicy: (spaceId) => askCall({ ask: "loadCanRecord", spaceId }),
  load: (spaceId) => askCall<void>({ ask: "loadRecordings", spaceId }).catch(() => {}),
  remove: (recordingId, spaceId) => askCall({ ask: "deleteRecording", spaceId, recordingId }),
  // Por qué no se pudo queda en `error`.
  start: () => askCall<void>({ ask: "startRecording" }).catch(() => {}),
  stop: () => askCall<void>({ ask: "stopRecording" }).catch(() => {}),
  clearAlready: () => tellCall({ ask: "clearRecordingNote" }),
}));

mirror("lists", useRecordings, ({ canRecord, recordings, loadingRecordings }) => ({
  policy: Object.fromEntries(Object.entries(canRecord).map(([spaceId, enabled]) => [spaceId, { enabled }])),
  bySpace: recordings as Record<string, Recording[]>,
  loading: Object.fromEntries(loadingRecordings.map((spaceId) => [spaceId, true])),
}));
mirror("voice", useRecordings, (voice) => ({
  enabled: voice.recording_enabled,
  inFlight: voice.recording_busy,
  error: voice.recording_error ?? null,
  alreadyBy: voice.recording_note?.by ?? null,
}));

/**
 * La URL del fichero, para un `<video>` o un `<audio>`.
 *
 * **Siempre por el proxy de cac, nunca por el bucket.** Una URL firmada de S3
 * que se escapa de una pantalla sigue valiendo hasta que caduca, y esto es una
 * reunión entera; el proxy pide credencial en cada petición y se puede cortar.
 *
 * La credencial va en la consulta porque un `<video src>` de un webview **no
 * puede mandar cabeceras**, y por eso es un pase de adjuntos y no el token de
 * acceso: una URL acaba en los logs (ver lib/url-ticket.ts). También en el
 * escritorio: este `<video>` no pasa por el esquema propio de Rust.
 */
export function mediaUrl(recordingId: string, ticket: string): string {
  return apiUrl(`/api/v1/recordings/${recordingId}/media?token=${encodeURIComponent(ticket)}`);
}
