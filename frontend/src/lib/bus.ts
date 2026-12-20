/**
 * Cross-window message bus.
 *
 * Two transports, deduplicated by message id:
 *  - BroadcastChannel: same-origin, in-process structured clone. Fast, and the only
 *    transport allowed to carry heavy payloads (backtest results).
 *  - Tauri events: relayed by the shell to every window. Used as a fallback and only
 *    ever carries the light form of a message (references, never full results).
 */
import { instanceId, multiWindow, windowLabel } from "./windowing";

export interface BusMessage {
  type: string;
  /** Optional target window label; when absent every window receives it. */
  to?: string;
  [key: string]: unknown;
}

interface Envelope extends BusMessage {
  id: string;
  from: string;
  fromLabel: string;
}

type Handler = (msg: Envelope) => void;

const EVENT = "backaxis://bus";
const handlers = new Map<string, Set<Handler>>();
const seen: string[] = [];
const seenSet = new Set<string>();
let seq = 0;

const channel: BroadcastChannel | null = (() => {
  try {
    return typeof BroadcastChannel !== "undefined" ? new BroadcastChannel("backaxis") : null;
  } catch {
    return null;
  }
})();

function deliver(msg: Envelope) {
  if (!msg || msg.from === instanceId || seenSet.has(msg.id)) return;
  if (msg.to && msg.to !== windowLabel) return;
  seenSet.add(msg.id);
  seen.push(msg.id);
  if (seen.length > 600) seenSet.delete(seen.shift()!);
  handlers.get(msg.type)?.forEach((h) => h(msg));
  handlers.get("*")?.forEach((h) => h(msg));
}

channel?.addEventListener("message", (e: MessageEvent) => deliver(e.data as Envelope));

let tauriEmit: ((payload: Envelope) => void) | null = null;
if (multiWindow) {
  import("@tauri-apps/api/event")
    .then(({ emit, listen }) => {
      tauriEmit = (payload) => void emit(EVENT, payload).catch(() => undefined);
      return listen<Envelope>(EVENT, (e) => deliver(e.payload));
    })
    .catch(() => undefined);
}

/**
 * Sends a message to other windows. `light` is the form relayed through the shell;
 * pass `null` to keep a message on the in-process channel only.
 */
export function send(msg: BusMessage, light?: BusMessage | null) {
  const id = `${instanceId}:${++seq}`;
  const env: Envelope = { ...msg, id, from: instanceId, fromLabel: windowLabel };
  try {
    channel?.postMessage(env);
  } catch {
    /* uncloneable payload: the light form below still goes out */
  }
  if (tauriEmit && light !== null) tauriEmit({ ...(light ?? msg), id, from: instanceId, fromLabel: windowLabel });
}

export function on(type: string, handler: Handler): () => void {
  let set = handlers.get(type);
  if (!set) handlers.set(type, (set = new Set()));
  set.add(handler);
  return () => set!.delete(handler);
}

export type { Envelope };
