import type { RequestEvent } from "../bindings/RequestEvent";

/** A gap of events the panel missed while it was disconnected. */
export interface Gap {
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
export class EventBuffer {
  private events: RequestEvent[] = [];
  private lastSeq = 0;

  constructor(private readonly capacity: number) {}

  get all(): readonly RequestEvent[] {
    return this.events;
  }

  push(incoming: readonly RequestEvent[]): void {
    for (const e of incoming) {
      if (e.seq <= this.lastSeq) continue;
      this.events.push(e);
      this.lastSeq = e.seq;
    }
    if (this.events.length > this.capacity) {
      this.events = this.events.slice(this.events.length - this.capacity);
    }
  }

  /** Applies a `hello` snapshot. Returns the gap to backfill, if there is one. */
  hello(snapshot: readonly RequestEvent[]): Gap | null {
    const newest = snapshot.at(-1)?.seq ?? 0;
    if (newest < this.lastSeq) {
      this.events = [];
      this.lastSeq = 0;
    }
    const previous = this.lastSeq;
    const first = snapshot[0]?.seq;
    this.push(snapshot);
    return previous > 0 && first !== undefined && first > previous + 1
      ? { after: previous, before: first }
      : null;
  }

  /** Inserts backfilled events for `gap` in order. */
  fill(gap: Gap, missed: readonly RequestEvent[]): void {
    const inside = missed.filter((e) => e.seq > gap.after && e.seq < gap.before);
    if (inside.length === 0) return;
    const head = this.events.filter((e) => e.seq <= gap.after);
    const tail = this.events.filter((e) => e.seq >= gap.before);
    this.events = [...head, ...inside, ...tail].slice(-this.capacity);
  }
}
