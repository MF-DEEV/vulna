import type { BlockConfig } from "../bindings/BlockConfig";
import type { Disturbance } from "../bindings/Disturbance";
import type { ModuleKind } from "../bindings/ModuleKind";
import type { Playback } from "../bindings/Playback";
import type { RuleConfig } from "../bindings/RuleConfig";
import type { ScenarioConfig } from "../bindings/ScenarioConfig";
import type { Track } from "../bindings/Track";
import { defaultRule, describeNetwork, MODULE_NAME } from "./rules";

/** Longest time a scenario can reach, as in Vulna: one day. */
export const MAX_SCENARIO_MS = 86_400_000;
/** Shortest block the editor makes. */
export const MIN_BLOCK_MS = 100;
/** Pointer edits land on this grid. */
export const SNAP_MS = 100;
/** How long a new block lasts. */
export const NEW_BLOCK_MS = 5000;

export const TRACKS: readonly { track: Track; label: string; kind: ModuleKind }[] = [
  { track: "network", label: "Network", kind: "latency" },
  { track: "api", label: "API", kind: "error" },
  { track: "data", label: "Data", kind: "mutate" },
];

export type RulesBlock = Extract<BlockConfig, { rules: string[] }>;
export type InlineBlock = Exclude<BlockConfig, RulesBlock>;

export const isRulesBlock = (block: BlockConfig): block is RulesBlock => "rules" in block;

export const endOf = (block: BlockConfig): number => block.start_ms + block.duration_ms;

/** Where the last block ends; 0 without blocks. */
export const scenarioEnd = (s: ScenarioConfig): number =>
  s.block.reduce((end, b) => Math.max(end, endOf(b)), 0);

/** How long one pass takes, as Vulna plays it. */
export const scenarioLength = (s: ScenarioConfig): number => s.length_ms ?? scenarioEnd(s);

export const isPreset = (s: ScenarioConfig): boolean => s.id.startsWith("preset:");

export const scenarioLabel = (s: ScenarioConfig): string => s.name ?? s.id;

/** Blocks under `at`, as Vulna plays them. */
export const activeAt = (s: ScenarioConfig, at: number): number[] =>
  s.block.flatMap((b, i) => (b.start_ms <= at && at < endOf(b) ? [i] : []));

export const snapTo = (ms: number, step = SNAP_MS): number => Math.round(ms / step) * step;

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** Free stretches of `track`, ignoring block `except`, as `[from, to)`. */
export function gaps(s: ScenarioConfig, track: Track, except: number): [number, number][] {
  const taken = s.block
    .flatMap((b, i) => (b.track === track && i !== except ? [b] : []))
    .sort((a, b) => a.start_ms - b.start_ms);
  const out: [number, number][] = [];
  let from = 0;
  for (const b of taken) {
    if (b.start_ms > from) out.push([from, b.start_ms]);
    from = Math.max(from, endOf(b));
  }
  if (from < MAX_SCENARIO_MS) out.push([from, MAX_SCENARIO_MS]);
  return out;
}

/** The scenario with block `index` replaced; `length_ms` grows to fit it. */
function withBlock(s: ScenarioConfig, index: number, block: BlockConfig): ScenarioConfig {
  const blocks = s.block.map((b, i) => (i === index ? block : b));
  const next = { ...s, block: blocks };
  if (next.length_ms !== undefined && endOf(block) > next.length_ms) next.length_ms = endOf(block);
  return next;
}

/**
 * Where a block of `duration` starting near `start` fits on `track`: the
 * closest free spot, so a block dragged into a neighbour stops at it, and one
 * dragged well past it lands on the other side. `null` if nothing fits.
 */
export function fit(
  s: ScenarioConfig,
  track: Track,
  except: number,
  start: number,
  duration: number,
): number | null {
  let best: number | null = null;
  for (const [from, to] of gaps(s, track, except)) {
    if (to - from < duration) continue;
    const at = clamp(start, from, to - duration);
    if (best === null || Math.abs(at - start) < Math.abs(best - start)) best = at;
  }
  return best;
}

/** Block `index` moved to `start` (and `track`), at the closest spot that is free. */
export function moveBlock(
  s: ScenarioConfig,
  index: number,
  start: number,
  track?: Track,
): ScenarioConfig | null {
  const block = s.block[index];
  if (!block) return null;
  const to = track ?? block.track;
  const at = fit(s, to, index, Math.max(0, start), block.duration_ms);
  if (at === null) return null;
  if (at === block.start_ms && to === block.track) return s;
  return withBlock(s, index, { ...block, start_ms: at, track: to });
}

/**
 * Block `index` with one edge at `ms`, kept between its neighbours and at
 * least [`MIN_BLOCK_MS`] long.
 */
