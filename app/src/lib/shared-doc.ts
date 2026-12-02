import { apiUrl } from "@/lib/api";
import { convertHeic } from "@/lib/heic";

/**
 * Una página compartida con un enlace (command-and-control-496), vista desde
 * fuera: `/app/shared#<token>`.
 *
 * El token va **siempre en la cabecera** `X-Doc-Share`, nunca en una URL: lo de
 * detrás del `#` no sale del navegador, y una cabecera no acaba en los logs de
 * nginx como acabaría una query. Por eso los adjuntos no pueden ir en un
 * `<img src>`: se piden con `fetch` y se pintan como blobs.
 */

export const DOC_SHARE_HEADER = "X-Doc-Share";
/** La llave de quien responde (D6): la elige este navegador y el servidor sólo guarda su hash. */
export const DOC_RESPONDER_HEADER = "X-Doc-Responder";

export type ShareMode = "read" | "respond";
export type PointKindWire = "aprobar" | "elegir" | "dato";
export type PointStatus = "pending" | "answered" | "applied" | "discarded";
export type ConsensusState = "none" | "approved" | "rejected" | "disagreement" | "agreement" | "answered";

export interface PointConsensus {
  state: ConsensusState;
  votes: { name: string; verdict?: "approve" | "reject"; choice?: string }[];
  counts?: Record<string, number>;
  amended?: { name: string; text: string }[];
}

/** Un punto como lo ve quien está fuera: sin destino, sin sha y sin ids internos. */
export interface PublicPoint {
  id: string;
  kind: PointKindWire;
  options: string[];
  text: string;
  status: PointStatus;
  statusNote?: string;
  statusAt?: string;
  retired: boolean;
  consensus: PointConsensus;
}

export interface PointAttachment {
  fileName: string;
  contentType: string;
  bytes: number;
}

export interface PublicMessage {
  id: string;
  seq: number;
  pageId: string;
  /** `""` es el comentario general de la página. */
  point: string;
  kind: "message" | "status";
  name: string;
  team: boolean;
  verified: boolean;
  viaAgent: boolean;
  mine: boolean;
  verdict?: "approve" | "reject";
  choice?: string;
  amendedText?: string;
  body?: string;
  status?: string;
  /** El primero, de cuando sólo cabía uno. */
  attachment?: PointAttachment;
  /** Todos, en orden: el índice es el de su ruta. */
  attachments?: PointAttachment[];
  stale: boolean;
  createdAt: string;
}

export interface SharedPage {
  id: string;
  parentId: string | null;
  title: string;
  body: string;
  bodyHash?: string;
  points?: PublicPoint[];
}

export interface SharedDoc {
  title: string;
  expiresAt: string;
  pages: SharedPage[];
  /** Un enlace sin modo es de leer. */
  mode?: ShareMode;
  audience?: string;
  roster?: string[];
  messages?: PublicMessage[];
  cursor?: number;
}

export interface SharedActivity {
  messages: PublicMessage[];
  pages: { id: string; bodyHash: string; points: PublicPoint[] }[];
  cursor: number;
}

/** El servidor contesta 404 a todo lo que no abre, sin decir por qué. */
export class SharedDocGone extends Error {
  constructor() {
    super("share-invalid");
  }
}

/** Un «no» del servidor, con su clave estable y la frase legible. */
export class SharedDocRefused extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    readonly reason: string,
  ) {
    super(code);
  }
}

/**
 * Lo que este navegador guarda de un enlace. La clave lleva el id del enlace
 * (lo de antes del punto del token) y **nunca el token**: la firma es lo que
 * abre la puerta, y un `localStorage` se lee desde las herramientas del navegador.
 */
function shareId(token: string): string {
  return token.split(".")[0].replace(/[^A-Za-z0-9_-]/g, "").slice(0, 64);
}

function storageKey(token: string, ...parts: string[]): string {
  return ["cac", "shared", shareId(token), ...parts].join(".");
}

// Sin almacenamiento (ventana privada, datos bloqueados, miniatura) todo sigue
// funcionando: sólo se pierde lo que habría recordado.
function read(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function write(key: string, value: string | null) {
  try {
    if (value === null) window.localStorage.removeItem(key);
    else window.localStorage.setItem(key, value);
  } catch {
    /* sin almacenamiento */
  }
}

function newResponderKey(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(32));
  return btoa(String.fromCharCode(...bytes))
    .replaceAll("+", "-")
    .replaceAll("/", "_")
    .replaceAll("=", "");
}

// Sin almacenamiento la llave dura lo que la pestaña.
const memoryKeys = new Map<string, string>();

