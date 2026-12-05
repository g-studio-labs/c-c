import { api } from "@/lib/api";
import type { APIResponse } from "@/types/auth";

/**
 * Entrar en la app de escritorio con el navegador, del lado de la web (ver
 * `backend/internal/core/domain/desktop_sign_in.go`). El id del pedido viaja en
 * el `#` de la URL, que no llega a ningún servidor ni a sus logs, y todo va
 * **sin sesión** (`auth = false`): aprobar pide la contraseña siempre, aunque
 * el navegador ya tenga sesión web.
 */

export interface DesktopSignInInfo {
  deviceName: string;
  deviceOs: string;
  appVersion: string;
  createdAt: string;
  expiresAt: string;
  status: "pending" | "approved" | "expired";
}

/**
 * La única redirección a la que se navega: el loopback de la app, con su ruta
 * fija. El servidor ya la arma con lo guardado; esto es defensa en profundidad
 * por si una respuesta alterada intentara llevar la sesión a otro host.
 */
export const LOOPBACK_REDIRECT = /^http:\/\/127\.0\.0\.1:\d{1,5}\/callback\?/;

function must<T>(r: APIResponse<T>, fallback: string): T {
  if (!r.data) throw new Error(r.error ?? fallback);
  return r.data;
}

export const desktopSignIn = {
  inspect: async (requestId: string) =>
    must(
      await api.post<APIResponse<DesktopSignInInfo>>("/api/v1/auth/desktop/inspect", { requestId }, false),
      "request-unknown",
    ),

  approve: async (requestId: string, username: string, password: string) =>
    must(
      await api.post<APIResponse<{ redirect: string }>>(
        "/api/v1/auth/desktop/approve",
        { requestId, username, password },
        false,
      ),
      "request-unknown",
    ).redirect,
};
