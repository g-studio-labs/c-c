import { api } from "@/lib/api";
import type { APIResponse, AuthResponse } from "@/types/auth";

/**
 * Passkeys on the web (the desktop gets them by signing in through the browser).
 * The JSON⇄ArrayBuffer conversion is written here instead of relying on
 * `parseCreationOptionsFromJSON`/`toJSON`: not every browser has them, and
 * password managers that wrap `navigator.credentials` may return plain objects.
 */

export interface Passkey {
  id: string;
  name: string;
  createdAt: string;
  lastUsedAt?: string;
}

export interface PasskeyChallenge {
  ceremonyId: string;
  options: { publicKey: any };
}

export interface PasskeyAnswer {
  ceremonyId: string;
  credential: unknown;
}

export type PasskeyProof = { password: string } | PasskeyAnswer;

export const passkeysSupported = (): boolean =>
  typeof window !== "undefined" && !!window.PublicKeyCredential && !!navigator.credentials;

export async function autofillSupported(): Promise<boolean> {
  if (!passkeysSupported()) return false;
  return (await window.PublicKeyCredential.isConditionalMediationAvailable?.()) ?? false;
}

export function fromBase64Url(value: string): Uint8Array<ArrayBuffer> {
  const binary = atob(value.replace(/-/g, "+").replace(/_/g, "/"));
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) out[i] = binary.charCodeAt(i);
  return out;
}

export function toBase64Url(value: ArrayBuffer): string {
  let binary = "";
  for (const byte of new Uint8Array(value)) binary += String.fromCharCode(byte);
  return btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

const descriptors = (list?: { id: string }[]) => list?.map((c) => ({ ...c, id: fromBase64Url(c.id) }));

export async function createPasskey(challenge: PasskeyChallenge): Promise<PasskeyAnswer> {
  const o = challenge.options.publicKey;
  const credential = (await navigator.credentials.create({
    publicKey: {
      ...o,
      challenge: fromBase64Url(o.challenge),
      user: { ...o.user, id: fromBase64Url(o.user.id) },
      excludeCredentials: descriptors(o.excludeCredentials),
    },
  })) as PublicKeyCredential;
  const response = credential.response as AuthenticatorAttestationResponse;
  return answer(challenge, credential, {
    clientDataJSON: toBase64Url(response.clientDataJSON),
    attestationObject: toBase64Url(response.attestationObject),
    transports: response.getTransports?.() ?? [],
  });
}

export async function getPasskey(
  challenge: PasskeyChallenge,
  extra: { signal?: AbortSignal; mediation?: CredentialMediationRequirement } = {},
): Promise<PasskeyAnswer> {
  const o = challenge.options.publicKey;
  const credential = (await navigator.credentials.get({
    ...extra,
    publicKey: { ...o, challenge: fromBase64Url(o.challenge), allowCredentials: descriptors(o.allowCredentials) },
  })) as PublicKeyCredential;
  const response = credential.response as AuthenticatorAssertionResponse;
  return answer(challenge, credential, {
    clientDataJSON: toBase64Url(response.clientDataJSON),
    authenticatorData: toBase64Url(response.authenticatorData),
    signature: toBase64Url(response.signature),
    userHandle: response.userHandle ? toBase64Url(response.userHandle) : undefined,
  });
}

function answer(challenge: PasskeyChallenge, credential: PublicKeyCredential, response: object): PasskeyAnswer {
  return {
    ceremonyId: challenge.ceremonyId,
    credential: {
      id: credential.id,
      rawId: toBase64Url(credential.rawId),
      type: credential.type,
      response,
      clientExtensionResults: credential.getClientExtensionResults?.() ?? {},
    },
  };
}

async function post<T>(path: string, body: unknown, auth: boolean): Promise<T> {
  const r = await api.post<APIResponse<T>>(`/api/v1/auth/${path}`, body, auth);
  if (!r.success) throw new Error(r.error ?? "passkey-error");
  return r.data as T;
}

export const passkeyApi = {
  signInOptions: () => post<PasskeyChallenge>("passkey/options", {}, false),
  signIn: (a: PasskeyAnswer) => post<AuthResponse>("passkey/login", { ...a, client: "web" }, false),
  desktopOptions: (requestId: string) => post<PasskeyChallenge>("desktop/passkey/options", { requestId }, false),
  desktopApprove: (requestId: string, a: PasskeyAnswer) =>
    post<{ redirect: string }>("desktop/passkey/approve", { requestId, ...a }, false),
  list: async () => (await api.get<APIResponse<Passkey[]>>("/api/v1/auth/passkeys", true)).data ?? [],
  proofOptions: () => post<PasskeyChallenge>("passkeys/proof-options", {}, true),
  addOptions: (proof: PasskeyProof) => post<PasskeyChallenge>("passkeys/options", proof, true),
  add: (a: PasskeyAnswer, name: string) => post<Passkey>("passkeys", { ...a, name }, true),
  rename: (id: string, name: string) => api.patch<APIResponse<unknown>>(`/api/v1/auth/passkeys/${id}`, { name }, true),
  remove: (id: string, proof: PasskeyProof) => post<void>(`passkeys/${id}/remove`, proof, true),
};
