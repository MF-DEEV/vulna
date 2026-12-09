import type { RequestEvent } from "../bindings/RequestEvent";
import { isConnectionEvent, isFaulty } from "./events";
import { percentile } from "./metrics";

/** More distinct values than this at one place in a path, and they become `*`. */
const DISTINCT_LIMIT = 4;

/** A segment that is clearly an id: a number, a UUID or a long hex string. */
const ID_SEGMENT =
  /^(\d+|[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}|[0-9a-f]{12,})$/i;

/** Looks like a slug or a file name rather than a word such as `orders`. */
const looksLikeValue = (segment: string) => /[\d\-_.]/.test(segment) || segment.length > 16;

/** The path without its query string, split into segments. */
function segmentsOf(path: string): string[] {
  const bare = path.split("?")[0] ?? "";
  return bare
    .split("/")
    .filter(Boolean)
    .map((s) => (ID_SEGMENT.test(s) ? "*" : s));
}

/**
 * Groups paths into patterns written like rule globs: a place in the path that
 * holds ids, or many slugs or file names, becomes `*`. Up to a dozen plain
 * words stay, since they are usually separate resources.
 */
export function pathPatterns(paths: readonly string[]): Map<string, string> {
  const unique = [...new Set(paths)];
  const split = unique.map(segmentsOf);
  const prefix = split.map(() => "");
  const depth = Math.max(0, ...split.map((s) => s.length));
  for (let d = 0; d < depth; d++) {
    const seen = new Map<string, Set<string>>();
    split.forEach((segments, i) => {
      const segment = segments[d];
      if (segment === undefined) return;
      const key = prefix[i] ?? "";
      const set = seen.get(key) ?? new Set<string>();
      set.add(segment);
      seen.set(key, set);
    });
    // Decided once per place in the path, not once per path.
    const collapse = new Map<string, boolean>();
    for (const [key, values] of seen) {
      let valueLike = 0;
      for (const v of values) if (looksLikeValue(v)) valueLike++;
      collapse.set(
        key,
        values.size > DISTINCT_LIMIT &&
          (valueLike * 2 >= values.size || values.size > DISTINCT_LIMIT * 3),
      );
    }
    split.forEach((segments, i) => {
      const segment = segments[d];
      if (segment === undefined) return;
      const key = prefix[i] ?? "";
      prefix[i] = `${key}/${collapse.get(key) === true ? "*" : segment}`;
    });
  }
  return new Map(unique.map((path, i) => [path, prefix[i] || "/"]));
}

export interface EndpointHealth {
  method: string;
  pattern: string;
  requests: number;
  /** Reached the app whole and without a 5xx. */
  ok: number;
  /** A module fired, or the body broke off. */
  broken: number;
  /** 5xx answers and requests that got no answer. */
  failed: number;
  /** `ok` as a share of `requests`, 0..100. */
  healthPct: number;
  /** 95th percentile of the total time, in ms. */
  p95: number;
  /** The newest request, and the newest broken one, to open in the details. */
  latest: RequestEvent;
  latestBroken: RequestEvent | null;
}

/**
 * Health per endpoint for the requests that finished within `windowMs` of
 * `now` (all of them when `windowMs` is null), busiest first.
 */
export function endpointHealth(
  events: readonly RequestEvent[],
  now: number,
  windowMs: number | null,
  limit = 8,
): EndpointHealth[] {
  const inWindow = events.filter(
    (e) =>
      !isConnectionEvent(e) &&
      (windowMs === null || e.started_at_ms + e.total_ms >= now - windowMs),
  );
  const patterns = pathPatterns(inWindow.map((e) => e.path));
  const groups = new Map<string, RequestEvent[]>();
  for (const e of inWindow) {
    const key = `${e.method} ${patterns.get(e.path) ?? e.path}`;
    const group = groups.get(key);
    if (group) group.push(e);
    else groups.set(key, [e]);
  }
  const rows: EndpointHealth[] = [];
  for (const group of groups.values()) {
    const first = group[0];
    if (!first) continue;
    let ok = 0;
    let broken = 0;
    let failed = 0;
    let latest = first;
    let latestBroken: RequestEvent | null = null;
    const times: number[] = [];
    for (const e of group) {
      const faulty = isFaulty(e);
      const failedHere = e.status === null || e.status >= 500;
      if (faulty) broken += 1;
      if (failedHere) failed += 1;
      if (!faulty && !failedHere) ok += 1;
      times.push(e.total_ms);
      if (e.seq > latest.seq) latest = e;
      if (faulty && (!latestBroken || e.seq > latestBroken.seq)) latestBroken = e;
    }
    times.sort((a, b) => a - b);
    rows.push({
      method: first.method,
      pattern: patterns.get(first.path) ?? first.path,
      requests: group.length,
      ok,
      broken,
      failed,
      healthPct: (ok / group.length) * 100,
      p95: percentile(times, 95),
      latest,
      latestBroken,
    });
  }
  return rows
    .sort((a, b) => b.requests - a.requests || a.pattern.localeCompare(b.pattern))
    .slice(0, limit);
}