/** La llave de este navegador para este enlace; con `create`, la crea si no estaba. */
export function responderKey(token: string, create = false): string | null {
  const stored = read(storageKey(token, "key")) ?? memoryKeys.get(token) ?? null;
  if (stored || !create) return stored;
  const made = newResponderKey();
  write(storageKey(token, "key"), made);
  if (read(storageKey(token, "key")) !== made) memoryKeys.set(token, made);
  return made;
}

export const loadName = (token: string) => read(storageKey(token, "name"));
export const saveName = (token: string, name: string) => write(storageKey(token, "name"), name);

export interface Draft {
  verdict?: "approve" | "reject";
  choice?: string;
  amended?: string;
  showAmended?: boolean;
  body?: string;
  /** El fichero no se puede guardar; sólo se recuerda cuál era. */
  fileName?: string;
}

/**
 * El borrador de una respuesta. Cuelga del **id del punto**, no de su
 * posición: así sobrevive a que la página cambie mientras se escribe.
 */
const draftKey = (token: string, pageId: string, point: string) => storageKey(token, "draft", pageId, point || "_");

export function loadDraft(token: string, pageId: string, point: string): Draft {
  try {
    const raw = read(draftKey(token, pageId, point));
    return raw ? (JSON.parse(raw) as Draft) : {};
  } catch {
    return {};
  }
}

export function saveDraft(token: string, pageId: string, point: string, draft: Draft) {
  write(draftKey(token, pageId, point), JSON.stringify(draft));
}

export const clearDraft = (token: string, pageId: string, point: string) => write(draftKey(token, pageId, point), null);

function headers(token: string, create = false): Record<string, string> {
  const key = responderKey(token, create);
  return { [DOC_SHARE_HEADER]: token, ...(key ? { [DOC_RESPONDER_HEADER]: key } : {}) };
}

async function refused(res: Response): Promise<never> {
  if (res.status === 404) throw new SharedDocGone();
  let code = `shared-doc-${res.status}`;
  let reason = "";
  try {
    const body = (await res.json()) as { error?: string; message?: string };
    code = body.error || code;
    reason = body.message ?? "";
  } catch {
    /* sin cuerpo legible */
  }
  throw new SharedDocRefused(res.status, code, reason);
}

export async function fetchSharedDoc(token: string): Promise<SharedDoc> {
  const res = await fetch(apiUrl("/api/v1/shared-docs"), { headers: headers(token) });
  if (res.status === 404) throw new SharedDocGone();
  if (!res.ok) throw new Error(`shared-doc-${res.status}`);
  const body = (await res.json()) as { data?: SharedDoc };
  if (!body.data) throw new Error("shared-doc-empty");
  return body.data;
}

/** El sondeo de cada 20 s: lo nuevo desde `since`, el estado de cada punto y el hash de cada página. */
export async function fetchActivity(token: string, since: number): Promise<SharedActivity> {
  const res = await fetch(apiUrl(`/api/v1/shared-docs/activity?since=${since}`), { headers: headers(token) });
  if (!res.ok) return refused(res);
  const body = (await res.json()) as { data?: SharedActivity };
  if (!body.data) throw new Error("shared-activity-empty");
  return body.data;
}

export interface Answer {
  pageId: string;
  /** `""` es el comentario general de la página. */
  point: string;
  baseHash: string;
  name: string;
  verdict?: "approve" | "reject";
  choice?: string;
  amendedText?: string;
  body?: string;
}

/** Los ficheros de un mensaje: los de ahora, o el único de un mensaje de antes. */
export const messageFiles = (m: PublicMessage): PointAttachment[] => m.attachments ?? (m.attachment ? [m.attachment] : []);

/** Lo que cabe en una respuesta; el servidor lo vuelve a mirar, por los bytes. */
export const ANSWER_FILES = {
  max: 8,
  maxBytes: 30 << 20,
  maxTotalBytes: 50 << 20,
  accept: "image/png,image/jpeg,image/webp,image/heic,image/heif,application/pdf,.png,.jpg,.jpeg,.webp,.heic,.heif,.pdf",
};

/** Por qué no se pueden mandar estos ficheros, o `null` si caben. */
export function filesProblem(files: File[]): "too-many-files" | "too-large" | null {
  if (files.length > ANSWER_FILES.max) return "too-many-files";
  if (files.some((f) => f.size > ANSWER_FILES.maxBytes)) return "too-large";
  if (files.reduce((n, f) => n + f.size, 0) > ANSWER_FILES.maxTotalBytes) return "too-large";
  return null;
}

