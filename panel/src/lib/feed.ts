import type { RequestEvent } from "../bindings/RequestEvent";
import type { History } from "./live";

/** A batch of events the panel had not seen yet. */
export interface FeedBatch {
  events: readonly RequestEvent[];
  /**
   * The events happened before the panel was watching: what a `hello`
   * brought on loading, after Vulna restarted, or after a reconnect.
   */
  initial: boolean;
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
    }
    const start = firstAfter(all, this.lastSeq);
    if (start >= all.length) return;
    const events = all.slice(start);
    this.lastSeq = all.at(-1)?.seq ?? this.lastSeq;
    const split = firstAfter(events, history.upTo);
    const batches: FeedBatch[] = [];
    if (split > 0) batches.push({ events: events.slice(0, split), initial: true });
    if (split < events.length) batches.push({ events: events.slice(split), initial: false });
    for (const batch of batches) for (const listener of this.listeners) listener(batch);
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
