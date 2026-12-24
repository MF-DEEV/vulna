import type { PlaybackState } from "../bindings/PlaybackState";

/**
 * What the player is doing, read off a `playback` message with the scenario
 * as the panel knew it then: block indices shift when a scenario is edited,
 * the names of the blocks that are on don't.
 */
export interface Snapshot {
  scenario: string | null;
  /** The scenario's display name. */
  name: string;
  state: PlaybackState;
  /** The blocks that are on, as names or descriptions; empty when none. */
  on: string;
  /** Vulna's clock, like `RequestEvent.started_at_ms`. */
  at_ms: number;
  /** The playhead, and the passes completed before it. */
  position_ms: number;
  iteration: number;
}

/** A moment the playing scenario's blocks changed, for the chart. */
export interface ScenarioMark {
  at_ms: number;
  scenario: string;
  name: string;
  on: string;
  /** The scenario started (or another one took over) here. */
  started: boolean;
  stopped: boolean;
}

/** Marks older than this are dropped; the chart shows 60 s. */
const MARK_WINDOW_MS = 70_000;
/** At most this many are kept, however fast blocks change. */
const MAX_MARKS = 100;

const playing = (s: Snapshot | undefined) => s !== undefined && s.state !== "stopped";

/** The playing scenario's old id, when `now` differs from `before` only by a rename. */
export function renamedFrom(before: Snapshot | undefined, now: Snapshot): string | null {
  const renamed =
    playing(before) &&
    playing(now) &&
    before?.scenario &&
    now.scenario &&
    before.scenario !== now.scenario &&
    before.on === now.on;
  return renamed ? before.scenario : null;
}

/** The scenario that was playing began again, from the very start. */
const restarted = (before: Snapshot | undefined, now: Snapshot) =>
  before !== undefined &&
  before.at_ms !== now.at_ms &&
  now.state === "playing" &&
  now.position_ms === 0 &&
  now.iteration === 0;

/**
 * `marks` with one more when `now` starts or stops a scenario, or changes
 * which blocks are on. Playing it again from the start is a start. Pausing, resuming, seeking within the same blocks and
 * edits that only renumber blocks are not boundaries. A rename while playing
 * carries the earlier marks over to the new id.
 */
export function addMark(
  marks: readonly ScenarioMark[],
  before: Snapshot | undefined,
  now: Snapshot,
): readonly ScenarioMark[] {
  const old = renamedFrom(before, now);
  if (old !== null && now.scenario) {
    const renamed = { scenario: now.scenario, name: now.name };
    return marks.map((m) => (m.scenario === old ? { ...m, ...renamed } : m));
  }
  const scenario = now.scenario ?? before?.scenario;
  if (!scenario) return marks;
  const stopped = !playing(now);
  const started =
    !stopped && (!playing(before) || now.scenario !== before?.scenario || restarted(before, now));
  const changed = started || (stopped && playing(before)) || (!stopped && now.on !== before?.on);
  if (!changed) return marks;
  return [
    ...marks.filter((m) => m.at_ms > now.at_ms - MARK_WINDOW_MS).slice(-(MAX_MARKS - 1)),
    {
      at_ms: now.at_ms,
      scenario,
      name: stopped ? (before?.name ?? now.name) : now.name,
      on: now.on,
      started,
      stopped,
    },
  ];
}

/** The chart label: starts and stops name the scenario, changes lead with what came on. */
export function markLabel(m: ScenarioMark): string {
  if (m.stopped) return `${m.name} stopped`;
  if (m.started) return `${m.name} started${m.on ? `: ${m.on}` : ""}`;
  return m.on || "no block on";
}