export function resizeBlock(
  s: ScenarioConfig,
  index: number,
  edge: "start" | "end",
  ms: number,
): ScenarioConfig {
  const block = s.block[index];
  if (!block) return s;
  const room = gaps(s, block.track, index).find(
    ([from, to]) => from <= block.start_ms && endOf(block) <= to,
  ) ?? [block.start_ms, endOf(block)];
  const [from, to] = room;
  const end = endOf(block);
  // A block already shorter than the minimum (from vulna.toml) may grow but
  // never shrinks further, and never pushes past its neighbours.
  const shortest = Math.min(MIN_BLOCK_MS, block.duration_ms);
  const next =
    edge === "end"
      ? { ...block, duration_ms: clamp(ms, block.start_ms + shortest, to) - block.start_ms }
      : (() => {
          const start = clamp(ms, from, end - shortest);
          return { ...block, start_ms: start, duration_ms: end - start };
        })();
  if (next.start_ms === block.start_ms && next.duration_ms === block.duration_ms) return s;
  return withBlock(s, index, next);
}

/** A rule's match and module, without the id and switch. */
export function toDisturbance(rule: RuleConfig): Disturbance {
  const out: Disturbance & Partial<Pick<RuleConfig, "id" | "enabled">> = { ...rule };
  delete out.id;
  delete out.enabled;
  return out;
}

/** A disturbance as a rule, so the Rack's controls can edit it. */
export function asRule(disturbance: Disturbance, id: string): RuleConfig {
  return { ...disturbance, id, enabled: true };
}

/** A fresh disturbance of `kind`, with the Rack's defaults. */
export const defaultDisturbance = (kind: ModuleKind): Disturbance =>
  toDisturbance(defaultRule(kind, "block"));

/**
 * The scenario with a new block on `track` near `at`, and the new block's
 * index; `null` when the track has no room left.
 */
export function addBlock(
  s: ScenarioConfig,
  track: Track,
  at: number,
  duration = NEW_BLOCK_MS,
): { scenario: ScenarioConfig; index: number } | null {
  const kind = TRACKS.find((t) => t.track === track)?.kind ?? "latency";
  const start = fit(s, track, -1, Math.max(0, snapTo(at)), duration);
  if (start === null) return null;
  const block: BlockConfig = {
    track,
    start_ms: start,
    duration_ms: duration,
    ...defaultDisturbance(kind),
  };
  const next = { ...s, block: [...s.block, block] };
  if (next.length_ms !== undefined && endOf(block) > next.length_ms) next.length_ms = endOf(block);
  return { scenario: next, index: s.block.length };
}

/** The scenario without block `index`. */
export const removeBlock = (s: ScenarioConfig, index: number): ScenarioConfig => ({
  ...s,
  block: s.block.filter((_, i) => i !== index),
});

/** What a block does, in a few words: `Offline`, `Latency 700 ms`, `Error 429 30%`. */
export function describeBlock(block: BlockConfig): string {
  if (isRulesBlock(block)) return `Rack: ${block.rules.join(", ")}`;
  const odds = block.probability < 100 ? ` ${String(block.probability)}%` : "";
  switch (block.module) {
    case "latency":
      return `Latency ${String(block.delay_ms)} ms${odds}`;
    case "error":
      return `Error ${String(block.status)}${odds}`;
    case "timeout":
      return `Timeout ${formatClock(block.after_ms)}${odds}`;
    case "drop":
      return `Drop ${block.mode.replace("_", " ")}${odds}`;
    case "bandwidth":
      return block.profile === "custom"
        ? `Bandwidth ${describeNetwork({ ...block, id: "", enabled: true }).split(",")[0] ?? ""}${odds}`
        : `Bandwidth ${block.profile === "wifi" ? "Wi-Fi" : block.profile.toUpperCase()}${odds}`;
    case "offline":
      return `${MODULE_NAME.offline}${odds}`;
    case "mutate":
      return `Mutate ${String(block.rate)}% of values${odds}`;
  }
}

/** What blocks `active` of `s` are: their names, or what they do. */
export function activeLabel(s: ScenarioConfig | undefined, active: readonly number[]): string {
  // Not known yet (presets still loading, say): say how many.
  if (!s)
    return active.length > 0
      ? `${String(active.length)} block${active.length === 1 ? "" : "s"} on`
      : "";
  return active
    .flatMap((i) => {
      const b = s.block[i];
      return b ? [b.name ?? describeBlock(b)] : [];
    })
    .join(", ");
}

/** `0:30`, `1:02.5`, `1:00:00`. */
export function formatClock(ms: number): string {
  const tenths = Math.round(ms / 100);
  const total = Math.floor(tenths / 10);
  const frac = tenths % 10;
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const sec = total % 60;
  const ss = String(sec).padStart(2, "0");
  const body = h > 0 ? `${String(h)}:${String(m).padStart(2, "0")}:${ss}` : `${String(m)}:${ss}`;
  return frac ? `${body}.${String(frac)}` : body;
}

/** `12.5`: milliseconds as seconds, for editing. */
export const msToSeconds = (ms: number): string => String(Math.round(ms) / 1000);

