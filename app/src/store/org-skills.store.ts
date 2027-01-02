import { create } from "zustand";

import { core } from "@/lib/core/bridge";
import type { SkillsView } from "@/lib/core/org";

/** The skills of the organization being looked at, as the core has them. */
export const useOrgSkillsStore = create<SkillsView>()(() => ({
  orgId: null,
  skills: [],
  loading: false,
  error: null,
  selectedSlug: null,
  selectedVersion: null,
  detail: null,
  detailLoading: false,
  detailError: null,
}));

/** Called by the start, with the core already up. */
export function connectOrgSkillsToCore(): Promise<void> {
  return core.on("orgSkills", (state) => useOrgSkillsStore.setState(state as SkillsView));
}
