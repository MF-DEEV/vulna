import type { RequestEvent } from "../bindings/RequestEvent";
import { isBroken } from "./events";

/** Requests that started within one slice of the chart's time axis. */
export interface Column {
  /** The middle of the slice, Unix ms. */
  atMs: number;
  passed: number;
  broken: number;
  /** The tallest passed and broken request, in ms on the chart; 0 without one. */
  passedMs: number;
  brokenMs: number;
}

/**
 * `events` grouped by start time into slices of `sliceMs`, empty ones left
 * out. Slices sit at fixed times, so a column keeps its requests as the chart
 * scrolls. `height` is how tall a request is drawn, in ms.
 */
export function columns(
  events: readonly RequestEvent[],
  sliceMs: number,
  height: (e: RequestEvent) => number,
): Column[] {
  const slices = new Map<number, Column>();
  for (const e of events) {
    const slice = Math.floor(e.started_at_ms / sliceMs);
    let c = slices.get(slice);
    if (!c) {
      c = { atMs: (slice + 0.5) * sliceMs, passed: 0, broken: 0, passedMs: 0, brokenMs: 0 };
      slices.set(slice, c);
    }
    if (isBroken(e)) {
      c.broken += 1;
      c.brokenMs = Math.max(c.brokenMs, height(e));
    } else {
      c.passed += 1;
      c.passedMs = Math.max(c.passedMs, height(e));
    }
  }
  return [...slices.values()];
}
