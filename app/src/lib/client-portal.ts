import { api, apiUrl, refreshAccessToken } from "@/lib/api";
import { useAuthStore } from "@/store/auth.store";
import type { APIResponse } from "@/types/auth";
import type { ClientItem, ClientItemDetail, ClientSpace } from "@/types/client";

const base = (spaceId: string) => `/api/v1/client/spaces/${spaceId}/items`;

export async function fetchClientSpaces(): Promise<ClientSpace[]> {
  const res = await api.get<APIResponse<ClientSpace[]>>("/api/v1/client/spaces/");
  return res.data ?? [];
}

export async function fetchClientItems(spaceId: string, query: string, offset = 0) {
  const qs = new URLSearchParams({ q: query, offset: String(offset) });
  const res = await api.get<APIResponse<{ items: ClientItem[]; total: number }>>(`${base(spaceId)}?${qs}`);
  return res.data ?? { items: [], total: 0 };
}

export async function fetchClientItem(spaceId: string, itemId: string): Promise<ClientItemDetail> {
  const res = await api.get<APIResponse<ClientItemDetail>>(`${base(spaceId)}/${itemId}`);
  return res.data!;
}

export async function replyAsClient(spaceId: string, itemId: string, body: string, files: File[]) {
  const form = new FormData();
  form.append("body", body);
  files.forEach((f) => form.append("images", f));
  const res = await api.postForm<APIResponse<ClientItemDetail>>(`${base(spaceId)}/${itemId}/comments`, form);
  return res.data!;
}

/**
 * Los adjuntos se sirven sólo con la sesión en la cabecera, nunca con una
 * dirección firmada que sobreviviría al acceso: por eso se bajan como bytes.
 */
export async function fetchClientFile(spaceId: string, itemId: string, imageId: string): Promise<Blob> {
  const get = () =>
    fetch(apiUrl(`${base(spaceId)}/${itemId}/images/${imageId}`), {
      headers: { Authorization: `Bearer ${useAuthStore.getState().accessToken}` },
    });
  let res = await get();
  if (res.status === 401 && (await refreshAccessToken())) res = await get();
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return res.blob();
}
