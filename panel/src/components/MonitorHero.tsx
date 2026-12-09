import {
  IconActivity,
  IconAlertTriangle,
  IconArrowsExchange,
  IconDots,
  IconLayersSubtract,
  IconLoader,
  IconPlayerPause,
  IconPlayerPlay,
  IconPlayerStop,
  IconShield,
} from "@tabler/icons-solidjs";
import { Show } from "solid-js";
import type { Playback } from "../bindings/Playback";
import type { RequestEvent } from "../bindings/RequestEvent";
import type { EventFeed } from "../lib/feed";
import type { Glance } from "../lib/metrics";
import type { Connection } from "../lib/live";
import { HeroSphere } from "./HeroSphere";
import { LevelMeter } from "./ui/LevelMeter";
import { LiveWave } from "./ui/LiveWave";
import { RollingNumber } from "./ui/RollingNumber";
import { StatusChip } from "./ui/StatusChip";

/** `+4.2` or `-1.0` percentage points, or nothing when it barely moved. */
function delta(now: number, before: number): string | null {
  const d = now - before;
  if (Math.abs(d) < 0.05) return null;
  return `${d > 0 ? "+" : "−"}${Math.abs(d).toFixed(1)}`;
}

/**
 * The Monitor's hero card: ARMED, SAFE or OFFLINE as its chip, the sphere of
 * live traffic, what is running, the share of requests hit by chaos and the
 * p95, a live waveform, and the action that fits the moment (arm, disarm, or
 * pause and stop the playing scenario).
 */
