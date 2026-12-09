import type { RequestEvent } from "../bindings/RequestEvent";

/**
 * How a request moves through the Monitor's sphere. Each request is a particle
 * that flows along a filament into the core; what a module did to it decides
 * how it gets there.
 */
export type PulseKind =
  | "pass"
  /** Drifts in slowly, wobbling. */
  | "latency"
  /** Moves in jerky steps. */
  | "bandwidth"
  /** Jitters in lime and glitches the shell when it lands. */
  | "mutate"
  /** Turns red-orange and flares when it lands. */
  | "error"
  /** Stops partway, then turns red and fades. */
  | "timeout"
  /** Snaps off its filament halfway and flies out. */
  | "drop"
  /** Never travels: it scatters, and the whole cloud dissolves for a while. */
  | "offline";

/** The strongest thing that happened to `e`, as one pulse kind. */
export function pulseKind(e: RequestEvent): PulseKind {
  if (e.connection !== null) return "offline";
  const modules = new Set(e.applied.map((a) => a.module));
  if (modules.has("offline")) return "offline";
  if (modules.has("drop")) return "drop";
  if (modules.has("error")) return "error";
  if (modules.has("timeout")) return "timeout";
  if (e.body?.state === "failed" || e.status === null) return "drop";
  if (e.status >= 500) return "error";
  if (modules.has("mutate")) return "mutate";
  if (modules.has("bandwidth")) return "bandwidth";
  if (modules.has("latency")) return "latency";
  return "pass";
}

/** Whether the kind means the app got no proper answer. */
export const isFailure = (kind: PulseKind): boolean =>
  kind === "error" || kind === "timeout" || kind === "drop" || kind === "offline";

/**
 * Seconds a pulse takes to reach the core: longer for slower requests, on a
 * log scale so a 10 s request takes seconds, not minutes.
 */
export function pulseSeconds(e: RequestEvent, kind: PulseKind): number {
  const slow = Math.log10(Math.max(1, e.total_ms) + 1);
  switch (kind) {
    case "latency":
      return Math.min(4.5, 1.6 + 0.55 * Math.log10(Math.max(1, e.injected_ms) + 1));
    case "bandwidth":
      return Math.min(4, 1.4 + 0.4 * slow);
    case "timeout":
      return 2.6;
    case "offline":
      return 1.1;
    default:
      return Math.min(2.2, 0.9 + 0.25 * slow);
  }
}
