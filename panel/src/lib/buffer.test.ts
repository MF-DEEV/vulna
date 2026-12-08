import { describe, expect, test } from "bun:test";
import type { RequestEvent } from "../bindings/RequestEvent";
import { EventBuffer } from "./buffer";

const ev = (seq: number): RequestEvent => ({
  id: seq,
  seq,
  started_at_ms: seq,
  method: "GET",
  path: "/",
  upstream: "api",
  upstream_status: 200,
  status: 200,
  upstream_ms: 1,
  injected_ms: 0,
  total_ms: 1,
  applied: [],
  error: null,
  upgrade: false,
});
const seqs = (b: EventBuffer) => b.all.map((e) => e.seq);

describe("EventBuffer", () => {
  test("drops duplicates from the hello/stream overlap", () => {
    const b = new EventBuffer(10);
    expect(b.hello([ev(1), ev(2), ev(3)])).toBeNull();
    b.push([ev(3), ev(4)]);
    expect(seqs(b)).toEqual([1, 2, 3, 4]);
  });

  test("keeps only the newest events", () => {
    const b = new EventBuffer(3);
    b.push([1, 2, 3, 4, 5].map(ev));
    expect(seqs(b)).toEqual([3, 4, 5]);
  });

  test("reports and fills a gap after a reconnect", () => {
    const b = new EventBuffer(100);
    b.hello([ev(1), ev(2)]);
    const gap = b.hello([ev(6), ev(7)]);
    expect(gap).toEqual({ after: 2, before: 6 });
    if (!gap) throw new Error("expected a gap");
    b.fill(gap, [ev(3), ev(4), ev(5), ev(6), ev(7)]);
    expect(seqs(b)).toEqual([1, 2, 3, 4, 5, 6, 7]);
  });

  test("starts over when the server restarted", () => {
    const b = new EventBuffer(100);
    b.hello([ev(40), ev(41)]);
    expect(b.hello([ev(1), ev(2)])).toBeNull();
    expect(seqs(b)).toEqual([1, 2]);
    b.push([ev(3)]);
    expect(seqs(b)).toEqual([1, 2, 3]);
  });

  test("an empty hello after traffic means a fresh server", () => {
    const b = new EventBuffer(100);
    b.push([ev(5)]);
    b.hello([]);
    b.push([ev(1)]);
    expect(seqs(b)).toEqual([1]);
  });
});
