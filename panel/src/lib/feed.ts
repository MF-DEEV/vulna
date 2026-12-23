import type { RequestEvent } from "../bindings/RequestEvent";
import { indexOfSeq } from "./buffer";
import type { History } from "./live";

/** A batch of events the panel had not seen yet. */
export interface FeedBatch {
  events: readonly RequestEvent[];
  /**
   * The events happened before the panel was watching: what a `hello`
   * brought on loading, after Vulna restarted, or after a reconnect.
   */
  initial: boolean;
  /**
   * The requests went out before, and more rules fired on them since, while
   * the body was on its way (an Offline rule cutting it, say). `applied` holds
   * only the new fires, and the request ends when its body did.
   */
  late?: boolean;
}

export type FeedListener = (batch: FeedBatch) => void;

/**
 * Hands each event to listeners once. The live buffer is in `seq` order, so new
 * events are the ones past the last `seq` handed over; those up to the
 * history boundary of the last `hello` go out as history, the rest as live
 * traffic. A new run starts over.
 */
export class EventFeed {
  private lastSeq = 0;
  private run: number | null = null;
  /** Fires handed over so far for requests whose body was still on its way. */
  private streaming = new Map<number, number>();
  private listeners = new Set<FeedListener>();

  subscribe(listener: FeedListener): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  /** Called with the whole buffer whenever it changes. */
  update(all: readonly RequestEvent[], history: History): void {
    if (history.run !== this.run) {
      // Vulna restarted and numbers its requests from 1 again.
      this.run = history.run;
      this.lastSeq = 0;
      this.streaming.clear();
    }
    this.updateStreaming(all);
    const start = firstAfter(all, this.lastSeq);
    if (start >= all.length) return;
    const events = all.slice(start);
    this.lastSeq = all.at(-1)?.seq ?? this.lastSeq;
    for (const e of events)
      if (e.body?.state === "streaming") this.streaming.set(e.seq, e.applied.length);
    const split = firstAfter(events, history.upTo);
    const batches: FeedBatch[] = [];
    if (split > 0) batches.push({ events: events.slice(0, split), initial: true });
    if (split < events.length) batches.push({ events: events.slice(split), initial: false });
    for (const batch of batches) this.send(batch);
  }

  /** Hands over what fired on requests while their bodies were on their way. */
  private updateStreaming(all: readonly RequestEvent[]): void {
    const late: RequestEvent[] = [];
    for (const [seq, known] of this.streaming) {
      const e = all[indexOfSeq(all, seq)];
      if (e?.body?.state === "streaming") continue;
      this.streaming.delete(seq);
      if (e && e.applied.length > known)
        late.push({
          ...e,
          applied: e.applied.slice(known),
          total_ms: e.total_ms + (e.body?.ms ?? 0),
        });
    }
    if (late.length > 0) this.send({ events: late, initial: false, late: true });
  }

  private send(batch: FeedBatch): void {
    for (const listener of this.listeners) listener(batch);
  }
}

/** Index of the first event with a `seq` above `seq`, by binary search. */
export function firstAfter(all: readonly RequestEvent[], seq: number): number {
  let lo = 0;
  let hi = all.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if ((all[mid]?.seq ?? 0) <= seq) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}
