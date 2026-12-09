import { describe, expect, test } from "bun:test";
import type { ModuleKind } from "../bindings/ModuleKind";
import { testApplied, testEvent } from "../lib/testing";
import { isFailure, pulseKind, pulseSeconds } from "./pulses";

const applied = (...modules: ModuleKind[]) => modules.map((module) => testApplied({ module }));

describe("pulseKind", () => {
  test("the strongest thing a module did wins", () => {
    expect(pulseKind(testEvent())).toBe("pass");
    expect(pulseKind(testEvent({ applied: applied("latency") }))).toBe("latency");
    expect(pulseKind(testEvent({ applied: applied("latency", "bandwidth") }))).toBe("bandwidth");
    expect(pulseKind(testEvent({ applied: applied("latency", "mutate") }))).toBe("mutate");
    expect(pulseKind(testEvent({ status: 503, applied: applied("latency", "error") }))).toBe(
      "error",
    );
    expect(pulseKind(testEvent({ status: 504, applied: applied("timeout") }))).toBe("timeout");
    expect(pulseKind(testEvent({ status: null, applied: applied("drop", "error") }))).toBe("drop");
    expect(pulseKind(testEvent({ status: null, applied: applied("offline") }))).toBe("offline");
  });

  test("failures without a module still show", () => {
    expect(pulseKind(testEvent({ status: 502 }))).toBe("error");
    expect(pulseKind(testEvent({ status: null }))).toBe("drop");
    expect(pulseKind(testEvent({ body: { state: "failed", bytes: 3, ms: 1, error: null } }))).toBe(
      "drop",
    );
    expect(pulseKind(testEvent({ connection: "open", method: "-" }))).toBe("offline");
  });

  test("isFailure", () => {
    expect(isFailure("error")).toBe(true);
    expect(isFailure("drop")).toBe(true);
    expect(isFailure("mutate")).toBe(false);
    expect(isFailure("pass")).toBe(false);
  });
});

describe("pulseSeconds", () => {
  test("slower requests take longer to land, within bounds", () => {
    const fast = pulseSeconds(testEvent({ total_ms: 5 }), "pass");
    const slow = pulseSeconds(testEvent({ total_ms: 5000 }), "pass");
    expect(slow).toBeGreaterThan(fast);
    expect(slow).toBeLessThanOrEqual(2.2);
    const lag = pulseSeconds(testEvent({ injected_ms: 3000 }), "latency");
    expect(lag).toBeGreaterThan(slow);
    expect(lag).toBeLessThanOrEqual(4.5);
  });
});
