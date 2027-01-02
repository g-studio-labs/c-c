import { create } from "zustand";
import type { IncomingRing, MovedCall, ScreenSource, VoicePeer as CorePeer, VoiceRecording, VoiceState } from "cac-web";

import { askCall, mirror, tellCall } from "@/lib/core/calls";
import type { Whole } from "@/lib/core/answers";
import { phraseFor } from "@/lib/server-errors";
import { useOrgsStore } from "@/store/orgs.store";
import { useTasksStore } from "@/store/tasks.store";

/**
 * La sala de voz en la que estás, y quién está contigo: lo que dice el core
 * (`core/src/voice.rs`), con los nombres que lee la pantalla. Aquí no se
 * decide nada; cada acción es un recado al core y lo que cambie vuelve solo.
 */

export type VoicePeer = Whole<CorePeer>;
export type Recording = VoiceRecording;
export type TimbreEntrante = Whole<IncomingRing>;

/** Una llamada tuya que todavía no ha contestado nadie. */
export interface TimbreSaliente {
  identity: string;
  name: string;
  /** Cuándo empezó a sonar, para el contador de la pantalla. */
  desde: number;
  /** Se rindió: veinte segundos sin respuesta, o el otro lado dijo que no. */
  sinRespuesta: boolean;
}

/** La entrada de alguien de fuera, como la da la puerta pública, y cómo quiere entrar. */
export interface GuestEntry {
  url: string;
  token: string;
  identity: string;
  pass: string;
  title: string;
  /** El enlace firmado de la invitación: con él y el pase, el chat de la llamada. */
  inviteToken: string;
  mic: boolean;
  camera: boolean;
}

interface VoiceReading {
  /** El canal cuya sala está abierta. En una reunión es null, aunque cuelgue de uno. */
  spaceId: string | null;
  meetId: string | null;
  /** El canal del que cuelga la reunión. */
  meetSpaceId: string | null;
  /** La llamada guardada, de la que cuelga el chat. */
  sessionId: string | null;
  /** Un invitado con chat: lee y escribe el de la llamada con su pase. */
  guestChat: boolean;
  title: string | null;
  /** Entraste con un enlace y sin cuenta: no se ofrece nada que necesite sesión. */
  visitor: boolean;
  orgId: string | null;
  spaceName: string | null;
  estado: "fuera" | "entrando" | "dentro";
  /** La sala ocupa la pantalla. Minimizar sólo quita esto: no cuelga. */
  escenario: boolean;
  gente: VoicePeer[];
  hablando: string[];
  hablandoYo: boolean;
  /** Un mapa: «no sé» y «abierto» no son lo mismo. */
  mudos: Record<string, boolean>;
  latencia: number | null;
  video: Record<string, boolean>;
  /** Quién comparte pantalla, de los demás. */
  pantalla: string | null;
  compartiendo: boolean;
  eligiendoPantalla: ScreenSource[] | null;
  llamando: TimbreSaliente | null;
  entrante: TimbreEntrante | null;
  /** La llamada se mudó a una reunión y te fuiste con ella (`FollowMove`). */
  mudanza: Whole<MovedCall> | null;
  yo: string | null;
  mic: boolean;
  sordo: boolean;
  cam: boolean;
  /** Lo enciende el motor con el metadata de la sala, nunca el botón. */
  recording: Recording | null;
  error: string | null;
  /** De qué canal es el error: cada botón de entrar enseña sólo el suyo. */
  errorSpaceId: string | null;
  /** Quién está en la voz de cada canal, sin haber entrado. */
  ocupacion: Record<string, VoicePeer[]>;
}

interface VoiceActions {
  /** `donde` hace falta cuando el canal no es de la org que está en pantalla. */
  entrar: (spaceId: string, donde?: { orgId?: string | null; spaceName?: string | null }) => Promise<void>;
  entrarEnReunion: (inviteId: string) => Promise<void>;
  entrarComoInvitado: (entrada: GuestEntry) => Promise<void>;
  limpiarMudanza: () => void;
  limpiarError: () => void;
  salir: () => Promise<void>;
  abrirEscenario: () => void;
  cerrarEscenario: () => void;
  alternarMic: () => Promise<void>;
  alternarSordera: () => Promise<void>;
  alternarCam: () => Promise<void>;
  alternarCompartir: () => Promise<void>;
  compartirPantalla: (source: ScreenSource) => Promise<void>;
  cancelarEleccionPantalla: () => void;
  timbrar: (userId: string, nombre: string) => Promise<void>;
  cancelarTimbre: () => Promise<void>;
  aceptarEntrante: () => Promise<void>;
  rechazarEntrante: () => Promise<void>;
}

