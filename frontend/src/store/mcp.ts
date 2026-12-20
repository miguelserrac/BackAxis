import { create } from "zustand";
import { api } from "../lib/api";
import type { McpSettingsPatch, McpStatus } from "../lib/types";

interface McpState {
  status: McpStatus | null;
  loading: boolean;
  error: string | null;
  load: () => Promise<void>;
  update: (patch: McpSettingsPatch) => Promise<McpStatus>;
  regenerateToken: () => Promise<McpStatus>;
}

/**
 * Local MCP server state. The engine owns the settings (it serves `/mcp` and the
 * desktop shell reads the port from its file), so every window reads them from the
 * engine and refreshes when another window changes them or the engine reports a change.
 */
export const useMcp = create<McpState>()((set) => ({
  status: null,
  loading: false,
  error: null,
  load: async () => {
    set({ loading: true });
    try {
      set({ status: await api.mcpStatus(), error: null, loading: false });
    } catch (e) {
      set({ error: (e as Error).message, loading: false });
    }
  },
  update: async (patch) => {
    const status = await api.updateMcp(patch);
    set({ status, error: null });
    return status;
  },
  regenerateToken: async () => {
    const status = await api.regenerateMcpToken();
    set({ status, error: null });
    return status;
  },
}));
