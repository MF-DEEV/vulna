import { describe, expect, test } from "bun:test";
import type { RuleConfig } from "../bindings/RuleConfig";
import { clamp, defaultRule, nextId, patchLabel, snap } from "./rules";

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
});
