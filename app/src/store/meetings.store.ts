import { create } from "zustand";
import type { Meeting as CoreMeeting, MeetingDraft as CoreDraft, MeetingOccurrence as CoreOccurrence, MeetingStart } from "cac-web";

import { askCall, mirror, tellCall } from "@/lib/core/calls";
import type { Whole } from "@/lib/core/answers";

/**
 * Las reuniones periódicas de una organización, como las lleva el core.
 *
 * **La hora no es un instante**: se guarda «09:00» y la zona en la que esas
 * nueve significan algo. `nextFireAt` y `at` sí lo son, ya calculados por el
 * servidor: se pintan, no se calculan aquí.
 */
export type Meeting = Omit<Whole<CoreMeeting>, "freq"> & { freq: "daily" | "weekly" | "monthly" };
export type MeetingDraft = Omit<CoreDraft, "freq" | "interval"> & { freq: Meeting["freq"]; interval?: number };
export type MeetingOccurrence = Whole<CoreOccurrence>;
/** El aviso que acaba de sonar. Se va solo a la hora que dijo el servidor. */
export type ReunionEntrante = Whole<MeetingStart>;

interface MeetingsState {
  meetings: Meeting[];
  /** Las ocurrencias de la ventana que se está pintando. */
  agenda: MeetingOccurrence[];
  loading: boolean;
  entrante: ReunionEntrante | null;
  descartar: () => void;
  fetch: (orgId: string) => Promise<void>;
  fetchAgenda: (orgId: string, days?: number) => Promise<void>;
  create: (orgId: string, draft: MeetingDraft) => Promise<void>;
  update: (id: string, orgId: string, draft: MeetingDraft) => Promise<void>;
  /** Sólo la pausa: no puede moverle la hora. */
  setPaused: (id: string, orgId: string, paused: boolean) => Promise<void>;
  remove: (id: string, orgId: string) => Promise<void>;
  /** Reemplaza la lista de excluidos: quién no recibe el aviso. */
  setExcluded: (id: string, orgId: string, userIds: string[]) => Promise<void>;
}

const whole = (draft: MeetingDraft): CoreDraft => ({ ...draft, interval: draft.interval ?? 1 });

export const useMeetingsStore = create<MeetingsState>(() => ({
  meetings: [],
  agenda: [],
  loading: false,
  entrante: null,
  descartar: () => tellCall({ ask: "dismissMeetingStart" }),
  fetch: (orgId) => askCall({ ask: "loadMeetings", orgId }),
  fetchAgenda: (orgId, days = 60) => askCall({ ask: "loadAgenda", orgId, days }),
  create: (orgId, draft) => askCall({ ask: "createMeeting", orgId, draft: whole(draft) }),
  update: (id, orgId, draft) => askCall({ ask: "updateMeeting", orgId, id, draft: whole(draft) }),
  setPaused: (id, orgId, paused) => askCall({ ask: "pauseMeeting", orgId, id, paused }),
  remove: (id, orgId) => askCall({ ask: "deleteMeeting", orgId, id }),
  setExcluded: (id, orgId, userIds) => askCall({ ask: "excludeFromMeeting", orgId, id, userIds }),
}));

mirror("lists", useMeetingsStore, ({ meetings, agenda, loadingMeetings }) => ({
  meetings: meetings as Meeting[],
  agenda,
  loading: loadingMeetings,
}));
mirror("voice", useMeetingsStore, (voice) => ({ entrante: voice.meeting_start ?? null }));