/** Contesta a un punto: JSON, o multipart si lleva ficheros (uno o varios `file`). */
export async function postSharedMessage(token: string, answer: Answer, files: File[] = []): Promise<PublicMessage> {
  const base = headers(token, true);
  let init: RequestInit;
  if (files.length) {
    const form = new FormData();
    form.set("pageId", answer.pageId);
    form.set("point", answer.point);
    form.set("baseHash", answer.baseHash);
    form.set("name", answer.name);
    for (const k of ["verdict", "choice", "amendedText", "body"] as const) {
      if (answer[k] !== undefined) form.set(k, answer[k]);
    }
    // Un HEIC se sube ya en JPEG (lib/heic.ts); el servidor no lo decodifica.
    for (const f of files) form.append("file", await convertHeic(f));
    init = { method: "POST", headers: base, body: form };
  } else {
    init = { method: "POST", headers: { ...base, "Content-Type": "application/json" }, body: JSON.stringify(answer) };
  }
  const res = await fetch(apiUrl("/api/v1/shared-docs/messages"), init);
  if (!res.ok) return refused(res);
  const body = (await res.json()) as { data?: PublicMessage };
  if (!body.data) throw new Error("shared-message-empty");
  return body.data;
}

/** El fichero `n` de una respuesta, como blob: la cabecera no cabe en un `<img src>`. */
export async function fetchMessageAttachment(token: string, id: string, n = 0): Promise<Blob> {
  const res = await fetch(apiUrl(`/api/v1/shared-docs/messages/${encodeURIComponent(id)}/attachments/${n}`), {
    headers: headers(token),
  });
  if (!res.ok) throw new Error(`shared-message-attachment-${res.status}`);
  return res.blob();
}

export async function fetchSharedAttachment(token: string, id: string): Promise<Blob> {
  const res = await fetch(apiUrl(`/api/v1/shared-docs/attachments/${encodeURIComponent(id)}`), {
    headers: headers(token),
  });
  if (!res.ok) throw new Error(`shared-attachment-${res.status}`);
  return res.blob();
}

/**
 * Cómo cita un cuerpo un adjunto de su documento: la ruta relativa que guarda
 * el editor (`domain.DocAttachmentRef`), o la misma con el dominio delante y
 * con un `?token=` colgando si se pegó desde la versión web.
 */
const DOC_ATTACHMENT = /(?:https?:\/\/[^\s()"'<>]*?)?\/api\/v1\/docs\/[^/\s()"'<>]+\/attachments\/([0-9a-fA-F-]{36})\/raw(?:\?[^\s()"'<>]*)?/g;

export function citedAttachmentIds(body: string): string[] {
  return [...new Set([...body.matchAll(DOC_ATTACHMENT)].map((m) => m[1].toLowerCase()))];
}

const SHARED_ROUTE = "/api/v1/shared-docs/attachments/";
const LINK_PREFIX = "#shared-attachment=";

/**
 * Cambia cada cita a un adjunto del documento por la ruta compartida
 * (`/api/v1/shared-docs/attachments/<id>`), que es la única que abre el enlace.
 *
 * Un **enlace** a un adjunto (no una imagen) va además a un fragmento: con una
 * ruta de `/api/` el pintor de markdown lo trataría como adjunto de la app y un
 * PDF se pediría sin la cabecera desde su tarjeta. Como fragmento es un enlace
 * corriente, y el clic lo abre el visor con su blob.
 *
 * No se pone el blob directamente: el pintor sólo deja pasar los esquemas
 * conocidos y vaciaría un `blob:`.
 */
export function rewriteAttachmentUrls(body: string): string {
  const inMarkdown = new RegExp(String.raw`(!?)\[([^\]]*)\]\(\s*(?:` + DOC_ATTACHMENT.source + String.raw`)\s*\)`, "g");
  return body
    .replace(inMarkdown, (_all, bang: string, label: string, id: string) =>
      bang ? `![${label}](${SHARED_ROUTE}${id.toLowerCase()})` : `[${label}](${LINK_PREFIX}${id.toLowerCase()})`,
    )
    .replace(DOC_ATTACHMENT, (_all, id: string) => SHARED_ROUTE + id.toLowerCase());
}

/** El adjunto al que apunta una URL ya reescrita, si apunta a uno. */
export function sharedAttachmentId(href: string): string | null {
  for (const prefix of [SHARED_ROUTE, LINK_PREFIX]) {
    const i = href.indexOf(prefix);
    if (i >= 0) return href.slice(i + prefix.length).split(/[?#&/]/)[0] || null;
  }
  return null;
}

/** Las hijas de cada página, en el orden en que vinieron (el del rango). */
export function childrenOf(pages: SharedPage[]): Map<string | null, SharedPage[]> {
  const out = new Map<string | null, SharedPage[]>();
  for (const p of pages) {
    const k = p.parentId ?? null;
    out.set(k, [...(out.get(k) ?? []), p]);
  }
  return out;
}

/** El id de página de un enlace de la app a una página de docs, si lo es. */
export function pageIdOf(href: string): string | null {
  const m = /[?&]page=([^&#]+)/.exec(href);
  return m ? decodeURIComponent(m[1]) : null;
}
