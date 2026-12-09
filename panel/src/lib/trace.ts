import type { AppliedModule } from "../bindings/AppliedModule";
import type { ModuleKind } from "../bindings/ModuleKind";
import type { RequestEvent } from "../bindings/RequestEvent";
import type { RuleConfig } from "../bindings/RuleConfig";
import { moduleTag } from "./events";
import { scenarioKey } from "./timeline";

/** One thing Vulna did, for the Monitor's activity trace. */
export interface TraceItem {
  id: number;
  /** Unix ms; for a burst of fires, when the burst started. */
  at: number;
  kind: "fire" | "arm" | "scenario" | "rule" | "connection" | "capture";
  text: string;
  /** A second line, such as the request a rule fired on. */
  detail: string;
  /** It broke requests or the panel lost Vulna: drawn as a failure. */
  fail: boolean;
  /** Fires only: the rule, how often it fired in this burst, and its newest request. */
  rule?: string;
  count?: number;
  seq?: number;
}

/** Items kept; the panel shows the newest few. */
export const MAX_TRACE = 60;
/** Fires of one rule within this long of the first are counted as one item. */
export const BURST_MS = 5_000;

/** Modules whose firing means the app got no proper answer. */
const BREAKS: ReadonlySet<ModuleKind> = new Set(["error", "drop", "timeout", "offline"]);

export const breaksRequests = (module: ModuleKind): boolean => BREAKS.has(module);

let nextId = 1;
const id = () => nextId++;

/** `item` added in front, keeping at most `MAX_TRACE`. */
export function pushItem(
  items: readonly TraceItem[],
  item: Omit<TraceItem, "id">,
): readonly TraceItem[] {
  return [{ ...item, id: id() }, ...items].slice(0, MAX_TRACE);
}

/**
 * Items for the rules that fired on `events`. A rule that already has an item
 * from the last `BURST_MS` counts the new fires there instead of adding one.
 */
export function addFires(
  items: readonly TraceItem[],
  events: readonly RequestEvent[],
): readonly TraceItem[] {
  let out = [...items];
  for (const e of events) {
    for (const a of e.applied) {
      const end = e.started_at_ms + e.total_ms;
      // Items from an earlier run of Vulna have no seq and take no more fires.
      const index = out.findIndex(
        (item) =>
          item.kind === "fire" &&
          item.rule === a.rule_id &&
          item.seq !== undefined &&
          end >= item.at &&
          end - item.at < BURST_MS,
      );
      const existing = out[index];
      if (existing) {
        out[index] = {
          ...existing,
          count: (existing.count ?? 1) + 1,
          seq: e.seq,
          detail: requestLine(e),
        };
        continue;
      }
      // Capped as it goes, so a long batch stays linear.
      out = [fireItem(a, e), ...out].slice(0, MAX_TRACE);
    }
  }
  return out;
}

function requestLine(e: RequestEvent): string {
  return `${e.method} ${e.path.split("?")[0] ?? e.path}`;
}

function fireItem(a: AppliedModule, e: RequestEvent): TraceItem {
  return {
    id: id(),
    at: e.started_at_ms + e.total_ms,
    kind: "fire",
    text: `${a.rule_id}: ${moduleTag(a)}`,
    detail: requestLine(e),
    fail: breaksRequests(a.module),
    rule: a.rule_id,
    count: 1,
    seq: e.seq,
  };
}

/**
 * Vulna restarted: requests are numbered from 1 again, so the items' requests
 * can no longer be opened by `seq`.
 */
export function forgetRequests(items: readonly TraceItem[]): readonly TraceItem[] {
  return items.map((item) => {
    if (item.seq === undefined) return item;
    const rest = { ...item };
    delete rest.seq;
    return rest;
  });
}

/** What changed between two versions of the rule list, as trace items. */
export function ruleChanges(
  before: readonly RuleConfig[],
  after: readonly RuleConfig[],
  at: number,
): Omit<TraceItem, "id">[] {
  const old = new Map(before.map((r) => [r.id, r]));
  const now = new Map(after.map((r) => [r.id, r]));
  const out: Omit<TraceItem, "id">[] = [];
  const item = (text: string, rule: RuleConfig) => ({
    at,
    kind: "rule" as const,
    text,
    detail: `${rule.module} module`,
    fail: false,
  });
  for (const rule of after) {
    const was = old.get(rule.id);
    if (!was) out.push(item(`${rule.id} added${rule.enabled ? "" : ", off"}`, rule));
    else if (was.enabled !== rule.enabled)
      out.push(item(`${rule.id} turned ${rule.enabled ? "on" : "off"}`, rule));
  }
  for (const rule of before) {
    if (!now.has(rule.id)) out.push(item(`${rule.id} removed`, rule));
  }
  return out;
}

/**
 * How often each rule fired among the requests that finished after `cutoff`,
 * and each scenario's tracks under `scenarioKey(id, track)`. Events are in
 * arrival order, so the walk goes back from the newest and stops well past the
 * cutoff (a slow old request can still have finished after it).
 */
export function countFires(events: readonly RequestEvent[], cutoff: number): Map<string, number> {
  const counts = new Map<string, number>();
  for (let i = events.length - 1; i >= 0; i--) {
    const e = events[i];
    if (!e) continue;
    if (e.started_at_ms + e.total_ms < cutoff) {
      if (e.started_at_ms < cutoff - 120_000) break;
      continue;
    }
    for (const a of e.applied) {
      counts.set(a.rule_id, (counts.get(a.rule_id) ?? 0) + 1);
      if (a.scenario) {
        const key = scenarioKey(a.scenario.scenario, a.scenario.track);
        counts.set(key, (counts.get(key) ?? 0) + 1);
      }
    }
  }
  return counts;
}
