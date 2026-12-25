import { useCallback, useEffect, useRef, useState } from "react";
import { api, ApiError, newJobId } from "../lib/api";
import type { JobStatus } from "../lib/types";

export interface JobState {
  running: boolean;
  cancelling: boolean;
  progress: number | null; // 0–100 when the engine reports a total
  done: number;
  total: number;
  /** Phase reported by the engine, if any. */
  message: string;
}

const IDLE: JobState = { running: false, cancelling: false, progress: null, done: 0, total: 0, message: "" };

/**
 * Runs a long engine request as a cancellable job: generates the job id, polls
 * real progress while it runs and exposes `cancel()`. A cancelled run resolves
 * to `null` instead of throwing, so callers only handle genuine errors.
 */
export function useJob() {
  const [state, setState] = useState<JobState>(IDLE);
  const current = useRef<string | null>(null);
  const timer = useRef<ReturnType<typeof setInterval> | null>(null);

  const stopPolling = () => {
    if (timer.current) clearInterval(timer.current);
    timer.current = null;
  };
  useEffect(() => stopPolling, []);

  const run = useCallback(async <T,>(fn: (jobId: string) => Promise<T>): Promise<T | null> => {
    const id = newJobId();
    current.current = id;
    setState({ ...IDLE, running: true });
    stopPolling();
    timer.current = setInterval(() => {
      api
        .job(id)
        .then((j: JobStatus) => {
          if (current.current !== id) return;
          setState((s) => ({
            ...s,
            progress: j.progress_pct,
            done: j.done,
            total: j.total,
            message: j.message,
            cancelling: s.cancelling || j.status === "cancelling",
          }));
        })
        .catch(() => undefined); // not registered yet, or finished and pruned
    }, 400);
    try {
      return await fn(id);
    } catch (e) {
      if (e instanceof ApiError && e.cancelled) return null;
      throw e;
    } finally {
      stopPolling();
      if (current.current === id) {
        current.current = null;
        setState(IDLE);
      }
    }
  }, []);

  const cancel = useCallback(() => {
    const id = current.current;
    if (!id) return;
    setState((s) => ({ ...s, cancelling: true }));
    api.cancelJob(id).catch(() => undefined);
  }, []);

  return { ...state, run, cancel };
}
