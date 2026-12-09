import { describe, expect, test } from "bun:test";
import type { Playback } from "../bindings/Playback";
import type { RuleConfig } from "../bindings/RuleConfig";
import type { ScenarioConfig } from "../bindings/ScenarioConfig";
import { describeRunning } from "./running";
import { defaultRule } from "./rules";

const rule = (id: string, enabled: boolean): RuleConfig => ({
  ...defaultRule("error", id),
  enabled,
});
const ride: ScenarioConfig = {
  id: "ride",
  name: "Morning commute",
  loop: false,
  block: [
    {
      name: "tunnel",
      track: "network",
      start_ms: 0,
      duration_ms: 5000,
      path: "**",
      probability: 100,
      module: "offline",
    },
    { track: "api", start_ms: 0, duration_ms: 5000, rules: ["orders-500"] },
  ],
};
const playing: Playback = {
  state: "playing",
  scenario: "ride",
  position_ms: 0,
  length_ms: 8000,
  loop: false,
  iteration: 0,
  active: [0, 1],
  at_ms: 0,
};

describe("running readout", () => {
  test("names the scenario, where it is and what is on", () => {
    const r = describeRunning({
      armed: true,
      rules: [rule("orders-500", true), rule("other", true)],
      playback: playing,
      position: 2750,
      scenario: ride,
    });
    expect(r.headline).toBe("Morning commute");
    // orders-500 runs as the block's, so only `other` counts as the Rack's.
    expect(r.detail).toBe(
      "0:02 of 0:08, playing: tunnel, Rack: orders-500, plus 1 module from the rack",
    );
  });

  test("falls back to the Rack, SAFE and unknown scenarios", () => {
    const rules = [rule("a", true), rule("b", false)];
    expect(
      describeRunning({ armed: true, rules, playback: null, position: 0, scenario: undefined }),
    ).toEqual({
      headline: "Manual, 1 module",
      detail: "Rules from the rack, no scenario loaded",
    });
    expect(
      describeRunning({ armed: false, rules, playback: null, position: 0, scenario: undefined })
        .headline,
    ).toBe("Nothing");
    const paused = { ...playing, state: "paused" as const };
    expect(
      describeRunning({ armed: false, rules, playback: paused, position: 4000, scenario: ride })
        .detail,
    ).toBe("SAFE: Morning commute paused at 0:04. Arm and resume it in Scenarios.");
    expect(
      describeRunning({
        armed: true,
        rules: [],
        playback: playing,
        position: 0,
        scenario: undefined,
      }).headline,
    ).toBe("ride");
  });
});
