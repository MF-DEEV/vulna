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

/** What the readouts need from one request, kept for 60 s regardless of how
 * many events the log buffer holds. */
export interface Sample {
  /** When the request finished, unix ms. */
  end: number;
  total: number;
  hit: boolean;
  serverError: boolean;
}

export function sampleOf(e: RequestEvent): Sample {
  return {
    end: e.started_at_ms + e.total_ms,
    total: e.total_ms,
    hit: isBroken(e),
    serverError: e.status !== null && e.status >= 500,
  };
}

/**
 * Windows are measured from when a request finished, which is when its event
 * arrives; a request slower than the window would otherwise never count. Samples
 * that look like they finished in the future (clock skew between the browser and
 * a remote Vulna) count as just finished.
 */
export function computeReadouts(samples: readonly Sample[], now: number): Readouts {
  const times: number[] = [];
  let hits = 0;
  let serverErrors = 0;
  for (const s of samples) {
    const age = Math.max(0, now - s.end);
    if (age >= LONG_WINDOW_MS) continue;
    if (s.serverError) serverErrors += 1;
    if (age < SHORT_WINDOW_MS) {
      times.push(s.total);
      if (s.hit) hits += 1;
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

/** Longest window any readout looks at, plus slack for late events. */
export const SAMPLE_RETENTION_MS = LONG_WINDOW_MS + 5_000;

/** Which way a number went against the window before. */
export type Trend = "up" | "down" | "flat";

/** `up` or `down` when `now` moved more than `tolerance` away from `before`. */
export function trendOf(now: number, before: number, tolerance = 0): Trend {
  if (now - before > tolerance) return "up";
  if (before - now > tolerance) return "down";
  return "flat";
}

/** The readouts, with the 10 s before them for the trend arrows. */
export interface Glance extends Readouts {
  /** Requests a module touched in the last 10 s. */
  hits: number;
  /** The same figures for the 10 s before that. */
  before: { rps: number; hitPct: number; hits: number; serverErrors: number };
  /** 5xx answers in the last 10 s, against `before.serverErrors`. */
  recentServerErrors: number;
}

/**
 * `computeReadouts` plus the previous 10 s window, so each number can say
 * whether it is rising or falling.
 */
export function computeGlance(samples: readonly Sample[], now: number): Glance {
  const readouts = computeReadouts(samples, now);
  let hits = 0;
  let recentServerErrors = 0;
  let prevCount = 0;
  let prevHits = 0;
  let prevServerErrors = 0;
  for (const s of samples) {
    const age = Math.max(0, now - s.end);
    if (age < SHORT_WINDOW_MS) {
      if (s.hit) hits += 1;
      if (s.serverError) recentServerErrors += 1;
    } else if (age < SHORT_WINDOW_MS * 2) {
      prevCount += 1;
      if (s.hit) prevHits += 1;
      if (s.serverError) prevServerErrors += 1;
    }
  }
  return {
    ...readouts,
    hits,
    recentServerErrors,
    before: {
      rps: prevCount / (SHORT_WINDOW_MS / 1000),
      hitPct: prevCount === 0 ? 0 : (prevHits / prevCount) * 100,
      hits: prevHits,
      serverErrors: prevServerErrors,
    },
  };
}

/** Requests a second in each `bucketMs` slice of the last `windowMs`, oldest first. */
export function rateBuckets(
  samples: readonly Sample[],
  now: number,
  windowMs = LONG_WINDOW_MS,
  bucketMs = 5_000,
): number[] {
  if (!(bucketMs > 0) || !(windowMs > 0)) return [];
  const count = Math.ceil(windowMs / bucketMs);
  const buckets = Array.from({ length: count }, () => 0);
  for (const s of samples) {
    const age = Math.max(0, now - s.end);
    if (age >= windowMs) continue;
    const index = count - 1 - Math.floor(age / bucketMs);
    if (index >= 0) buckets[index] = (buckets[index] ?? 0) + 1;
  }
  return buckets.map((n) => n / (bucketMs / 1000));
}
