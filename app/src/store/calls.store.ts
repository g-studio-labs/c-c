import { create } from "zustand";
import type { CallInvite as CoreInvite, MovedInvite as CoreMoved, WaitingGuest as CoreWaiting } from "cac-web";

import { api } from "@/lib/api";
import { askCall, mirror } from "@/lib/core/calls";
import type { Whole } from "@/lib/core/answers";
import type { APIResponse } from "@/types/auth";

/**
 * Las reuniones con invitados: las abiertas de cada canal y quién espera para
 * entrar, como las lleva el core; y la puerta pública por la que entra quien
 * no tiene cuenta, que es de la página: ahí todavía no hay llamada.
 *
 * Una reunión es una sala aparte de la del canal (`meet:<id>`). Ver
 * `docs/voz.md` §9.
 */

export type CallInvite = Whole<CoreInvite>;
export type MovedInvite = Whole<CoreMoved>;
export type WaitingGuest = Whole<CoreWaiting>;

/** Lo que ve alguien de fuera antes de entrar. Sin ids, a propósito. */
export interface PublicCallInvite {
  title: string;
  orgName: string;
  hostName: string;
  expiresAt: string;
  recordingActive: boolean;
  recordingPossible: boolean;
}

/** El aviso de la sala de espera: alguien llegó, o ya se decidió. */
export interface CallKnock {
  inviteId: string;
  title: string;
  createdBy: string;
  guest: WaitingGuest;
  status: "waiting" | "admitted" | "rejected";
}

/** Lo que contesta la puerta pública. **Sin token mientras se espera.** */
export interface GuestEntryResponse {
  status: "waiting" | "admitted" | "rejected";
  url?: string;
  token?: string;
  room?: string;
  identity?: string;
  name: string;
  pass: string;
  title: string;
}

/** ¿Es de alguien de fuera esta identidad? Por el prefijo, como el servidor. */
export const isGuestIdentity = (identity: string) => identity.startsWith("guest:");

interface CallsState {
  /** Por canal: las reuniones abiertas que cuelgan de él. */
  bySpace: Record<string, CallInvite[]>;
  /** Por reunión: quién espera para entrar. */
  waiting: Record<string, WaitingGuest[]>;
  load: (orgId: string, spaceId: string) => Promise<void>;
  create: (a: { orgId: string; spaceId: string; title: string; ttlHours: number }) => Promise<CallInvite>;
  /** Abre una reunión con gente de fuera y muda a ella la llamada en la que estás. */
  inviteFromCall: (title: string, ttlHours: number) => Promise<MovedInvite>;
  revoke: (invite: CallInvite) => Promise<void>;
  /** El enlace de la reunión en la que estás, para mandarlo. */
  link: () => Promise<string>;
  kick: (identity: string) => Promise<void>;
  admit: (inviteId: string, guestId: string) => Promise<void>;
  reject: (inviteId: string, guestId: string) => Promise<void>;
}

export const useCalls = create<CallsState>(() => ({
  bySpace: {},
  waiting: {},
  load: (orgId, spaceId) => askCall({ ask: "loadInvites", orgId, spaceId }),
  create: (invite) => askCall<CallInvite>({ ask: "createInvite", ...invite }),
  inviteFromCall: (title, ttlHours) => askCall<MovedInvite>({ ask: "inviteFromCall", title, ttlHours }),
  revoke: (invite) => askCall({ ask: "closeInvite", inviteId: invite.id }),
  link: () => askCall<string>({ ask: "guestLink" }),
  kick: (identity) => askCall({ ask: "removeGuest", identity }),
  admit: (inviteId, guestId) => askCall({ ask: "admitGuest", inviteId, guestId }),
  reject: (inviteId, guestId) => askCall({ ask: "rejectGuest", inviteId, guestId }),
}));

mirror("lists", useCalls, ({ invites }) => ({ bySpace: invites }));
mirror("voice", useCalls, ({ lobbies }) => ({
  waiting: Object.fromEntries(lobbies.map((lobby) => [lobby.invite_id, lobby.guests])),
}));

/**
 * La puerta pública. **Sin sesión** (`auth = false`): quien entra por aquí no
 * tiene cuenta, y mandar un token —si hubiera uno guardado de otra visita— le
 * colaría una identidad que no es la que trae el enlace. Y sin sesión tampoco
 * se dispara el refresco, que en un 401 cerraría una sesión que no existe.
 */
export const publicCalls = {
  inspect: async (token: string) => {
    const r = await api.post<APIResponse<PublicCallInvite>>("/api/v1/public/calls/inspect", { token }, false);
    if (!r.data) throw new Error(r.error ?? "invite-invalid");
    return r.data;
  },
  /** Pedir entrar. Devuelve el pase; el token sólo si ya te dejaron. */
  join: async (token: string, name: string, pass: string | null) => {
    const r = await api.post<APIResponse<GuestEntryResponse>>(
      "/api/v1/public/calls/join",
      { token, name, pass: pass ?? "" },
      false,
    );
    if (!r.data) throw new Error(r.error ?? "invite-invalid");
    return r.data;
  },
  /** Preguntar, con el pase, si ya te dejaron entrar. */
  status: async (token: string, pass: string) => {
    const r = await api.post<APIResponse<GuestEntryResponse>>("/api/v1/public/calls/status", { token, pass }, false);
    if (!r.data) throw new Error(r.error ?? "invite-invalid");
    return r.data;
  },
};