export function MonitorHero(props: {
  connection: Connection;
  hasStatus: boolean;
  armed: boolean;
  glance: Glance;
  running: { headline: string; detail: string };
  playback: Playback | null;
  feed: EventFeed;
  logged: number;
  selected: RequestEvent | null;
  onSelect: (event: RequestEvent) => void;
  onArm: (armed: boolean) => void;
  onScenario: (action: "pause" | "resume" | "stop") => void;
  onRack: () => void;
  onPalette: () => void;
}) {
  // Open but before the first status, the state isn't known yet.
  const online = () => props.connection === "open" && props.hasStatus;
  const chip = () => {
    if (!online())
      return props.connection !== "closed" && !props.hasStatus
        ? { tone: "idle" as const, label: "CONNECTING", icon: IconLoader, busy: true }
        : { tone: "fail" as const, label: "OFFLINE", icon: IconAlertTriangle, busy: false };
    return props.armed
      ? { tone: "on" as const, label: "ARMED", icon: IconActivity, busy: false }
      : { tone: "idle" as const, label: "SAFE", icon: IconShield, busy: false };
  };
  const loaded = () => {
    const p = props.playback;
    return p?.scenario && p.state !== "stopped" ? p : null;
  };
  const hit = () => props.glance.hitPct;
  const hitDelta = () => delta(props.glance.hitPct, props.glance.before.hitPct);
  const p95 = () => (props.glance.rps > 0 ? props.glance.p95 : null);
  /** Whole milliseconds, and `<1` rather than a misleading 0. */
  const p95Text = () => {
    const v = p95();
    if (v === null) return "-";
    return v < 1 ? "<1" : String(Math.round(v));
  };

  return (
    <section
      class="hero"
      aria-labelledby="hero-title"
      classList={{ armed: props.armed && online() }}
    >
      <StatusChip
        tone={chip().tone}
        label={chip().label}
        icon={chip().icon}
        busy={chip().busy}
        class="hero-chip"
        id="hero-state"
      />
      <div class="hero-body">
        <div class="hero-visual">
          <HeroSphere
            feed={props.feed}
            armed={props.armed}
            online={online()}
            selected={props.selected}
            onSelect={props.onSelect}
          />
        </div>
        <div class="hero-info">
          <header class="hero-head">
            <div>
              <h2 class="hero-title" id="hero-title" aria-describedby="hero-state">
                {props.running.headline}
              </h2>
            </div>
            <span class="hero-count mono" title="Requests in the log">
              <IconArrowsExchange size={16} strokeWidth={1.5} aria-hidden="true" />
              {props.logged}
              <span class="sr-only"> requests in the log</span>
            </span>
          </header>
          <div class="hero-metrics" role="group" aria-label="Last seconds at a glance">
            <div class="metric">
              <LevelMeter value={hit() / 100} tone={hit() >= 50 ? "fail" : "on"} />
              <div class="metric-v">
                <RollingNumber value={`${String(Math.round(hit()))}%`} class="numeral accent" />
                <p class="metric-l">
                  <span class="metric-name">Hit by chaos</span>
                  <Show when={hitDelta()}>
                    {(d) => (
                      <span class="metric-delta">
                        <span class="sr-only">, change against the 10 s before: </span>
                        {d()}
                      </span>
                    )}
                  </Show>
                </p>
              </div>
            </div>
            <div class="metric">
              <LevelMeter
                value={p95() === null ? 0 : Math.log10(Math.max(1, p95() ?? 1)) / 4}
                tone="idle"
              />
              <div class="metric-v">
                <span class="numeral">
                  <RollingNumber value={p95Text()} />
                  <small>ms</small>
                </span>
                <p class="metric-l">
                  <span class="metric-name">p95, last 10 s</span>
                </p>
              </div>
            </div>
          </div>
          <ul class="hero-key" aria-label="How requests move in the sphere">
            <li data-k="pass">passed</li>
            <li data-k="slow">slowed: drifts in</li>
            <li data-k="mutate">mutated: glitches</li>
            <li data-k="broken">broken: flares or snaps off</li>
          </ul>
          <div class="hero-foot-info">
            <p class="hero-desc">{props.running.detail}</p>
            <div class="hero-live" aria-hidden="true">
              <LiveWave feed={props.feed} live={online()} />
              <span class="mono">{online() ? "LIVE" : "PAUSED"}</span>
            </div>
          </div>
        </div>
      </div>
      <div class="hero-actions">
        <Show
          when={loaded()}
          fallback={
            <button
              type="button"
              class="hero-act"
              disabled={!online()}
              onClick={() => {
                props.onArm(!props.armed);
              }}
            >
              <Show
                when={props.armed}
                fallback={<IconPlayerPlay size={18} strokeWidth={1.5} aria-hidden="true" />}
              >
                <IconPlayerPause size={18} strokeWidth={1.5} aria-hidden="true" />
              </Show>
              {props.armed ? "Disarm" : "Arm"}
            </button>
          }
        >
          {(p) => (
            <>
              <button
                type="button"
                class="hero-act"
                disabled={!online()}
                onClick={() => {
                  props.onScenario(p().state === "playing" ? "pause" : "resume");
                }}
              >
                <Show
                  when={p().state === "playing"}
                  fallback={<IconPlayerPlay size={18} strokeWidth={1.5} aria-hidden="true" />}
                >
                  <IconPlayerPause size={18} strokeWidth={1.5} aria-hidden="true" />
                </Show>
                {p().state === "playing" ? "Pause scenario" : "Resume scenario"}
              </button>
              <button
                type="button"
                class="hero-act quiet"
                disabled={!online()}
                onClick={() => {
                  props.onScenario("stop");
                }}
              >
                <IconPlayerStop size={18} strokeWidth={1.5} aria-hidden="true" />
                Stop
              </button>
            </>
          )}
        </Show>
        <span class="hero-actions-end">
          <button
            type="button"
            class="icon-btn"
            onClick={() => {
              props.onRack();
            }}
          >
            <IconLayersSubtract size={18} strokeWidth={1.5} aria-hidden="true" />
            <span class="sr-only">Open the Rack</span>
          </button>
          <button
            type="button"
            class="icon-btn"
            onClick={() => {
              props.onPalette();
            }}
          >
            <IconDots size={18} strokeWidth={1.5} aria-hidden="true" />
            <span class="sr-only">More commands</span>
          </button>
        </span>
      </div>
    </section>
  );
}