const PHASE = { Out: "fuera", Joining: "entrando", In: "dentro" } as const;

export function readVoice(voice: Whole<VoiceState>): VoiceReading {
  const { outgoing, picking, error } = voice;
  return {
    spaceId: voice.space_id ?? null,
    meetId: voice.meet_id ?? null,
    meetSpaceId: voice.meet_space_id ?? null,
    sessionId: voice.session_id ?? null,
    guestChat: voice.guest_chat,
    title: voice.title ?? null,
    visitor: voice.visitor,
    orgId: voice.org_id ?? null,
    spaceName: voice.space_name ?? null,
    estado: PHASE[voice.phase],
    escenario: voice.stage_open,
    gente: voice.people,
    hablando: voice.speaking,
    hablandoYo: voice.self_speaking,
    mudos: voice.muted,
    latencia: voice.latency_ms ?? null,
    video: Object.fromEntries(voice.cameras.map((identity) => [identity, true])),
    pantalla: voice.screens.find((identity) => identity !== voice.me) ?? null,
    compartiendo: voice.sharing === "On",
    eligiendoPantalla: picking ? [...picking.screens, ...picking.windows] : null,
    llamando: outgoing
      ? {
          identity: outgoing.user_id,
          name: outgoing.name,
          desde: Date.parse(outgoing.started_at),
          sinRespuesta: outgoing.unanswered,
        }
      : null,
    entrante: voice.incoming ?? null,
    mudanza: voice.moved ?? null,
    yo: voice.me ?? null,
    mic: voice.mic,
    sordo: voice.deaf,
    cam: voice.camera === "On",
    recording: voice.recording ?? null,
    error: error ? phraseFor(error.code, error.message || error.code) : null,
    errorSpaceId: error?.space_id ?? null,
    ocupacion: voice.occupancy,
  };
}

const NOTHING: VoiceReading = {
  spaceId: null, meetId: null, meetSpaceId: null, sessionId: null, guestChat: false, title: null, visitor: false,
  orgId: null, spaceName: null, estado: "fuera", escenario: false, gente: [], hablando: [], hablandoYo: false,
  mudos: {}, latencia: null, video: {}, pantalla: null, compartiendo: false, eligiendoPantalla: null,
  llamando: null, entrante: null, mudanza: null, yo: null, mic: true, sordo: false, cam: false, recording: null,
  error: null, errorSpaceId: null, ocupacion: {},
};

/** La tarjeta de quien llama, tal como la dio el core: se le devuelve la misma. */
function answering(ask: "acceptRing" | "declineRing"): Promise<void> {
  const ring = useVoice.getState().entrante;
  return ring ? askCall({ ask, ring }) : Promise.resolve();
}

export const useVoice = create<VoiceReading & VoiceActions>(() => ({
  ...NOTHING,

  entrar: (spaceId, donde) =>
    askCall({
      ask: "joinChannel",
      spaceId,
      // El árbol y la org de la pantalla los sabe la pantalla.
      orgId: donde?.orgId ?? useOrgsStore.getState().currentOrgId ?? null,
      spaceName: donde?.spaceName ?? useTasksStore.getState().tree.find((space) => space.id === spaceId)?.name ?? null,
    }),
  entrarEnReunion: (inviteId) => askCall({ ask: "joinMeeting", inviteId }),
  entrarComoInvitado: (entry) => askCall({ ask: "joinAsGuest", entry }),
  limpiarMudanza: () => tellCall({ ask: "clearMoved" }),
  limpiarError: () => tellCall({ ask: "clearError" }),
  salir: () => askCall({ ask: "leave" }),
  abrirEscenario: () => tellCall({ ask: "openStage" }),
  cerrarEscenario: () => tellCall({ ask: "closeStage" }),
  alternarMic: () => askCall({ ask: "toggleMic" }),
  alternarSordera: () => askCall({ ask: "toggleDeaf" }),
  alternarCam: () => askCall({ ask: "toggleCamera" }),
  alternarCompartir: () => askCall({ ask: "toggleShare" }),
  compartirPantalla: (source) => askCall({ ask: "pickScreen", source }),
  cancelarEleccionPantalla: () => tellCall({ ask: "cancelPick" }),
  timbrar: (userId, name) => askCall({ ask: "ring", userId, name }),
  cancelarTimbre: () => askCall({ ask: "cancelRing" }),
  aceptarEntrante: () => answering("acceptRing"),
  rechazarEntrante: () => answering("declineRing"),
}));

mirror("voice", useVoice, readVoice);
