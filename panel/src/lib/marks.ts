import type { Playback } from "../bindings/Playback";

/** A moment the playing scenario's active blocks changed, for the chart. */
export interface ScenarioMark {
  /** Vulna's clock, like `RequestEvent.started_at_ms`. */
  at_ms: number;
  scenario: string;
  active: number[];
  /** The scenario started (or another one took over) here. */
  started: boolean;
  stopped: boolean;
}

/** Marks older than this are dropped; the chart shows 60 s. */
const MARK_WINDOW_MS = 70_000;
/** At most this many are kept, however fast blocks change. */
const MAX_MARKS = 100;

/**
 * `marks` with one more when `now` changes the scenario, starts or stops it,
 * or changes the blocks under the playhead. Pausing, resuming and seeking
 * within the same blocks are not boundaries.
 */
export function addMark(
  marks: readonly ScenarioMark[],
  before: Playback | undefined,
  now: Playback,
): readonly ScenarioMark[] {
  const scenario = now.scenario ?? before?.scenario;
  if (!scenario) return marks;
  // A rename while it plays: same run, new id. Earlier marks follow it.
  if (
    before?.scenario &&
    now.scenario &&
    now.scenario !== before.scenario &&
    before.state !== "stopped" &&
    now.state !== "stopped" &&
    now.length_ms === before.length_ms &&
    now.active.join() === before.active.join()
  ) {
    const renamed = now.scenario;
    return marks.map((m) => (m.scenario === before.scenario ? { ...m, scenario: renamed } : m));
  }
  const stopped = now.state === "stopped";
  const started = !stopped && (now.scenario !== before?.scenario || before.state === "stopped");
  const changed =
    now.scenario !== before?.scenario ||
    stopped !== (before.state === "stopped") ||
    now.active.join() !== before.active.join();
  if (!changed) return marks;
  return [
    ...marks.filter((m) => m.at_ms > now.at_ms - MARK_WINDOW_MS).slice(-(MAX_MARKS - 1)),
    { at_ms: now.at_ms, scenario, active: now.active, started, stopped },
  ];
}
