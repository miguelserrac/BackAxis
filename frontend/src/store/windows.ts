import { create } from "zustand";
import type { PanelKind } from "../components/windows/panels";

interface WindowsState {
  /** Panels of this window currently shown in a pop-out, with the pop-out label. */
  detached: Partial<Record<PanelKind, string>>;
  /** Pop-out side: true once the parent window has sent its state. */
  linked: boolean;
  setDetached: (kind: PanelKind, label: string | null) => void;
  setLinked: (v: boolean) => void;
}

export const useWindows = create<WindowsState>()((set) => ({
  detached: {},
  linked: false,
  setDetached: (kind, label) =>
    set((s) => {
      const detached = { ...s.detached };
      if (label) detached[kind] = label;
      else delete detached[kind];
      return { detached };
    }),
  setLinked: (linked) => set({ linked }),
}));

export const useDetached = (kind: PanelKind) => useWindows((s) => s.detached[kind] ?? null);
