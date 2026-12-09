import { type RecordedEvent, type Session, outcome } from "./session.ts";

export interface Stats {
  /** Requests per second of session time. */
  rate: number;
  /** Share of the requests (and reset connections) that broke, 0 to 1. */
  broken: number;
  /** 95th percentile of how long the requests took, in ms; null without any. */
  p95: number | null;
  count: number;
}

/** What happened in the `spanMs` of session time before `at`. */
export function statsAt(events: readonly RecordedEvent[], at: number, spanMs: number): Stats {
  const from = at - spanMs;
  const seen = events.filter((e) => e.t > from && e.t <= at);
  return summarize(seen, Math.min(spanMs, Math.max(at, 1)));
}

export function summarize(events: readonly RecordedEvent[], spanMs: number): Stats {
  const requests = events.filter((e) => !e.reset);
  const finished = requests.filter((e) => !e.cancelled);
  const durations = finished.map((e) => e.ms).sort((a, b) => a - b);
  const broken = events.filter((e) => outcome(e) === "broken").length;
  return {
    rate: spanMs > 0 ? (requests.length * 1000) / spanMs : 0,
    broken: events.length === 0 ? 0 : broken / events.length,
    p95:
      durations.length === 0
        ? null
        : (durations[Math.min(durations.length - 1, Math.ceil(durations.length * 0.95) - 1)] ??
          null),
    count: events.length,
  };
}

/** The scenario block playing at `at`, if any. */
export function blockAt(session: Session, at: number): Session["blocks"][number] | null {
  return session.blocks.find((b) => b.start <= at && at < b.end) ?? null;
}

/** Height of a stick for a request that took `ms`, on a log scale from 0.1 ms to 10 s. */
export function stickHeight(ms: number, plot: number): number {
  const clamped = Math.min(10_000, Math.max(0.1, ms));
  return Math.max(2, ((Math.log10(clamped) + 1) / 5) * plot);
}

export function formatMs(ms: number | null): string {
  if (ms === null) return "-";
  if (ms < 1) return "<1 ms";
  if (ms < 1000) return `${String(Math.round(ms))} ms`;
  return `${(ms / 1000).toFixed(1)} s`;
}

/** What the replayed events add up to. */
export function counts(session: Session): { requests: number; resets: number; broken: number } {
  const requests = session.events.filter((e) => !e.reset);
  return {
    requests: requests.length,
    resets: session.events.length - requests.length,
    broken: requests.filter((e) => outcome(e) === "broken").length,
  };
}

/** A sentence for people who can't see the chart. */
export function describeSession(session: Session): string {
  const n = counts(session);
  const seconds = Math.round(session.lengthMs / 1000);
  const parts = session.blocks.map(
    (b) =>
      `from ${String(Math.round(b.start / 1000))} to ${String(Math.round(b.end / 1000))} seconds, ${b.name}`,
  );
  const requests = n.requests.toLocaleString("en-GB");
  const resets = n.resets.toLocaleString("en-GB");
  return `${requests} requests and ${resets} reset connections over ${String(seconds)} seconds${
    parts.length > 0 ? `, with the scenario playing ${parts.join(", then ")}` : ""
  }. ${n.broken.toLocaleString("en-GB")} requests broke.`;
}
