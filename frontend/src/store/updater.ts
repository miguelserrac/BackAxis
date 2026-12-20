import { create } from "zustand";
import { persist } from "zustand/middleware";
import { checkForUpdate, type UpdateChannel, type UpdateHandle, type UpdateProgress } from "../lib/updater";

type Status = "idle" | "checking" | "available" | "none" | "downloading" | "installing" | "error";

interface UpdaterState {
  autoCheck: boolean;
  channel: UpdateChannel;
  dismissedVersion: string | null;
  lastChecked: number | null;
  status: Status;
  update: UpdateHandle | null;
  progress: UpdateProgress | null;
  error: string | null;
  setAutoCheck: (v: boolean) => void;
  setChannel: (c: UpdateChannel) => void;
  check: (opts?: { silent?: boolean }) => Promise<void>;
  install: () => Promise<void>;
  postpone: () => void;
}

export const useUpdater = create<UpdaterState>()(
  persist(
    (set, get) => ({
      autoCheck: true,
      channel: "stable",
      dismissedVersion: null,
      lastChecked: null,
      status: "idle",
      update: null,
      progress: null,
      error: null,
      setAutoCheck: (autoCheck) => set({ autoCheck }),
      setChannel: (channel) => set({ channel, status: "idle", update: null }),
      check: async ({ silent } = {}) => {
        if (get().status === "checking" || get().status === "downloading") return;
        set({ status: "checking", error: null });
        try {
          const update = await checkForUpdate(get().channel);
          set({ update, status: update ? "available" : "none", lastChecked: Date.now() });
          // A manual check always resurfaces a postponed version.
          if (update && !silent) set({ dismissedVersion: null });
        } catch (e) {
          const msg = String((e as Error)?.message ?? e);
          set({ status: silent ? "idle" : "error", error: msg === "desktop-only" ? "desktop-only" : msg });
        }
      },
      install: async () => {
        const u = get().update;
        if (!u) return;
        set({ status: "downloading", progress: { downloaded: 0, total: null }, error: null });
        try {
          await u.install((progress) => set({ progress, status: progress.total && progress.downloaded >= progress.total ? "installing" : "downloading" }));
          set({ status: "installing" });
        } catch (e) {
          set({ status: "error", error: String((e as Error)?.message ?? e) });
        }
      },
      postpone: () => set({ dismissedVersion: get().update?.version ?? null }),
    }),
    {
      name: "backaxis-updater",
      partialize: (s) => ({ autoCheck: s.autoCheck, channel: s.channel, dismissedVersion: s.dismissedVersion, lastChecked: s.lastChecked }),
    },
  ),
);
