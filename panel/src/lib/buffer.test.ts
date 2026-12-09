import { describe, expect, test } from "bun:test";
import type { RequestEvent } from "../bindings/RequestEvent";
import { EventBuffer, indexOfSeq } from "./buffer";

const ev = (seq: number): RequestEvent => ({
  id: seq,
  seq,
  started_at_ms: seq,
  method: "GET",
  version: "HTTP/1.1",
  path: "/",
  connection: null,
  upstream: "api",
  upstream_status: 200,
  status: 200,
  upstream_ms: 1,
  injected_ms: 0,
  total_ms: 1,
  applied: [],
  error: null,
  upgrade: false,
  body: null,
  captured: false,
  mutation: null,
});
const seqs = (b: EventBuffer) => b.all.map((e) => e.seq);

describe("EventBuffer", () => {
  test("drops duplicates from the hello/stream overlap", () => {
    const b = new EventBuffer(10);
    expect(b.hello(1, [ev(1), ev(2), ev(3)])).toBeNull();
    b.push([ev(3), ev(4)]);
    expect(seqs(b)).toEqual([1, 2, 3, 4]);
  });

  test("keeps only the newest events", () => {
    const b = new EventBuffer(3);
    b.push([1, 2, 3, 4, 5].map(ev));
    expect(seqs(b)).toEqual([3, 4, 5]);
  });

  test("readout samples outlive the event buffer for a minute", () => {
    const b = new EventBuffer(10);
    const at = (seq: number, end: number) => ({ ...ev(seq), started_at_ms: end, total_ms: 0 });
    b.push(Array.from({ length: 3000 }, (_, i) => at(i + 1, 100_000 + i * 20)));
    expect(b.all.length).toBe(10);
    expect(b.samples.length).toBe(3000);
    b.push([at(3001, 100_000 + 200_000)]);
    expect(b.samples.length).toBe(1);
  });

  test("a backfill from before a restart is ignored", () => {
    const b = new EventBuffer(100);
    b.hello(1, [ev(1)]);
    const gap = b.hello(1, [ev(5)]);
    if (!gap) throw new Error("expected a gap");
    b.hello(2, [ev(1), ev(2)]);
    b.fill(gap, [ev(2), ev(3), ev(4)]);
    expect(seqs(b)).toEqual([1, 2]);
  });

  test("reports and fills a gap after a reconnect", () => {
    const b = new EventBuffer(100);
    b.hello(1, [ev(1), ev(2)]);
    const gap = b.hello(1, [ev(6), ev(7)]);
    expect(gap).toEqual({ generation: 0, after: 2, before: 6 });
    if (!gap) throw new Error("expected a gap");
    b.fill(gap, [ev(3), ev(4), ev(5), ev(6), ev(7)]);
    expect(seqs(b)).toEqual([1, 2, 3, 4, 5, 6, 7]);
  });

  test("starts over when the server restarted", () => {
    const b = new EventBuffer(100);
    b.hello(1, [ev(40), ev(41)]);
    expect(b.hello(2, [ev(1), ev(2)])).toBeNull();
    expect(seqs(b)).toEqual([1, 2]);
    b.push([ev(3)]);
    expect(seqs(b)).toEqual([1, 2, 3]);
  });

  test("a new run starts over even when its seq already passed ours", () => {
    const b = new EventBuffer(100);
    b.hello(1, [ev(1), ev(2)]);
    expect(b.hello(2, [ev(500), ev(501)])).toBeNull();
    expect(seqs(b)).toEqual([500, 501]);
  });

  test("a body update replaces the event it belongs to", () => {
    const b = new EventBuffer(100);
    b.push([1, 2, 3].map(ev));
    const before = b.all[1];
    const body = { state: "failed" as const, bytes: 9, ms: 2, error: "eof" };
    b.body(2, body, []);
    expect(b.all[1]?.body).toEqual(body);
    expect(b.all[1]).not.toBe(before);
    expect(b.all[0]?.body).toBeNull();
    b.body(99, body, []);
    expect(seqs(b)).toEqual([1, 2, 3]);
  });

  test("a body cut off by Offline brings the rule along", () => {
    const b = new EventBuffer(100);
    b.push([1, 2].map(ev));
    const offline = {
      rule_id: "net-down",
      module: "offline" as const,
      tag: "offline",
      path: "**",
      method: null,
      probability: 100,
    };
    const body = { state: "failed" as const, bytes: 9, ms: 2, error: "reset" };
    b.body(2, body, [offline]);
    expect(b.all[1]?.applied).toEqual([offline]);
  });

  test("a snapshot updates the body of an event we already hold", () => {
    const b = new EventBuffer(100);
    const streaming = { state: "streaming" as const, bytes: 0, ms: 0, error: null };
    const failed = { state: "failed" as const, bytes: 9, ms: 2, error: "eof" };
    b.hello(1, [{ ...ev(1), body: streaming }]);
    b.hello(1, [{ ...ev(1), body: failed }, ev(2)]);
    expect(b.all[0]?.body).toEqual(failed);
    expect(seqs(b)).toEqual([1, 2]);
  });

  test("a body update for a backfilled event is not lost", () => {
    const b = new EventBuffer(100);
    const streaming = { state: "streaming" as const, bytes: 0, ms: 0, error: null };
    const failed = { state: "failed" as const, bytes: 9, ms: 2, error: "eof" };
    b.hello(1, [ev(1)]);
    const gap = b.hello(1, [ev(4)]);
    if (!gap) throw new Error("expected a gap");
    b.body(2, failed, []);
    b.fill(gap, [{ ...ev(2), body: streaming }, ev(3)]);
    expect(b.all.find((e) => e.seq === 2)?.body).toEqual(failed);
  });

  test("body updates outside a gap are not kept", () => {
    const b = new EventBuffer(100);
    b.hello(1, [ev(500)]);
    const failed = { state: "failed" as const, bytes: 9, ms: 2, error: "eof" };
    for (let seq = 1; seq < 500; seq++) b.body(seq, failed, []);
    const gap = b.hello(1, [ev(600)]);
    if (!gap) throw new Error("expected a gap");
    b.body(550, failed, []);
    b.fill(gap, [{ ...ev(550), body: { ...failed, state: "streaming", error: null } }]);
    expect(b.all.find((e) => e.seq === 550)?.body).toEqual(failed);
  });

  test("indexOfSeq finds events by seq", () => {
    const list = [2, 3, 5, 8].map(ev);
    expect(indexOfSeq(list, 5)).toBe(2);
    expect(indexOfSeq(list, 2)).toBe(0);
    expect(indexOfSeq(list, 8)).toBe(3);
    expect(indexOfSeq(list, 4)).toBe(-1);
    expect(indexOfSeq([], 1)).toBe(-1);
  });

  test("an empty hello after traffic means a fresh server", () => {
    const b = new EventBuffer(100);
    b.push([ev(5)]);
    b.hello(1, []);
    b.push([ev(1)]);
    expect(seqs(b)).toEqual([1]);
  });

  test("keeps reset connections in the log but out of the readouts", () => {
    const b = new EventBuffer(10);
    b.push([ev(1), { ...ev(2), method: "-", path: "(new connection)", connection: "new" }]);
    expect(seqs(b)).toEqual([1, 2]);
    expect(b.samples.length).toBe(1);
  });
});
