import { describe, expect, test } from "bun:test";
import type { AppliedModule } from "../bindings/AppliedModule";
import { columns } from "./columns";
import { testApplied, testEvent } from "./testing";

const error = testApplied();
const at = (started_at_ms: number, total_ms: number, applied: AppliedModule[] = []) =>
  testEvent({ started_at_ms, total_ms, applied });
const height = (e: { total_ms: number }) => e.total_ms;

describe("columns", () => {
  test("counts requests per slice and keeps the slowest of each kind", () => {
    const events = [at(1000, 20), at(1099, 80), at(1050, 5, [error]), at(1300, 40)];
    expect(columns(events, 100, height)).toEqual([
      { atMs: 1050, passed: 2, broken: 1, passedMs: 80, brokenMs: 5 },
      { atMs: 1350, passed: 1, broken: 0, passedMs: 40, brokenMs: 0 },
    ]);
  });

  test("slices stay put when older requests leave the chart", () => {
    const late = [at(1450, 10), at(1499, 30)];
    expect(columns([at(1010, 1), ...late], 100, height).at(-1)).toEqual(
      columns(late, 100, height)[0],
    );
  });

  test("nothing in, nothing out", () => {
    expect(columns([], 100, height)).toEqual([]);
  });
});
