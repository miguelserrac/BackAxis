import { create } from "zustand";
import { send } from "../lib/bus";

/** Shared engine data that several windows display. */
export type DataTopic = "cache" | "watchlists" | "snapshots" | "strategies" | "settings" | "mcp" | "paper" | "trials";

interface SyncState {
  versions: Record<DataTopic, number>;
  bump: (topic: DataTopic) => void;
}

/**
 * Version counters bumped when another window changes shared engine data
 * (SQLite cache, watchlists, journal…). Components add the counter to their
 * effect dependencies to refetch.
 */
export const useSync = create<SyncState>()((set) => ({
  versions: { cache: 0, watchlists: 0, snapshots: 0, strategies: 0, settings: 0, mcp: 0, paper: 0, trials: 0 },
  bump: (topic) => set((s) => ({ versions: { ...s.versions, [topic]: s.versions[topic] + 1 } })),
}));

export const useDataVersion = (topic: DataTopic) => useSync((s) => s.versions[topic]);

/** Tells every other window that shared engine data changed. */
export function notifyData(...topics: DataTopic[]) {
  send({ type: "data", topics });
}
