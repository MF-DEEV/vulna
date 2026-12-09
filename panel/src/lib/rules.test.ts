import { describe, expect, test } from "bun:test";
import type { RuleConfig } from "../bindings/RuleConfig";
import {
  clamp,
  defaultRule,
  describeNetwork,
  describeThrottleTag,
  formatKbps,
  MUTATIONS,
  nextId,
  patchLabel,
  ruleEffect,
  snap,
  takesNetworkDown,
  toggleMutation,
  withNetworkNumber,
  withProfile,
} from "./rules";
import { throughputLabel } from "./events";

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

  test("new Bandwidth and Offline modules start off", () => {
    expect(nextId("bandwidth", [])).toBe("NET-01");
    expect(nextId("offline", [])).toBe("OFF-01");
    const net = defaultRule("bandwidth", "NET-01");
    const off = defaultRule("offline", "OFF-01");
    expect(net.enabled || off.enabled).toBe(false);
    if (net.module !== "bandwidth") throw new Error("kind");
    expect(net.profile).toBe("3g");
    expect(describeNetwork(net)).toBe("780 kbps down, 330 kbps up, +100 ms");
  });

  test("switching profiles keeps custom numbers only for custom", () => {
    const net = defaultRule("bandwidth", "NET-01");
    if (net.module !== "bandwidth") throw new Error("kind");
    const custom = withProfile(net, "custom");
    if (custom.module !== "bandwidth") throw new Error("kind");
    // Custom starts from the preset it replaces.
    expect([custom.down_kbps, custom.up_kbps, custom.latency_ms]).toEqual([780, 330, 100]);
    const slower = withNetworkNumber(
      withNetworkNumber(custom, "down_kbps", 64),
      "up_kbps",
      undefined,
    );
    if (slower.module !== "bandwidth") throw new Error("kind");
    expect(describeNetwork(slower)).toBe("64 kbps down, 64 kbps up, +100 ms");
    const edge = withProfile(slower, "edge");
    expect(edge).toEqual({ ...net, profile: "edge" });
    expect(withProfile(defaultRule("latency", "LAT-01"), "edge").module).toBe("latency");
  });

  test("describes rates and throttle tags", () => {
    expect(formatKbps(240)).toBe("240 kbps");
    expect(formatKbps(50_000)).toBe("50 Mbps");
    expect(formatKbps(1500)).toBe("1.5 Mbps");
    expect(describeThrottleTag("throttled EDGE")).toBe(
      "EDGE (240 kbps down, 200 kbps up, 400 ms round trip)",
    );
    expect(describeThrottleTag("throttled 512 kbps")).toBe("a 512 kbps download rate");
    expect(describeThrottleTag("+200ms")).toBeNull();
    expect(throughputLabel(100_000, 1000)).toBe("≈ 800 kbps");
    expect(throughputLabel(1_000_000, 1000)).toBe("≈ 8.0 Mbps");
    expect(throughputLabel(10, 10)).toBeNull();
  });

  test("only a sure catch-all Offline rule takes the network down", () => {
    const off = defaultRule("offline", "OFF-01");
    // A new Offline module starts as the whole network going down, switched off.
    expect(off.probability).toBe(100);
    expect(takesNetworkDown(off)).toBe(true);
    expect(takesNetworkDown({ ...off, probability: 100 })).toBe(true);
    expect(takesNetworkDown({ ...off, probability: 50 })).toBe(false);
    expect(takesNetworkDown({ ...off, probability: 100, path: "/api/**" })).toBe(false);
    expect(takesNetworkDown({ ...off, probability: 100, method: "GET" })).toBe(false);
    expect(takesNetworkDown({ ...defaultRule("latency", "LAT-01"), probability: 100 })).toBe(false);
  });
});

describe("ruleEffect", () => {
  const base = { id: "a", enabled: true, path: "**", probability: 100 };
  const rule = (r: RuleConfig): RuleConfig => r;
  test("says what each module does in a few words", () => {
    expect(ruleEffect(rule({ ...base, module: "latency", delay_ms: 1500, jitter_ms: 500 }))).toBe(
      "+1500 ms ± 500 ms",
    );
    expect(ruleEffect(rule({ ...base, module: "latency", delay_ms: 200, jitter_ms: 0 }))).toBe(
      "+200 ms",
    );
    expect(ruleEffect(rule({ ...base, module: "error", status: 503 }))).toBe("answers 503");
    expect(ruleEffect(rule({ ...base, module: "drop", mode: "hang" }))).toBe(
      "holds the connection open",
    );
    expect(ruleEffect(rule({ ...base, module: "drop", mode: "before_headers" }))).toBe(
      "closes before the headers",
    );
    expect(ruleEffect(rule({ ...base, module: "drop", mode: "mid_body" }))).toBe(
      "cuts the body halfway",
    );
    expect(ruleEffect(rule({ ...base, module: "drop", mode: "mid_body", after_bytes: 512 }))).toBe(
      "cuts the body after 512 B",
    );
    expect(ruleEffect(rule({ ...base, module: "timeout", after_ms: 16000, status: 504 }))).toBe(
      "504 after 16 s",
    );
    expect(ruleEffect(rule({ ...base, module: "bandwidth", profile: "edge" }))).toBe(
      "throttled to EDGE",
    );
    expect(ruleEffect(rule({ ...base, module: "offline" }))).toBe("resets connections");
    expect(
      ruleEffect(rule({ ...base, module: "mutate", mutations: ["null", "wrong_type"], rate: 15 })),
    ).toBe("null, wrong type in 15% of values");
    expect(ruleEffect(rule({ ...base, module: "mutate", mutations: ["null"], rate: 12.345 }))).toBe(
      "null in 12.3% of values",
    );
    expect(ruleEffect(rule({ ...base, module: "mutate", mutations: [], rate: 5 }))).toBe(
      "any corruption in 5% of values",
    );
  });
});
