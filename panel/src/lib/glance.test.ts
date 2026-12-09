import { describe, expect, test } from "bun:test";
import { computeGlance, rateBuckets, trendOf, type Sample } from "./metrics";

const s = (end: number, over: Partial<Sample> = {}): Sample => ({
  end,
  total: 10,
  hit: false,
  serverError: false,
  ...over,
});

describe("trendOf", () => {
  test("up, down or flat beyond the tolerance", () => {
    expect(trendOf(5, 3)).toBe("up");
    expect(trendOf(3, 5)).toBe("down");
    expect(trendOf(5, 5)).toBe("flat");
    expect(trendOf(5.3, 5, 0.5)).toBe("flat");
  });
});

describe("computeGlance", () => {
  test("adds the 10 s before the readouts' window", () => {
    const now = 100_000;
    const samples = [
      // the 10 s before
      s(now - 15_000, { hit: true }),
      s(now - 12_000),
      s(now - 11_000, { serverError: true }),
      // the last 10 s
      s(now - 5_000, { hit: true }),
      s(now - 4_000, { hit: true, serverError: true }),
      s(now - 1_000),
      s(now - 500),
    ];
    const g = computeGlance(samples, now);
    expect(g.rps).toBe(0.4);
    expect(g.hits).toBe(2);
    expect(g.hitPct).toBe(50);
    expect(g.recentServerErrors).toBe(1);
    expect(g.serverErrors).toBe(2);
    expect(g.before.rps).toBeCloseTo(0.3);
    expect(g.before.hits).toBe(1);
    expect(g.before.hitPct).toBeCloseTo(33.33, 1);
    expect(g.before.serverErrors).toBe(1);
  });

  test("an empty window is all zeros", () => {
    const g = computeGlance([], 0);
    expect(g.before).toEqual({ rps: 0, hitPct: 0, hits: 0, serverErrors: 0 });
  });
});

describe("rateBuckets", () => {
  test("requests a second per slice, oldest first", () => {
    const now = 60_000;
    const samples = [s(now - 100), s(now - 200), s(now - 4_999), s(now - 5_000), s(now - 59_000)];
    const buckets = rateBuckets(samples, now);
    expect(buckets).toHaveLength(12);
    expect(buckets[11]).toBeCloseTo(3 / 5);
    expect(buckets[10]).toBeCloseTo(1 / 5);
    expect(buckets[0]).toBeCloseTo(1 / 5);
    expect(buckets.slice(1, 10).every((b) => b === 0)).toBe(true);
  });

  test("no buckets for a zero or negative size; a ragged window still counts its oldest slice", () => {
    expect(rateBuckets([s(0)], 1000, 60_000, 0)).toEqual([]);
    expect(rateBuckets([s(0)], 1000, -5, 1000)).toEqual([]);
    expect(rateBuckets([s(7000 - 6500)], 7000, 7000, 5000)).toEqual([1 / 5, 0]);
  });

  test("ignores samples outside the window and counts future ones as now", () => {
    const buckets = rateBuckets([s(0), s(70_000)], 60_000, 60_000, 30_000);
    expect(buckets).toEqual([0, 1 / 30]);
  });
});
