import { describe, expect, test } from "bun:test";
import type { RequestEvent } from "../bindings/RequestEvent";
import {
  chaosLabel,
  describeRule,
  formatMs,
  formatPercent,
  isBroken,
  isFaulty,
  replacedStatus,
} from "./events";
import { computeReadouts, percentile, sampleOf } from "./metrics";

function event(over: Partial<RequestEvent> = {}): RequestEvent {
  return {
    id: 1,
    seq: 1,
    started_at_ms: 100_000,
    method: "GET",
    version: "HTTP/1.1",
    path: "/api/feed?x=1",
    connection: null,
    upstream: "api",
    upstream_status: 200,
    status: 200,
    upstream_ms: 10,
    injected_ms: 0,
    total_ms: 10,
    applied: [],
    error: null,
    upgrade: false,
    body: null,
    captured: false,
    mutation: null,
    ...over,
  };
}

const slow = {
  rule_id: "slow",
  module: "latency" as const,
  tag: "+1200ms",
  path: "/api/feed",
  method: "GET",
  probability: 30,
};

describe("percentile", () => {
  test("nearest rank", () => {
    const xs = Array.from({ length: 100 }, (_, i) => i + 1);
    expect(percentile(xs, 95)).toBe(95);
    expect(percentile([5], 95)).toBe(5);
    expect(percentile([], 95)).toBe(0);
  });
});

describe("computeReadouts", () => {
  test("uses a 10 s window for rate, hits and p95 and 60 s for 5xx", () => {
    const now = 200_000;
    const events = [
      event({ started_at_ms: now - 1_000, total_ms: 50 }),
      event({ started_at_ms: now - 2_000, total_ms: 1250, applied: [slow] }),
      event({ started_at_ms: now - 30_000, status: 500, upstream_status: 200 }),
      event({ started_at_ms: now - 70_000, status: 503 }),
      // Started 12 s ago but finished just now: it counts.
      event({ started_at_ms: now - 12_000, total_ms: 11_900, applied: [slow] }),
      // Clock skew: reported as finishing in the future, counts as now.
      event({ started_at_ms: now + 5_000 }),
    ];
    const r = computeReadouts(events.map(sampleOf), now);
    expect(r.rps).toBeCloseTo(0.4);
    expect(r.hitPct).toBe(50);
    expect(r.p95).toBe(11_900);
    expect(r.serverErrors).toBe(1);
  });

  test("is all zero without traffic", () => {
    expect(computeReadouts([], 0)).toEqual({ rps: 0, hitPct: 0, p95: 0, serverErrors: 0 });
  });
});

describe("labels", () => {
  test("broken requests always carry text", () => {
    expect(chaosLabel(event({ applied: [slow] }))).toBe("+1200ms");
    const err = { ...slow, module: "error" as const, tag: "500", rule_id: "e" };
    expect(chaosLabel(event({ applied: [slow, err] }))).toBe("+1200ms · 500 injected");
    expect(chaosLabel(event())).toBe("passed");
    expect(chaosLabel(event({ status: null }))).toBe("client left");
    expect(chaosLabel(event({ upstream_status: null, status: 502 }))).toBe("upstream down");
    const cut = { state: "failed" as const, bytes: 10, ms: 1, error: "eof" };
    expect(chaosLabel(event({ body: cut }))).toBe("body cut off");
    const mutate = { ...slow, module: "mutate" as const, tag: "mutated 3" };
    expect(chaosLabel(event({ applied: [slow, mutate] }))).toBe("+1200ms · mutated 3");
    const drop = { ...slow, module: "drop" as const, tag: "cut mid-body" };
    expect(chaosLabel(event({ applied: [drop], body: cut }))).toBe("cut mid-body");
    expect(isFaulty(event({ body: cut }))).toBe(true);
    expect(isBroken(event({ body: cut }))).toBe(false);
    expect(isFaulty(event({ body: { ...cut, state: "abandoned" } }))).toBe(false);
    expect(chaosLabel(event({ applied: [slow], body: cut }))).toBe("+1200ms · body cut off");
    expect(chaosLabel(event({ body: { ...cut, state: "abandoned" } }))).toBe("client left");
    expect(chaosLabel(event({ body: { ...cut, state: "complete", error: null } }))).toBe("passed");
  });

  test("replaced status only when it differs", () => {
    expect(replacedStatus(event({ status: 500 }))).toBe(200);
    expect(replacedStatus(event())).toBeNull();
    expect(replacedStatus(event({ status: null }))).toBeNull();
  });

  test("rule description", () => {
    expect(describeRule(slow)).toBe("latency on GET /api/feed, fires 30% of the time");
    expect(describeRule({ ...slow, method: null, path: "**", probability: 100 })).toBe(
      "latency on every request, fires every time",
    );
  });

  test("formatting", () => {
    expect(formatMs(0.4)).toBe("<1 ms");
    expect(formatMs(0)).toBe("0 ms");
    expect(formatMs(1234.4)).toBe("1234 ms");
    expect(formatMs(12_345)).toBe("12.3 s");
    expect(formatMs(9_999.6)).toBe("10.0 s");
    expect(formatMs(Number.NaN)).toBe("n/a");
    expect(formatPercent(0.04)).toBe("<0.1%");
    expect(formatPercent(99.96)).toBe(">99.9%");
    expect(formatPercent(33.333)).toBe("33.3%");
    expect(formatPercent(12)).toBe("12%");
  });
});
