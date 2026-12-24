import { create } from "zustand";
import { persist } from "zustand/middleware";

interface GuideState {
  seen: Record<string, true>;
  markSeen: (key: string) => void;
}

/** Qué guías ya salieron solas, por persona: en una máquina compartida, cada quien ve la suya. */
export const useGuideStore = create<GuideState>()(
  persist((set) => ({ seen: {}, markSeen: (key) => set((s) => ({ seen: { ...s.seen, [key]: true } })) }), { name: "cac-guides" }),
);
