import type { BodyOutcome } from "../bindings/BodyOutcome";
import type { AppliedModule } from "../bindings/AppliedModule";
import type { RequestEvent } from "../bindings/RequestEvent";
import { isConnectionEvent } from "./events";
import { SAMPLE_RETENTION_MS, sampleOf, type Sample } from "./metrics";

/** A gap of events the panel missed while it was disconnected. */
export interface Gap {
  /** The buffer generation the gap belongs to; a reset invalidates it. */
  generation: number;
  /** Fetch events with a `seq` above this. */
  after: number;
  /** Keep only fetched events with a `seq` below this. */
  before: number;
}

/**
 * The browser-side copy of the server's event log, kept in `seq` order. `seq`
 * only grows on one server run, which makes deduplication and gap detection
 * cheap; a `hello` whose events are older than what we hold means the server
 * restarted.
 */
/** How a body ended, with the request's final list of fired rules. */
interface BodyEnd {
  body: BodyOutcome;
  applied: AppliedModule[];
}

export class EventBuffer {
  private events: RequestEvent[] = [];
  /** Gaps waiting for a backfill. */
  private gaps: Gap[] = [];
  /** Body updates for events inside a gap, applied when the backfill lands. */
  private early = new Map<number, BodyEnd>();
  private recent: Sample[] = [];
  private lastSeq = 0;
  private runId: number | null = null;
  private generation = 0;

  constructor(private readonly capacity: number) {}

  /** Up to `capacity` events, oldest first. */
  get all(): readonly RequestEvent[] {
    return this.events.length > this.capacity
      ? this.events.slice(this.events.length - this.capacity)
      : this.events;
  }

  /**
   * Readout samples for the last minute. At high rates this covers more time
   * than the event buffer does.
   */
  get samples(): readonly Sample[] {
    return this.recent;
  }

  push(incoming: readonly RequestEvent[]): void {
    let newestEnd = 0;
    for (const e of incoming) {
      if (e.seq <= this.lastSeq) {
        // A snapshot may carry a body that ended after we got the event.
        if (e.body && e.body.state !== "streaming") this.body(e.seq, e.body, e.applied);
        continue;
      }
      this.events.push(this.withEarlyBody(e));
      this.lastSeq = e.seq;
      // The readouts count requests; a reset connection is not one.
      if (isConnectionEvent(e)) continue;
      const sample = sampleOf(e);
      this.recent.push(sample);
      newestEnd = Math.max(newestEnd, sample.end);
    }
    // Trim in batches so a busy stream doesn't copy the buffer for every event.
    if (this.events.length > this.capacity * 1.25) {
      this.events = this.events.slice(this.events.length - this.capacity);
    }
    const cutoff = newestEnd - SAMPLE_RETENTION_MS;
    const stale = this.recent.findIndex((s) => s.end >= cutoff);
    if (stale > 1024 || (stale === -1 && this.recent.length > 1024)) {
      this.recent = stale === -1 ? [] : this.recent.slice(stale);
    }
  }

  /**
   * Applies a `hello` snapshot from server run `runId`. Returns the gap to
   * backfill, if there is one.
   */
  hello(runId: number, snapshot: readonly RequestEvent[]): Gap | null {
    const newest = snapshot.at(-1)?.seq ?? 0;
    const restarted = this.runId !== null && this.runId !== runId;
    this.runId = runId;
    if (restarted || newest < this.lastSeq) {
      this.events = [];
      this.recent = [];
      this.early.clear();
      this.gaps = [];
      this.lastSeq = 0;
      this.generation += 1;
    }
    const previous = this.lastSeq;
    const first = snapshot[0]?.seq;
    this.push(snapshot);
    if (previous > 0 && first !== undefined && first > previous + 1) {
      const gap = { generation: this.generation, after: previous, before: first };
      this.gaps.push(gap);
      return gap;
    }
    return null;
  }

  /**
   * Records how the response body of event `seq` ended. The event is replaced,
   * not changed in place, so views keyed by identity pick it up.
   */
  body(seq: number, body: BodyOutcome, applied: AppliedModule[]): void {
    const index = indexOfSeq(this.events, seq);
    const event = this.events[index];
    if (index === -1 || !event) {
      if (this.gaps.some((g) => seq > g.after && seq < g.before))
        this.early.set(seq, { body, applied });
      return;
    }
    if (
      event.body?.state === body.state &&
      event.body.bytes === body.bytes &&
      event.applied.length === applied.length
    )
      return;
    this.events[index] = { ...event, body, applied };
  }

  private withEarlyBody(e: RequestEvent): RequestEvent {
    const end = this.early.get(e.seq);
    if (!end) return e;
    this.early.delete(e.seq);
    return e.body?.state === "streaming" ? { ...e, ...end } : e;
  }

  /** Inserts backfilled events for `gap` in order. */
  fill(gap: Gap, missed: readonly RequestEvent[]): void {
    if (gap.generation !== this.generation) return;
    this.gaps = this.gaps.filter((g) => g !== gap);
    const inside = missed
      .filter((e) => e.seq > gap.after && e.seq < gap.before)
      .map((e) => this.withEarlyBody(e));
    for (const seq of this.early.keys()) {
      if (seq > gap.after && seq < gap.before) this.early.delete(seq);
    }
    if (inside.length === 0) return;
    this.recent.push(...inside.filter((e) => !isConnectionEvent(e)).map(sampleOf));
    const head = this.events.filter((e) => e.seq <= gap.after);
    const tail = this.events.filter((e) => e.seq >= gap.before);
    this.events = [...head, ...inside, ...tail].slice(-this.capacity);
  }
}

/** Binary search in a list sorted by `seq`; -1 when absent. */
export function indexOfSeq(events: readonly RequestEvent[], seq: number): number {
  let lo = 0;
  let hi = events.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const at = events[mid]?.seq ?? 0;
    if (at === seq) return mid;
    if (at < seq) lo = mid + 1;
    else hi = mid - 1;
  }
  return -1;
}
