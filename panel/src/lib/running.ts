import type { Playback } from "../bindings/Playback";
import type { RuleConfig } from "../bindings/RuleConfig";
import type { ScenarioConfig } from "../bindings/ScenarioConfig";
import { activeLabel, formatClock, isRulesBlock, scenarioLabel } from "./timeline";

const modules = (n: number) => `${String(n)} module${n === 1 ? "" : "s"}`;

/** The Monitor's "Running" readout: a headline and a line under it. */
export function describeRunning(input: {
  armed: boolean;
  rules: readonly RuleConfig[];
  playback: Playback | null;
  /** Where the playhead is now, in ms. */
  position: number;
  /** The loaded scenario's config, when the panel has it. */
  scenario: ScenarioConfig | undefined;
}): { headline: string; detail: string } {
  const { armed, rules, playback: p, scenario } = input;
  const loaded = p?.scenario && p.state !== "stopped" ? p : null;
  // Rack rules an active block runs roll as the block's, so they don't count twice.
  const taken = new Set(
    loaded && scenario
      ? loaded.active.flatMap((i) => {
          const b = scenario.block[i];
          return b && isRulesBlock(b) ? b.rules : [];
        })
      : [],
  );
  const rack = rules.filter((r) => r.enabled && !taken.has(r.id)).length;
  if (!loaded) {
    return armed
      ? { headline: `Manual, ${modules(rack)}`, detail: "Rules from the rack, no scenario loaded" }
      : { headline: "Nothing", detail: "SAFE: flip the ARM switch to apply the rack" };
  }
  const name = scenario ? scenarioLabel(scenario) : (loaded.scenario ?? "");
  // Whole seconds: the readout updates once a second.
  const at = formatClock(Math.floor(input.position / 1000) * 1000);
  if (!armed) {
    return {
      headline: "Nothing",
      detail: `SAFE: ${name} paused at ${at}. Arm and resume it in Scenarios.`,
    };
  }
  const on = activeLabel(scenario, loaded.active) || "no block on";
  const plus = rack > 0 ? `, plus ${modules(rack)} from the rack` : "";
  return {
    headline: name,
    detail: `${at} of ${formatClock(loaded.length_ms)}, ${loaded.state}: ${on}${plus}`,
  };
}
