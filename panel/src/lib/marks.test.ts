import { describe, expect, test } from "bun:test";
import type { Playback } from "../bindings/Playback";
import { addMark } from "./marks";

const pb = (over: Partial<Playback>): Playback => ({
  state: "playing",
  scenario: "ride",
  position_ms: 0,
  length_ms: 10_000,
  loop: false,
  iteration: 0,
  active: [],
  at_ms: 1000,
  ...over,
});
const stopped = pb({ state: "stopped", scenario: null, at_ms: 0 });

describe("scenario marks", () => {
  test("a start, each change of blocks and the stop are marked", () => {
    let marks = addMark([], stopped, pb({ active: [0], at_ms: 1000 }));
    marks = addMark(marks, pb({ active: [0] }), pb({ active: [0, 2], at_ms: 2000 }));
    marks = addMark(
      marks,
      pb({ active: [0, 2] }),
      pb({ active: [], state: "stopped", scenario: null, at_ms: 3000 }),
    );
    expect(marks).toEqual([
      { at_ms: 1000, scenario: "ride", active: [0], started: true, stopped: false },
      { at_ms: 2000, scenario: "ride", active: [0, 2], started: false, stopped: false },
      { at_ms: 3000, scenario: "ride", active: [], started: false, stopped: true },
    ]);
  });

  test("pausing and seeking within the same blocks are not boundaries", () => {
    const before = pb({ active: [1] });
    expect(addMark([], before, pb({ active: [1], state: "paused" }))).toEqual([]);
    expect(addMark([], before, pb({ active: [1], position_ms: 900 }))).toEqual([]);
    expect(addMark([], stopped, stopped)).toEqual([]);
  });

  test("a rename while playing is no new start, and earlier marks follow it", () => {
    const marks = addMark([], stopped, pb({ active: [0], at_ms: 1000 }));
    const renamed = addMark(marks, pb({ active: [0] }), pb({ scenario: "commute", active: [0] }));
    expect(renamed).toEqual([
      { at_ms: 1000, scenario: "commute", active: [0], started: true, stopped: false },
    ]);
    // Another scenario taking over is a start.
    const other = addMark(
      marks,
      pb({ active: [0] }),
      pb({ scenario: "x", length_ms: 5, active: [] }),
    );
    expect(other.at(-1)).toMatchObject({ scenario: "x", started: true });
  });

  test("old marks fall out of the window", () => {
    const marks = addMark([], stopped, pb({ active: [0], at_ms: 1000 }));
    const later = addMark(marks, pb({ active: [0] }), pb({ active: [1], at_ms: 90_000 }));
    expect(later.map((m) => m.at_ms)).toEqual([90_000]);
  });
});