/**
 * Seconds typed by a person, as whole milliseconds; `null` when it isn't a
 * time. A comma works as the decimal separator, except where it could also
 * separate thousands: `1,500` is refused rather than read as 1.5.
 */
export function secondsToMs(text: string): number | null {
  const typed = text.trim().replace(/\s*s$/, "");
  if (/^[1-9]\d*,\d{3}$/.test(typed)) return null;
  const t = typed.replace(",", ".");
  if (!/^\d+(\.\d{0,3})?$/.test(t)) return null;
  return Math.round(Number(t) * 1000);
}

/** Time units the ruler can tick at. */
const TICK_UNITS = [
  1000, 2000, 5000, 10_000, 15_000, 30_000, 60_000, 120_000, 300_000, 600_000, 900_000, 1_800_000,
  3_600_000, 7_200_000, 21_600_000,
];

/** The span the timeline shows: a bit past the end, at least 10 s, ending on a tick. */
export function viewSpan(s: ScenarioConfig): number {
  const end = Math.max(scenarioLength(s), scenarioEnd(s), 10_000);
  const padded = Math.min(end * 1.15, MAX_SCENARIO_MS);
  const unit = tickUnit(padded, 8);
  return Math.min(Math.ceil(padded / unit) * unit, MAX_SCENARIO_MS);
}

/** The smallest unit that gives at most `most` ticks over `span`. */
export function tickUnit(span: number, most: number): number {
  return TICK_UNITS.find((u) => span / u <= most) ?? TICK_UNITS[TICK_UNITS.length - 1] ?? 1000;
}

/** Tick positions from 0 to `span`. */
export function ticks(span: number, most: number): number[] {
  const unit = tickUnit(span, most);
  const out: number[] = [];
  for (let t = 0; t <= span; t += unit) out.push(t);
  return out;
}

/**
 * Where the playhead is now. Between `playback` messages it moves on from where
 * the last one put it, timed by this browser's clock (`receivedAt`, in the same
 * units as `now`), so a server clock that differs doesn't matter.
 */
export function playheadAt(playback: Playback, receivedAt: number, now: number): number {
  if (playback.state !== "playing") return playback.position_ms;
  const length = playback.length_ms;
  const pos = playback.position_ms + Math.max(0, now - receivedAt);
  if (length <= 0) return 0;
  return playback.loop ? pos % length : Math.min(pos, length);
}

/** `SCN-01`, `SCN-02`, ... skipping ids that are taken. */
export function nextScenarioId(taken: readonly string[]): string {
  const used = new Set(taken);
  for (let n = 1; ; n++) {
    const id = `SCN-${String(n).padStart(2, "0")}`;
    if (!used.has(id)) return id;
  }
}

/** An id for a copy of `source`: its own id without `preset:`, then `-2`, `-3`... */
export function copyId(source: string, taken: readonly string[]): string {
  const base = source.replace(/^preset:/, "").slice(0, 60);
  const used = new Set(taken);
  if (!used.has(base) && base !== source) return base;
  for (let n = 2; ; n++) {
    const id = `${base}-${String(n)}`;
    if (!used.has(id)) return id;
  }
}

/** A moment a block switches on or off, for the cue list. */
export interface Cue {
  at: number;
  /** The block's position in the scenario. */
  index: number;
  edge: "start" | "end";
}

/**
 * Every block's start and end, in time order. At the same moment an end comes
 * before a start, the way the player hands over from one block to the next.
 */
export function cueList(s: ScenarioConfig): Cue[] {
  const cues = s.block.flatMap((b, index): Cue[] => [
    { at: b.start_ms, index, edge: "start" },
    { at: endOf(b), index, edge: "end" },
  ]);
  return cues.sort(
    (a, b) => a.at - b.at || (a.edge === b.edge ? a.index - b.index : a.edge === "end" ? -1 : 1),
  );
}

/** The position in `cues` of the last one at or before `ms`, or -1 before the first. */
export function cueAt(cues: readonly Cue[], ms: number): number {
  let found = -1;
  for (let i = 0; i < cues.length; i++) {
    if ((cues[i]?.at ?? Infinity) > ms) break;
    found = i;
  }
  return found;
}

/**
 * The key a scenario's fires go under, next to the rules' ids: the whole
 * scenario, or one of its tracks. Rule ids can't contain a space.
 */
export const scenarioKey = (id: string, track?: Track): string =>
  track ? `scenario ${id} ${track}` : `scenario ${id}`;

/** A seek the panel sent and shows before Vulna's own message about it. */
export interface PendingSeek {
  ms: number;
  /** `performance.now()` when it was sent. */
  at: number;
  /** Vulna's time (`Playback.at_ms`) at which it took the seek; `null` until it answers. */
  taken: number | null;
}

/** Whether `playback` is from before `seek`, so the seek's position still holds. */
export function aheadOf(seek: PendingSeek, playback: Playback): boolean {
  return seek.taken === null || playback.at_ms < seek.taken;
}
