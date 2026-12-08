import { createMemo, createSignal, onCleanup } from "solid-js";
import type { RuleConfig } from "../bindings/RuleConfig";
import { computeReadouts, type Sample } from "../lib/metrics";

export function Readouts(props: {
  samples: readonly Sample[];
  rules: readonly RuleConfig[];
  armed: boolean;
  /** False while disconnected: the numbers then stay at the last known state. */
  live: boolean;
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
          {props.armed
            ? `Manual, ${String(active())} module${active() === 1 ? "" : "s"}`
            : "Nothing"}
        </span>
        <span class="sub">
          {props.armed
            ? "Rules from vulna.toml, no scenario loaded"
            : "Vulna is in SAFE mode, so traffic passes untouched"}
        </span>
      </div>
    </div>
  );
}
