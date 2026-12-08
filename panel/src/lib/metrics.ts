import type { RequestEvent } from "../bindings/RequestEvent";
import { isBroken } from "./events";

export interface Readouts {
  /** Requests per second over the last 10 s. */
  rps: number;
  /** Share of requests in the last 10 s that a module touched, 0..100. */
  hitPct: number;
  /** 95th percentile of the total time over the last 10 s, in ms. */
  p95: number;
  /** Responses with a 5xx status in the last 60 s. */
  serverErrors: number;
}

const SHORT_WINDOW_MS = 10_000;
const LONG_WINDOW_MS = 60_000;

/** Nearest-rank percentile of an ascending array. */
export function percentile(sorted: readonly number[], p: number): number {
  if (sorted.length === 0) return 0;
  const rank = Math.ceil((p / 100) * sorted.length);
  return sorted[Math.min(sorted.length, Math.max(1, rank)) - 1] ?? 0;
}

/** `events` may be in any order; only their timestamps matter. */
export function computeReadouts(events: readonly RequestEvent[], now: number): Readouts {
  const times: number[] = [];
  let hits = 0;
  let serverErrors = 0;
  for (const e of events) {
    const age = now - e.started_at_ms;
    if (age < 0 || age >= LONG_WINDOW_MS) continue;
    if (e.status !== null && e.status >= 500) serverErrors += 1;
    if (age < SHORT_WINDOW_MS) {
      times.push(e.total_ms);
      if (isBroken(e)) hits += 1;
    }
  }
  times.sort((a, b) => a - b);
  return {
    rps: times.length / (SHORT_WINDOW_MS / 1000),
    hitPct: times.length === 0 ? 0 : (hits / times.length) * 100,
    p95: percentile(times, 95),
    serverErrors,
  };
}
