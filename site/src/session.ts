/** One request (or reset connection) from a recorded `vulna run`, timed from the start. */
export interface RecordedEvent {
  t: number;
  ms: number;
  status: number | null;
  /** A whole connection an Offline rule reset, not a request. */
  reset: boolean;
  /** The body broke off on the way. */
  cut: boolean;
  /** The app gave up on it before the answer came (a page left, say). */
  cancelled: boolean;
  /** What Vulna did, as the log tags it (`503`, `+600ms`, `throttled 3G`), or "". */
  tag: string;
}

/**
 * An event as session.json stores it: `[t, ms, status, flags, tag]`, where
 * flags has 1 for a reset connection, 2 for a body that broke off and 4 for
 * a request the app cancelled.
 */
export type Row = [number, number, number | null, number, string];

export interface Block {
  name: string;
  start: number;
  end: number;
}

export interface Totals {
  requests: number;
  failed: number;
  connections_reset: number;
}

export interface StoredSession {
  recordedAt: string;
  scenario: string | null;
  app: string;
  lengthMs: number;
  blocks: Block[];
  totals: Totals;
  rows: Row[];
}

export interface Session extends Omit<StoredSession, "rows"> {
  events: RecordedEvent[];
}

export function encode(e: RecordedEvent): Row {
  return [e.t, e.ms, e.status, (e.reset ? 1 : 0) | (e.cut ? 2 : 0) | (e.cancelled ? 4 : 0), e.tag];
}

export function decode(stored: StoredSession): Session {
  const { rows, ...rest } = stored;
  return {
    ...rest,
    events: rows.map(([t, ms, status, flags, tag]) => ({
      t,
      ms,
      status,
      reset: (flags & 1) !== 0,
      cut: (flags & 2) !== 0,
      cancelled: (flags & 4) !== 0,
      tag,
    })),
  };
}

export type Outcome = "ok" | "slowed" | "broken";

/** How the chart draws a request: untouched, slowed down, or broken. */
export function outcome(e: RecordedEvent): Outcome {
  // A request the app walked away from wasn't broken by Vulna.
  if (e.cancelled) return e.tag === "" ? "ok" : "slowed";
  if (e.reset || e.cut || e.status === null || e.status >= 500 || e.status === 429) {
    return "broken";
  }
  if (e.tag !== "") return e.status >= 400 ? "broken" : "slowed";
  return "ok";
}
