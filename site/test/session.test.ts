import { describe, expect, test } from "bun:test";

import stored from "../src/data/session.json";
import {
  blockAt,
  describeSession,
  formatMs,
  statsAt,
  stickHeight,
  summarize,
} from "../src/replay.ts";
import { type RecordedEvent, type StoredSession, decode, encode, outcome } from "../src/session.ts";

const event = (over: Partial<RecordedEvent>): RecordedEvent => ({
  t: 0,
  ms: 1,
  status: 200,
  reset: false,
  cut: false,
  cancelled: false,
  tag: "",
  ...over,
});

describe("session", () => {
  test("rows round-trip through encode and decode", () => {
    const events = [
      event({ t: 5, ms: 0.3 }),
      event({ t: 9, reset: true, status: null, tag: "offline" }),
      event({ t: 12, cut: true, tag: "cut after 512 B" }),
      event({ t: 15, status: null, cancelled: true, tag: "throttled 3G" }),
    ];
    const session = decode({
      recordedAt: "",
      scenario: null,
      app: "",
      lengthMs: 100,
      blocks: [],
      totals: { requests: 2, failed: 1, connections_reset: 1 },
      rows: events.map(encode),
    });
    expect(session.events).toEqual(events);
  });

  test("outcomes follow what the app got", () => {
    expect(outcome(event({}))).toBe("ok");
    expect(outcome(event({ tag: "+600ms" }))).toBe("slowed");
    expect(outcome(event({ tag: "throttled 3G" }))).toBe("slowed");
    expect(outcome(event({ status: 503, tag: "503" }))).toBe("broken");
    expect(outcome(event({ status: 429 }))).toBe("broken");
    expect(outcome(event({ status: 404, tag: "404" }))).toBe("broken");
    expect(outcome(event({ status: 404 }))).toBe("ok");
    expect(outcome(event({ status: null }))).toBe("broken");
    expect(outcome(event({ reset: true }))).toBe("broken");
    expect(outcome(event({ cut: true }))).toBe("broken");
    expect(outcome(event({ status: null, cancelled: true }))).toBe("ok");
    expect(outcome(event({ status: null, cancelled: true, tag: "throttled 3G" }))).toBe("slowed");
  });

  test("the recorded session is a subway tunnel with traffic in every phase", () => {
    const session = decode(stored as unknown as StoredSession);
    expect(session.scenario).toBe("preset:subway-tunnel");
    expect(session.blocks.map((b) => b.name)).toEqual(["tunnel", "3G"]);
    const times = session.events.map((e) => e.t);
    expect(times).toEqual([...times].sort((a, b) => a - b));
    for (const at of [10_000, 35_000, 50_000]) {
      expect(statsAt(session.events, at, 3000).count).toBeGreaterThan(10);
    }
    const tunnel = session.events.filter((e) => e.t > 31_000 && e.t < 39_000);
    expect(tunnel.every((e) => e.reset)).toBe(true);
  });
});

describe("replay", () => {
  const events = [
    event({ t: 100, ms: 2 }),
    event({ t: 200, ms: 4 }),
    event({ t: 300, reset: true, status: null }),
    event({ t: 400, ms: 100, status: 500, tag: "500" }),
  ];

  test("stats cover only the window before the moment", () => {
    const stats = statsAt(events, 400, 250);
    expect(stats.count).toBe(3);
    expect(stats.broken).toBeCloseTo(2 / 3);
    expect(stats.p95).toBe(100);
    expect(statsAt(events, 50, 250)).toMatchObject({ count: 0, broken: 0, p95: null });
  });

  test("summaries count requests, not reset connections, in the rate and the percentile", () => {
    expect(summarize(events, 1000)).toMatchObject({ count: 4, rate: 3, p95: 100 });
  });

  test("stick heights are a log scale from 0.1 ms to 10 s", () => {
    expect(stickHeight(0.01, 100)).toBe(2);
    expect(stickHeight(1, 100)).toBeCloseTo(20);
    expect(stickHeight(10_000, 100)).toBe(100);
    expect(stickHeight(1e9, 100)).toBe(100);
  });

  test("blocks and durations read the way people say them", () => {
    const session = decode(stored as unknown as StoredSession);
    expect(blockAt(session, 1000)).toBeNull();
    expect(blockAt(session, 35_000)?.name).toBe("tunnel");
    expect(formatMs(null)).toBe("-");
    expect(formatMs(0.3)).toBe("<1 ms");
    expect(formatMs(102.4)).toBe("102 ms");
    expect(formatMs(2184)).toBe("2.2 s");
    expect(describeSession(session)).toMatch(
      /^[\d,]+ requests and [\d,]+ reset connections over 60 seconds/,
    );
  });
});
