import { createMemo, createSignal, onCleanup } from "solid-js";
import type { Playback } from "../bindings/Playback";
import type { RuleConfig } from "../bindings/RuleConfig";
import type { ScenarioConfig } from "../bindings/ScenarioConfig";
import { computeReadouts, type Sample } from "../lib/metrics";
import { activeLabel, formatClock, playheadAt, scenarioLabel } from "../lib/timeline";

export function Readouts(props: {
  samples: readonly Sample[];
  rules: readonly RuleConfig[];
  armed: boolean;
  /** False while disconnected: the numbers then stay at the last known state. */
  live: boolean;
  playback: Playback | null;
  /** `performance.now()` when `playback` arrived. */
  playbackAt: number;
  /** The loaded scenario, user or preset, when Vulna has one. */
  scenario: ScenarioConfig | undefined;
}) {
  // Windows slide even when no traffic arrives, but not while disconnected,
  // where sliding would make it look like traffic stopped.
  const [now, setNow] = createSignal(Date.now());
  const timer = setInterval(() => {
    if (props.live) setNow(Date.now());
  }, 1000);
  onCleanup(() => {
    clearInterval(timer);
  });

  const r = createMemo(() => computeReadouts(props.samples, now()));
  const active = () => props.rules.filter((rule) => rule.enabled).length;
  const modules = (n: number) => `${String(n)} module${n === 1 ? "" : "s"}`;
  /** The loaded scenario and where it is, read once a second with the rest. */
  const running = createMemo(() => {
    now();
    const p = props.playback;
    if (!p?.scenario || p.state === "stopped") return null;
    const name = props.scenario ? scenarioLabel(props.scenario) : p.scenario;
    const at = formatClock(playheadAt(p, props.playbackAt, performance.now()));
    const on = activeLabel(props.scenario, p.active);
    return { name, at, length: formatClock(p.length_ms), state: p.state, on };
  });

  return (
    <div class="readouts" role="group" aria-label="Last seconds at a glance">
      <div class="ro">
        <span class="lbl">Req / s</span>
        <span class="val">{r().rps.toFixed(1)}</span>
      </div>
      <div class="ro">
        <span class="lbl">Hit by chaos</span>
        <span class="val">
          {Math.round(r().hitPct)}
          <small>%</small>
        </span>
      </div>
      <div class="ro">
        <span class="lbl">p95</span>
        <span class="val">
          {r().rps > 0 ? Math.round(r().p95) : "-"}
          <small>ms</small>
        </span>
      </div>
      <div class="ro">
        <span class="lbl">5xx / 60s</span>
        <span class="val">{r().serverErrors}</span>
      </div>
      <div class="ro">
        <span class="lbl">Running</span>
        <span class="val txt">
          {props.armed ? (running()?.name ?? `Manual, ${modules(active())}`) : "Nothing"}
        </span>
        <span class="sub">
          {(() => {
            const r = running();
            if (!props.armed)
              return r
                ? `SAFE: ${r.name} paused at ${r.at}. Arm and resume it in Scenarios.`
                : "SAFE: flip the ARM switch to apply the rack";
            if (!r) return "Rules from the rack, no scenario loaded";
            const rack = active() > 0 ? `, plus ${modules(active())} from the rack` : "";
            return `${r.at} of ${r.length}, ${r.state}: ${r.on || "no block on"}${rack}`;
          })()}
        </span>
      </div>
    </div>
  );
}
