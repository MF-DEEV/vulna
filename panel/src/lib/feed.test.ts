import { describe, expect, test } from "bun:test";
import { EventFeed, firstAfter, type FeedBatch } from "./feed";
import { testEvent } from "./testing";

const ev = (seq: number) => testEvent({ seq, id: seq });
const seqs = (batches: FeedBatch[]) => batches.map((b) => [b.initial, b.events.map((e) => e.seq)]);

function watch(feed: EventFeed): FeedBatch[] {
  const batches: FeedBatch[] = [];
  feed.subscribe((b) => batches.push(b));
  return batches;
}

describe("EventFeed", () => {
  test("hands each event over once: what the hello brought as history, the rest as live", () => {
    const feed = new EventFeed();
    const batches = watch(feed);
    const history = { run: 7, upTo: 2 };
    feed.update([ev(1), ev(2)], history);
    feed.update([ev(1), ev(2)], history);
    feed.update([ev(1), ev(2), ev(3), ev(4)], history);
    expect(seqs(batches)).toEqual([
      [true, [1, 2]],
      [false, [3, 4]],
    ]);
  });

  test("after an empty hello the first event is live", () => {
    const feed = new EventFeed();
    const batches = watch(feed);
    feed.update([], { run: 7, upTo: 0 });
    feed.update([ev(1)], { run: 7, upTo: 0 });
    expect(seqs(batches)).toEqual([[false, [1]]]);
  });

  test("one update can carry history and live events", () => {
    const feed = new EventFeed();
    const batches = watch(feed);
    feed.update([ev(1), ev(2), ev(3)], { run: 7, upTo: 2 });
    expect(seqs(batches)).toEqual([
      [true, [1, 2]],
      [false, [3]],
    ]);
  });

  test("a reconnect replays the gap as history", () => {
    const feed = new EventFeed();
    const batches = watch(feed);
    feed.update([ev(1)], { run: 7, upTo: 0 });
    // The hello after the reconnect brought 2..5, which happened while away.
    feed.update([ev(1), ev(2), ev(3), ev(4), ev(5), ev(6)], { run: 7, upTo: 5 });
    expect(seqs(batches)).toEqual([
      [false, [1]],
      [true, [2, 3, 4, 5]],
      [false, [6]],
    ]);
  });

  test("a new run starts over, even when its seq numbers pass the old ones", () => {
    const feed = new EventFeed();
    const batches = watch(feed);
    feed.update([ev(10), ev(11)], { run: 1, upTo: 11 });
    feed.update([ev(1), ev(2), ev(3), ev(12)], { run: 2, upTo: 12 });
    expect(seqs(batches)).toEqual([
      [true, [10, 11]],
      [true, [1, 2, 3, 12]],
    ]);
  });

  test("unsubscribing stops the batches", () => {
    const feed = new EventFeed();
    const seen: number[] = [];
    const off = feed.subscribe((b) => seen.push(b.events.length));
    feed.update([ev(1)], { run: 1, upTo: 0 });
    off();
    feed.update([ev(1), ev(2)], { run: 1, upTo: 0 });
    expect(seen).toEqual([1]);
  });
});

describe("firstAfter", () => {
  test("finds the first event past a seq", () => {
    const all = [ev(2), ev(4), ev(6)];
    expect(firstAfter(all, 0)).toBe(0);
    expect(firstAfter(all, 4)).toBe(2);
    expect(firstAfter(all, 5)).toBe(2);
    expect(firstAfter(all, 6)).toBe(3);
    expect(firstAfter([], 1)).toBe(0);
  });
});
