import { useEffect, useState } from "react";
import { api } from "../lib/api";
import type { SymbolHit } from "../lib/types";

export function useSymbolSearch(query: string, enabled = true) {
  const [hits, setHits] = useState<SymbolHit[]>([]);
  const [loading, setLoading] = useState(false);

  useEffect(() => {
    if (!enabled) return;
    const ctrl = new AbortController();
    setLoading(true);
    const timer = setTimeout(async () => {
      try {
        setHits(await api.searchSymbols(query.trim(), ctrl.signal));
      } catch {
        /* keep previous hits */
      } finally {
        if (!ctrl.signal.aborted) setLoading(false);
      }
    }, query ? 180 : 0);
    return () => {
      ctrl.abort();
      clearTimeout(timer);
    };
  }, [query, enabled]);

  return { hits, loading };
}
