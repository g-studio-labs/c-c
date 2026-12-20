import { api } from "@/lib/api";
import type { APIResponse } from "@/types/auth";
import type {
  CreateOrgSkillPayload,
  DecisionSearchCandidate,
  OrgSkillDetail,
  OrgSkillSummary,
  UpdateOrgSkillPayload,
} from "@/types/org-skill";

const BUILTIN_SLUGS = new Set([
  "cac-work",
  "cac-consolidar",
  "cac-catch-up",
  "cac-listen",
  "cac-goal",
  "cac-tablero",
  "cac-ux-review",
]);

export function validateSkillSlug(raw: string): string | null {
  const slug = raw.trim();
  if (!slug || slug.length > 64 || !/^[a-z0-9]+(-[a-z0-9]+)*$/.test(slug)) {
    return "invalid-slug";
  }
  if (BUILTIN_SLUGS.has(slug) || slug.startsWith("cac-")) {
    return "reserved-slug";
  }
  return null;
}

export function validateSkillFilePath(path: string): string | null {
  if (!path || path !== path.trim() || path.includes("\0") || path.includes("\\") || path.startsWith("/") || path.includes("..")) {
    return "invalid-path";
  }
  const parts = path.split("/");
  if (parts.length !== 2) return "invalid-path";
  const [dir, name] = parts;
  if (dir !== "scripts" && dir !== "references") return "invalid-path";
  if (
    !name ||
    name === "." ||
    name === ".." ||
    name.endsWith(".") ||
    !/^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$/.test(name)
  ) {
    return "invalid-path";
  }
  return null;
}

export function slugifySkillName(name: string): string {
  return name
    .toLowerCase()
    .trim()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 64);
}

export async function listOrgSkills(
  orgId: string,
  opts?: { spaceId?: string; includeDisabled?: boolean },
): Promise<OrgSkillSummary[]> {
  const params = new URLSearchParams();
  if (opts?.spaceId) params.set("spaceId", opts.spaceId);
  if (opts?.includeDisabled) params.set("includeDisabled", "true");
  const qs = params.toString() ? `?${params.toString()}` : "";
  const res = await api.get<APIResponse<OrgSkillSummary[]>>(`/api/v1/orgs/${orgId}/skills${qs}`, true);
  if (!res.success) throw new Error(res.error ?? "Failed to load skills");
  return res.data ?? [];
}

export async function getOrgSkill(
  orgId: string,
  slugOrId: string,
  version?: number,
): Promise<OrgSkillDetail> {
  const qs = version && version > 0 ? `?version=${version}` : "";
  const res = await api.get<APIResponse<OrgSkillDetail>>(
    `/api/v1/orgs/${orgId}/skills/${encodeURIComponent(slugOrId)}${qs}`,
    true,
  );
  if (!res.success || !res.data) throw new Error(res.error ?? "Failed to load skill");
  return res.data;
}

export async function createOrgSkill(
  orgId: string,
  payload: CreateOrgSkillPayload,
): Promise<OrgSkillDetail> {
  const res = await api.post<APIResponse<OrgSkillDetail>>(
    `/api/v1/orgs/${orgId}/skills`,
    payload,
    true,
  );
  if (!res.success || !res.data) throw new Error(res.error ?? "Failed to create skill");
  return res.data;
}

export async function updateOrgSkill(
  orgId: string,
  slugOrId: string,
  payload: UpdateOrgSkillPayload,
): Promise<OrgSkillDetail> {
  const res = await api.put<APIResponse<OrgSkillDetail>>(
    `/api/v1/orgs/${orgId}/skills/${encodeURIComponent(slugOrId)}`,
    payload,
    true,
  );
  if (!res.success || !res.data) throw new Error(res.error ?? "Failed to update skill");
  return res.data;
}

export async function deleteOrgSkill(orgId: string, slugOrId: string): Promise<void> {
  const res = await api.delete<APIResponse<{ deleted: boolean }>>(
    `/api/v1/orgs/${orgId}/skills/${encodeURIComponent(slugOrId)}`,
  );
  if (!res.success) throw new Error(res.error ?? "Failed to delete skill");
}

interface SearchDocHit {
  kind: string;
  id: string;
  title: string;
  where?: string;
}

export async function searchOrgDecisions(
  orgId: string,
  query: string,
): Promise<DecisionSearchCandidate[]> {
  const q = query.trim();
  if (q.length < 2) return [];
  const params = new URLSearchParams({ q, orgId, limit: "15" });
  const res = await api.get<APIResponse<{ docs?: SearchDocHit[] }>>(
    `/api/v1/search?${params.toString()}`,
    true,
  );
  if (!res.success || !res.data?.docs) return [];
  return res.data.docs
    .filter((d) => d.kind === "decision")
    .map((d) => ({ id: d.id, title: d.title, where: d.where }));
}
