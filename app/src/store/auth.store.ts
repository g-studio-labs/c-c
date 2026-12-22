import { create } from "zustand";
import { persist, type PersistStorage } from "zustand/middleware";
import { core } from "@/lib/core/bridge";
import { isTauri } from "@/lib/platform";
import type { Session } from "@/types/auth";

interface AuthState {
  session: Session | null;
  accessToken: string | null;
  // guest: the user chose "continue as guest" from the login screen. Grants
  // access to the on-device tools (Image Tool, Crypto Tools) without signing in.
  guest: boolean;
  setAuth: (session: Session, accessToken: string, refreshToken: string) => void;
  setSession: (session: Session) => void;
  clearAuth: () => void;
  continueAsGuest: () => void;
  isAuthenticated: () => boolean;
  isGuest: () => boolean;
}


/**
 * La sesión es del core (`cac-core`), en el escritorio y en la web, no de aquí.
 *
 * El core guarda el par, lo renueva y lo persiste; aquí queda una **copia en
 * memoria** de quién está dentro y del token de acceso, que dura minutos y que
 * la pantalla usa para las subidas. El de refresh no se queda nunca aquí.
 *
 * La copia la pone `startCoreSession` al arrancar y la mantiene el core cada
 * vez que cambia. Lo de abajo sólo le **dice** lo que pasó.
 */
const tell = (told: Promise<unknown>) => void told.catch(() => {});

/** La forma en que zustand guarda este store en `localStorage`. */
const STORAGE_KEY = "cac-auth";

export interface LegacySession {
  session: Session;
  accessToken: string;
  refreshToken: string;
}

function savedState(): Record<string, unknown> {
  try {
    return JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "null")?.state ?? {};
  } catch {
    // Un almacenamiento ilegible es como uno vacío.
    return {};
  }
}

/**
 * La sesión que una versión anterior del escritorio dejó en `localStorage`, si la dejó.
 *
 * Se lee **aquí, al cargar el módulo**, antes de crear el store: en el
 * escritorio el store ya no guarda tokens, así que el primer cambio de estado
 * los borra del almacenamiento. Leerla después sería llegar tarde, y quien
 * actualizara la app aparecería en la pantalla de login.
 */
function readLegacySession(): LegacySession | null {
  if (!isTauri) return null;
  const { session, accessToken, refreshToken } = savedState() as Partial<LegacySession>;
  return session && accessToken && refreshToken ? { session, accessToken, refreshToken } : null;
}

export const legacySession: LegacySession | null = readLegacySession();

/**
 * Aquí sólo se guarda si se eligió entrar como invitado. En la web ese registro
 * es además donde el core tiene la sesión, así que se toca **ese campo y nada
 * más**: escribirlo entero sería borrar la sesión, o devolver un par ya gastado.
 * En el escritorio lo demás que hubiera es de una versión anterior y se va.
 */
const guestOnly: PersistStorage<Pick<AuthState, "guest">> = {
  getItem: () => ({ state: { guest: savedState().guest === true }, version: 0 }),
  setItem: (_, { state: { guest } }) => {
    const saved = savedState();
    if (!isTauri && (saved.guest === true) === guest) return;
    localStorage.setItem(STORAGE_KEY, JSON.stringify({ state: isTauri ? { guest } : { ...saved, guest }, version: 0 }));
  },
  removeItem: () => {},
};

export const useAuthStore = create<AuthState>()(
  persist(
    (set, get) => ({
      session: null,
      accessToken: null,
      guest: false,

      setAuth: (session, accessToken, refreshToken) => {
        tell(core.signIn(session, accessToken, refreshToken));
        set({ session, accessToken, guest: false });
      },

      setSession: (session) => {
        tell(core.updateSession(session));
        set({ session });
      },

      // Salir es cosa del core: revoca en el servidor y borra lo guardado.
      clearAuth: () => {
        tell(core.logout());
        set({ session: null, accessToken: null });
      },

      continueAsGuest: () => set({ guest: true }),

      isAuthenticated: () => !!get().accessToken,

      // A guest is someone in guest mode who is NOT actually signed in.
      isGuest: () => get().guest && !get().accessToken,
    }),
    {
      name: STORAGE_KEY,
      storage: guestOnly,
      partialize: ({ guest }) => ({ guest }),
    }
  )
);
