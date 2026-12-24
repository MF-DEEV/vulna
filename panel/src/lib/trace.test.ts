import { describe, expect, test } from "bun:test";
import { scenarioKey } from "./timeline";
import { defaultRule } from "./rules";
import { testApplied, testEvent } from "./testing";
import {
  addFires,
  BURST_MS,
  countFires,
  forgetRequests,
  MAX_TRACE,
  pushItem,
  ruleChanges,
  type TraceItem,
} from "./trace";

const fire = (seq: number, at: number, rule = "orders-500", module = "error" as const) =>
  testEvent({
    seq,
    id: seq,
    started_at_ms: at,
    total_ms: 0,
    path: "/api/orders?x=1",
    applied: [testApplied({ rule_id: rule, module, tag: "500" })],
  });

describe("addFires", () => {
  test("one item per rule per burst, counting the fires and keeping the newest request", () => {
    let items: readonly TraceItem[] = [];
    items = addFires(items, [fire(1, 1000), fire(2, 1500)]);
    items = addFires(items, [fire(3, 2000)]);
    expect(items).toHaveLength(1);
    expect(items[0]).toMatchObject({
      kind: "fire",
      rule: "orders-500",
      count: 3,
      seq: 3,
      at: 1000,
      text: "orders-500: 500 injected",
      detail: "GET /api/orders",
      fail: true,
    });
  });

  test("a fire after the burst window starts a new item, newest first", () => {
    let items = addFires([], [fire(1, 1000)]);
    items = addFires(items, [fire(2, 1000 + BURST_MS + 1)]);
    expect(items.map((i) => i.seq)).toEqual([2, 1]);
  });

  test("modules that don't break the request are not failures", () => {
    const slow = testEvent({
      applied: [testApplied({ rule_id: "slow", module: "latency", tag: "+300ms" })],
    });
    expect(addFires([], [slow])[0]?.fail).toBe(false);
  });

  test("an older fire doesn't join a burst that started later", () => {
    const items = addFires([], [fire(2, 10_000)]);
    expect(addFires(items, [fire(1, 1_000)])).toHaveLength(2);
  });

  test("a long batch keeps at most MAX_TRACE items", () => {
    const events = Array.from({ length: 500 }, (_, i) => fire(i + 1, i * 10_000, `r${String(i)}`));
    const items = addFires([], events);
    expect(items).toHaveLength(MAX_TRACE);
    expect(items[0]?.rule).toBe("r499");
  });

  test("items from before a restart forget their request and take no more fires", () => {
    const before = forgetRequests(addFires([], [fire(900, 1000)]));
    expect(before[0]?.seq).toBeUndefined();
    const after = addFires(before, [fire(1, 1500)]);
    expect(after.map((i) => i.seq)).toEqual([1, undefined]);
  });

  test("events nothing fired on add nothing", () => {
    expect(addFires([], [testEvent()])).toEqual([]);
  });
});

describe("pushItem", () => {
  test("adds in front and keeps at most MAX_TRACE", () => {
    let items: readonly TraceItem[] = [];
    for (let i = 0; i < MAX_TRACE + 5; i++) {
      items = pushItem(items, { at: i, kind: "arm", text: String(i), detail: "", fail: false });
    }
    expect(items).toHaveLength(MAX_TRACE);
    expect(items[0]?.text).toBe(String(MAX_TRACE + 4));
    expect(new Set(items.map((i) => i.id)).size).toBe(MAX_TRACE);
  });
});

describe("ruleChanges", () => {
  const on = { ...defaultRule("latency", "slow"), enabled: true };
  const off = { ...on, enabled: false };
  test("names rules turned on or off, added and removed", () => {
    const other = defaultRule("error", "boom");
    expect(ruleChanges([off], [on, other], 5).map((c) => c.text)).toEqual([
      "slow turned on",
      "boom added, off",
    ]);
    expect(ruleChanges([on, other], [off], 5).map((c) => c.text)).toEqual([
      "slow turned off",
      "boom removed",
    ]);
    expect(ruleChanges([on], [on], 5)).toEqual([]);
  });
});

describe("countFires", () => {
  const at = (start: number, total: number, applied = [testApplied()]) =>
    testEvent({ started_at_ms: start, total_ms: total, applied });

  test("counts each rule among the requests that finished after the cutoff", () => {
    const counts = countFires(
      [
        at(1_000, 10, [testApplied({ rule_id: "old" })]),
        at(50_000, 10, [testApplied({ rule_id: "a" }), testApplied({ rule_id: "b" })]),
        at(51_000, 10, [testApplied({ rule_id: "a" })]),
      ],
      40_000,
    );
    expect(counts.get("a")).toBe(2);
    expect(counts.get("b")).toBe(1);
    expect(counts.has("old")).toBe(false);
  });

  test("a slow request that started before the cutoff counts if it finished after it", () => {
    const counts = countFires([at(35_000, 8_000), at(50_000, 10, [])], 40_000);
    expect(counts.get("r")).toBe(1);
  });

  test("a scenario block's fires also count for its scenario and track", () => {
    const fromBlock = testApplied({
      rule_id: "ride/0",
      scenario: { scenario: "ride", block: 0, track: "network" },
    });
    const counts = countFires([at(50_000, 10, [fromBlock]), at(50_100, 10, [fromBlock])], 40_000);
    expect(counts.get("ride/0")).toBe(2);
    expect(counts.get(scenarioKey("ride", "network"))).toBe(2);
    expect(counts.has(scenarioKey("ride", "api"))).toBe(false);
  });

  test("fires from before a rename count under the scenario's new id", () => {
    const from = (scenario: string) =>
      testApplied({ scenario: { scenario, block: 0, track: "network" } });
    const events = [at(50_000, 10, [from("ride")]), at(50_100, 10, [from("commute")])];
    const counts = countFires(events, 40_000, new Map([["ride", "commute"]]));
    expect(counts.get(scenarioKey("commute", "network"))).toBe(2);
    expect(counts.has(scenarioKey("ride", "network"))).toBe(false);
  });

  test("no events, no counts", () => {
    expect(countFires([], 0).size).toBe(0);
  });
});
