import { describe, expect, test } from "bun:test";
import type { RuleConfig } from "../bindings/RuleConfig";
import { clamp, defaultRule, MUTATIONS, nextId, patchLabel, snap, toggleMutation } from "./rules";

const rule = (id: string): RuleConfig => defaultRule("latency", id);

describe("rules", () => {
  test("next id skips taken ones", () => {
    expect(nextId("latency", [])).toBe("LAT-01");
    expect(nextId("latency", [rule("LAT-01"), rule("LAT-03")])).toBe("LAT-02");
    expect(nextId("error", [rule("LAT-01")])).toBe("ERR-01");
  });

  test("defaults are valid and start switched off", () => {
    expect(defaultRule("error", "ERR-01")).toEqual({
      id: "ERR-01",
      enabled: false,
      path: "**",
      probability: 10,
      module: "error",
      status: 500,
    });
    expect(defaultRule("latency", "LAT-01")).toMatchObject({ delay_ms: 500, jitter_ms: 100 });
  });

  test("patch label", () => {
    expect(patchLabel(rule("a"))).toBe("every request");
    expect(patchLabel({ ...rule("a"), method: "GET", path: "/api/feed" })).toBe("GET /api/feed");
  });

  test("clamp and snap", () => {
    expect(clamp(12, 0, 10)).toBe(10);
    expect(clamp(-1, 0, 10)).toBe(0);
    expect(snap(1234, 0, 50)).toBe(1250);
    expect(snap(7, 0, 5)).toBe(5);
  });

  test("a new Mutate module starts off with every mutation", () => {
    expect(nextId("mutate", [])).toBe("MUT-01");
    const r = defaultRule("mutate", "MUT-01");
    expect(r.enabled).toBe(false);
    if (r.module !== "mutate") throw new Error("expected mutate");
    expect(r.mutations).toEqual(MUTATIONS.map((m) => m.kind));
    expect(r.rate).toBe(10);
  });

  test("toggling mutations keeps the order and at least one", () => {
    expect(toggleMutation(["null", "odd_chars"], "empty_array")).toEqual([
      "null",
      "empty_array",
      "odd_chars",
    ]);
    expect(toggleMutation(["null", "odd_chars"], "null")).toEqual(["odd_chars"]);
    expect(toggleMutation(["odd_chars"], "odd_chars")).toEqual(["odd_chars"]);
  });

  test("new Drop and Timeout modules start off", () => {
    expect(nextId("drop", [])).toBe("DRP-01");
    expect(nextId("timeout", [])).toBe("TMO-01");
    const drop = defaultRule("drop", "DRP-01");
    const timeout = defaultRule("timeout", "TMO-01");
    expect(drop.enabled || timeout.enabled).toBe(false);
    if (drop.module !== "drop" || timeout.module !== "timeout") throw new Error("kinds");
    expect(drop.mode).toBe("mid_body");
    expect(timeout.after_ms).toBe(5000);
    expect(timeout.status).toBe(504);
  });
});
