import { describe, expect, test } from "bun:test";
import { outcome } from "./events";
import { testApplied, testEvent } from "./testing";

const label = (over: Parameters<typeof testEvent>[0]) => outcome(testEvent(over)).label;

describe("outcome", () => {
  test("a request nothing touched passed", () => {
    expect(outcome(testEvent())).toEqual({ tone: "idle", label: "PASSED", badStatus: false });
  });

  test("a module that only slows it", () => {
    const e = testEvent({ applied: [testApplied({ module: "latency", tag: "+800ms" })] });
    expect(outcome(e)).toEqual({ tone: "on", label: "SLOWED", badStatus: false });
  });

  test("an injected error, or any status the upstream didn't send, is broken", () => {
    expect(label({ status: 503, applied: [testApplied({ module: "error" })] })).toBe("BROKEN");
    expect(label({ status: 504, upstream_status: 200, applied: [] })).toBe("BROKEN");
    expect(outcome(testEvent({ status: 503, upstream_status: 200 })).badStatus).toBe(true);
  });

  test("no response: a module kept it, or the client left", () => {
    const dropped = testEvent({ status: null, applied: [testApplied({ module: "drop" })] });
    expect(outcome(dropped)).toEqual({ tone: "fail", label: "NO RESPONSE", badStatus: true });
    expect(outcome(testEvent({ status: null }))).toEqual({
      tone: "idle",
      label: "CLIENT LEFT",
      badStatus: false,
    });
  });

  test("a connection reset as a whole", () => {
    expect(label({ connection: "open", status: null })).toBe("RESET");
  });

  test("a changed body: mutated, unless the Mutate module left it alone", () => {
    const mutation = { changes: [], total: 3, skipped: null };
    expect(label({ mutation })).toBe("MUTATED");
    expect(outcome(testEvent({ mutation })).badStatus).toBe(false);
    expect(label({ mutation: { changes: [], total: 0, skipped: "not JSON" } })).toBe("PASSED");
  });

  test("a body cut short by the network", () => {
    const body = { state: "failed" as const, bytes: 10, ms: 5, error: null };
    expect(outcome(testEvent({ body }))).toEqual({
      tone: "fail",
      label: "CUT SHORT",
      badStatus: false,
    });
  });

  test("Vulna's own 502 when the upstream can't be reached", () => {
    expect(outcome(testEvent({ status: 502, upstream_status: null, error: "refused" }))).toEqual({
      tone: "fail",
      label: "UPSTREAM DOWN",
      badStatus: true,
    });
  });
});
