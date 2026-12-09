import {
  IconActivity,
  IconPlayerPause,
  IconPlayerPlay,
  IconPlayerStop,
} from "@tabler/icons-solidjs";
import { createMemo, For, Show } from "solid-js";
import { Dynamic } from "solid-js/web";
import type { ModuleKind } from "../bindings/ModuleKind";
import type { ScenarioConfig } from "../bindings/ScenarioConfig";
import type { EventFeed } from "../lib/feed";
import { breaksRequests } from "../lib/trace";
import {
  activeLabel,
  formatClock,
  isRulesBlock,
  scenarioKey,
  scenarioLength,
  TRACKS,
} from "../lib/timeline";
import { TRACK_ICON } from "./CueList";
import { MiniSphere, type FireSource } from "./MiniSphere";
import { LevelMeter } from "./ui/LevelMeter";
import { LiveWave } from "./ui/LiveWave";
import { RollingNumber } from "./ui/RollingNumber";
import { StatusChip } from "./ui/StatusChip";

export type PlayerState = "playing" | "paused" | "stopped";

/**
 * The picked scenario's player: its state, a sphere that flares when its
 * blocks fire, where the playhead is, what is on now and how often each track
 * fired, with Play, Stop and Loop.
 */
export function ScenarioPlayer(props: {
  scenario: ScenarioConfig;
  state: PlayerState;
  /** Whether this scenario is the one in the player. */
  loaded: boolean;
  playhead: number;
  /** Blocks under the playhead while loaded. */
  active: readonly number[];
  iteration: number;
  pausedAt: number;
  looping: boolean;
  online: boolean;
  armed: boolean;
  /** Fires in the last 10 s, by rule and by `scenarioKey`. */
  fires: ReadonlyMap<string, number>;
  fireSource: FireSource;
  feed: EventFeed;
  onPlay: () => void;
  onStop: () => void;
  onToggleLoop: () => void;
}) {
  const length = createMemo(() => scenarioLength(props.scenario));
  const playing = () => props.state === "playing";
  const live = () => (props.loaded && props.state !== "stopped" ? props.active : []);
  const liveBlocks = () => live().flatMap((i) => props.scenario.block[i] ?? []);
  /** The sphere moves like the first block that is on, else the first block. */
  const kind = (): ModuleKind => {
    const b = liveBlocks()[0] ?? props.scenario.block[0];
    if (!b) return "latency";
    if (isRulesBlock(b)) return TRACKS.find((t) => t.track === b.track)?.kind ?? "latency";
    return b.module;
  };
  /** A block that keeps requests from a proper answer is on. */
  const breaking = () => liveBlocks().some((b) => !isRulesBlock(b) && breaksRequests(b.module));
  const chip = () =>
    playing()
      ? { tone: "on" as const, label: "PLAYING", icon: IconActivity }
      : props.state === "paused"
        ? { tone: "idle" as const, label: "PAUSED", icon: IconPlayerPause }
        : { tone: "idle" as const, label: "STOPPED", icon: IconPlayerStop };
  const trackFires = (track: (typeof TRACKS)[number]["track"]) =>
    props.fires.get(scenarioKey(props.scenario.id, track)) ?? 0;
  const peak = () => Math.max(1, ...TRACKS.map((t) => trackFires(t.track)));
  const trackOn = (track: string) => liveBlocks().some((b) => b.track === track);
  const playLabel = () =>
    props.state === "playing" ? "Pause" : props.state === "paused" ? "Resume" : "Play";

  return (
    <section class="hero player" classList={{ armed: playing() }} aria-labelledby="player-title">
      <StatusChip class="hero-chip" tone={chip().tone} label={chip().label} icon={chip().icon} />
      <div class="player-body">
        <div class="player-visual">
          {/* Keyed by scenario, so each one keeps a look of its own. */}
          <Show when={props.scenario.id} keyed>
            {(id) => (
              <MiniSphere
                rule={scenarioKey(id)}
                kind={kind()}
                on={playing()}
                live={props.armed && props.online}
                fires={props.fireSource}
                pointScale={1.5}
              />
            )}
          </Show>
        </div>
        <div class="player-info">
          <h3 class="sr-only" id="player-title">
            Player
          </h3>
          <div class="player-metrics">
            <div class="metric">
              <LevelMeter
                value={length() > 0 ? props.playhead / length() : 0}
                tone={playing() ? "on" : "idle"}
              />
              <div class="metric-v">
                <span
                  class="numeral"
                  classList={{ accent: playing(), long: formatClock(length()).length > 5 }}
                  aria-hidden="true"
                >
                  <RollingNumber value={formatClock(Math.floor(props.playhead / 1000) * 1000)} />
                  <small>/ {formatClock(length())}</small>
                </span>
                <p class="metric-l">
                  <span class="metric-name">
                    <span class="sr-only">
                      {formatClock(props.playhead)} of {formatClock(length())},{" "}
                    </span>
                    Position
                  </span>
                  <Show when={props.iteration > 0 && props.state !== "stopped"}>
                    <span class="metric-delta">pass {String(props.iteration + 1)}</span>
                  </Show>
                </p>
              </div>
            </div>
            <div class="metric">
              <LevelMeter
                value={TRACKS.length > 0 ? liveBlocks().length / TRACKS.length : 0}
                tone={breaking() ? "fail" : liveBlocks().length > 0 ? "on" : "idle"}
              />
              <div class="metric-v">
                <span class="numeral" aria-hidden="true">
                  {liveBlocks().length}
                  <small>/ {props.scenario.block.length}</small>
                </span>
                <p class="metric-l">
                  <span class="metric-name">
                    <span class="sr-only">
                      {liveBlocks().length} of {props.scenario.block.length}{" "}
                    </span>
                    Blocks on now
                  </span>
                </p>
              </div>
            </div>
          </div>
          <ul class="player-tracks" aria-label="Fires in the last 10 s, by track">
            <For each={TRACKS}>
              {(t) => (
                <li classList={{ on: trackOn(t.track) }}>
                  <Dynamic
                    component={TRACK_ICON[t.track]}
                    size={16}
                    strokeWidth={1.5}
                    aria-hidden="true"
                  />
                  <span class="lbl">
                    {t.label}
                    <Show when={trackOn(t.track)}>
                      <b class="trk-on mono" aria-hidden="true">
                        ON
                      </b>
                    </Show>
                  </span>
                  <span class="trk-bar" aria-hidden="true">
                    <i style={{ "--v": String(trackFires(t.track) / peak()) }} />
                  </span>
                  <span class="trk-n mono">
                    {trackFires(t.track)}
                    <span class="sr-only">
                      {trackOn(t.track) ? " fires, a block is on" : " fires"}
                    </span>
                  </span>
                </li>
              )}
            </For>
          </ul>
          <div class="hero-foot-info">
            <p class="hero-desc">
              {liveBlocks().length > 0
                ? `On now: ${activeLabel(props.scenario, live())}.`
                : length() === 0
                  ? "No blocks yet."
                  : "Nothing is on at this point."}
            </p>
            <div class="hero-live" classList={{ idle: !playing() }} aria-hidden="true">
              <LiveWave feed={props.feed} live={playing()} />
              <span class="mono">{playing() ? "LIVE" : props.state.toUpperCase()}</span>
            </div>
          </div>
        </div>
      </div>
      <div class="hero-actions transport" role="group" aria-label="Player controls">
        <button
          type="button"
          class="hero-act"
          id="tp-play"
          disabled={!props.online || length() === 0}
          aria-describedby="tp-note"
          onClick={() => {
            props.onPlay();
          }}
        >
          <Dynamic
            component={playing() ? IconPlayerPause : IconPlayerPlay}
            size={18}
            strokeWidth={1.6}
            aria-hidden="true"
          />
          {playLabel()}
        </button>
        <button
          type="button"
          class="hero-act quiet"
          id="tp-stop"
          disabled={!props.online || !props.loaded || props.state === "stopped"}
          onClick={() => {
            props.onStop();
          }}
        >
          <IconPlayerStop size={18} strokeWidth={1.6} aria-hidden="true" />
          Stop
        </button>
        <span class="tp-loop">
          <button
            type="button"
            class="sw"
            role="switch"
            id="tp-loop"
            aria-checked={props.looping}
            aria-label="Loop"
            disabled={!props.online}
            onClick={() => {
              props.onToggleLoop();
            }}
          />
          <span class="lbl" aria-hidden="true">
            Loop
          </span>
        </span>
        <span class="tp-state mono" role="status">
          {props.state === "playing"
            ? `playing${props.iteration > 0 ? `, pass ${String(props.iteration + 1)}` : ""}`
            : props.state === "paused"
              ? `paused at ${formatClock(props.pausedAt)}`
              : "stopped"}
        </span>
      </div>
    </section>
  );
}
