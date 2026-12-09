import type { AppliedModule } from "../bindings/AppliedModule";
import type { RequestEvent } from "../bindings/RequestEvent";

/** A module fired on the request. */
export const isBroken = (e: RequestEvent): boolean => e.applied.length > 0;

/**
 * The app did not get a whole response: a module fired, or the body broke off
 * on its way. The log highlights these and lists them under "Broken only".
 */
export const isFaulty = (e: RequestEvent): boolean => isBroken(e) || e.body?.state === "failed";

/** A connection an Offline rule reset as a whole, logged without a request. */
export const isConnectionEvent = (e: RequestEvent): boolean => e.connection !== null;

/** Text label for one fired module, e.g. `+1200ms` or `500 injected`. */
export function moduleTag(a: AppliedModule): string {
  return a.module === "error" ? `${a.tag} injected` : a.tag;
}

/** `body cut off` or `client left` when the response body did not arrive in full. */
export function bodyLabel(e: RequestEvent): string | null {
  if (e.body?.state === "failed") return "body cut off";
  if (e.body?.state === "abandoned") return "client left";
  return null;
}

/** Text label for the log's chaos column. Never empty for a broken request. */
export function chaosLabel(e: RequestEvent): string {
  // A Drop rule's own tag already says the body was cut.
  const body = e.applied.some((a) => a.module === "drop") ? null : bodyLabel(e);
  if (e.applied.length > 0)
    return [...e.applied.map(moduleTag), ...(body ? [body] : [])].join(" · ");
  if (e.status === null) return "client left";
  if (e.upstream_status === null) return "upstream down";
  return body ?? "passed";
}

export const statusText = (e: RequestEvent): string =>
  e.status === null ? "---" : String(e.status);

/** The upstream status when a module replaced it, otherwise `null`. */
export function replacedStatus(e: RequestEvent): number | null {
  return e.upstream_status !== null && e.status !== null && e.upstream_status !== e.status
    ? e.upstream_status
    : null;
}

export function formatMs(ms: number): string {
  if (!Number.isFinite(ms)) return "n/a";
  if (ms >= 9_999.5) return `${(ms / 1000).toFixed(1)} s`;
  if (ms >= 1 || ms === 0) return `${String(Math.round(ms))} ms`;
  return "<1 ms";
}

const pad = (n: number, width = 2) => String(n).padStart(width, "0");

/** `14:02:11.381` in local time. */
export function formatClock(unixMs: number): string {
  const d = new Date(unixMs);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}.${pad(d.getMilliseconds(), 3)}`;
}

/** `GET /api/feed`, or `every request` for `**` without a method. */
export function ruleTarget(path: string, method: string | null | undefined): string {
  const where = path === "**" ? "every request" : path;
  return method ? `${method} ${where}` : where;
}

export function describeRule(a: AppliedModule): string {
  const odds = a.probability >= 100 ? "every time" : `${formatPercent(a.probability)} of the time`;
  return `${a.module} on ${ruleTarget(a.path, a.method)}, fires ${odds}`;
}

/** One decimal at most, without rounding to the misleading 0% or 100%. */
export function formatPercent(p: number): string {
  if (Number.isInteger(p)) return `${String(p)}%`;
  if (p < 0.1) return "<0.1%";
  if (p > 99.9) return ">99.9%";
  return `${p.toFixed(1)}%`;
}

/** Average rate of `bytes` over `ms`, e.g. `≈ 812 kbps`; `null` when too short to tell. */
export function throughputLabel(bytes: number, ms: number): string | null {
  if (bytes <= 0 || ms < 50) return null;
  const kbps = (bytes * 8) / ms;
  return kbps >= 1000 ? `≈ ${(kbps / 1000).toFixed(1)} Mbps` : `≈ ${String(Math.round(kbps))} kbps`;
}
