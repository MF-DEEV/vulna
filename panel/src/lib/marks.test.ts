import { describe, expect, test } from "bun:test";
import { addMark, markLabel, type Snapshot } from "./marks";

const snap = (over: Partial<Snapshot>): Snapshot => ({
  scenario: "ride",
  name: "Ride",
  state: "playing",
  on: "",
  at_ms: 1000,
  ...over,
});
const stopped = snap({ scenario: null, name: "", state: "stopped", at_ms: 0 });

describe("scenario marks", () => {
  test("a start, each change of blocks and the stop are marked", () => {
    let marks = addMark([], stopped, snap({ on: "tunnel", at_ms: 1000 }));
    marks = addMark(marks, snap({ on: "tunnel" }), snap({ on: "tunnel, 3G", at_ms: 2000 }));
    marks = addMark(marks, snap({ on: "tunnel, 3G" }), { ...stopped, at_ms: 3000 });
    expect(marks.map(markLabel)).toEqual(["Ride started: tunnel", "tunnel, 3G", "Ride stopped"]);
  });

  test("pauses, seeks within the same blocks and renumbering edits are not boundaries", () => {
    const before = snap({ on: "slow" });
    expect(addMark([], before, snap({ on: "slow", state: "paused" }))).toEqual([]);
    expect(addMark([], before, snap({ on: "slow", at_ms: 5000 }))).toEqual([]);
    expect(addMark([], stopped, stopped)).toEqual([]);
  });

  test("a rename while playing is no new start, and earlier marks follow it", () => {
    const marks = addMark([], stopped, snap({ on: "tunnel" }));
    const renamed = addMark(
      marks,
      snap({ on: "tunnel" }),
      snap({ scenario: "commute", name: "Commute", on: "tunnel" }),
    );
    expect(renamed).toMatchObject([{ scenario: "commute", name: "Commute", started: true }]);
    const other = addMark(marks, snap({ on: "tunnel" }), snap({ scenario: "x", name: "X" }));
    expect(other.at(-1)).toMatchObject({ scenario: "x", started: true });
  });

  test("old marks fall out of the window", () => {
    const marks = addMark([], stopped, snap({ on: "a", at_ms: 1000 }));
    const later = addMark(marks, snap({ on: "a" }), snap({ on: "b", at_ms: 90_000 }));
    expect(later.map((m) => m.at_ms)).toEqual([90_000]);
  });
});
