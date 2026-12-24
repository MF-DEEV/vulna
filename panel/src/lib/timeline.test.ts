import { describe, expect, test } from "bun:test";
import type { BlockConfig } from "../bindings/BlockConfig";
import type { Playback } from "../bindings/Playback";
import type { ScenarioConfig } from "../bindings/ScenarioConfig";
import type { Track } from "../bindings/Track";
import {
  activeAt,
  activeLabel,
  addBlock,
  aheadOf,
  copyId,
  cueAt,
  cueList,
  describeBlock,
  endOf,
  formatClock,
  gaps,
  moveBlock,
  nextScenarioId,
  playheadAt,
  resizeBlock,
  scenarioLength,
  secondsToMs,
  ticks,
  viewSpan,
} from "./timeline";

const block = (track: Track, start: number, duration: number): BlockConfig => ({
  track,
  start_ms: start,
  duration_ms: duration,
  path: "**",
  probability: 100,
  module: "offline",
});

const scenario = (...blocks: BlockConfig[]): ScenarioConfig => ({
  id: "s",
  loop: false,
  block: blocks,
});

/** No two blocks on one track overlap. */
function tidy(s: ScenarioConfig): boolean {
  return s.block.every((a, i) =>
    s.block.every(
      (b, j) => i === j || a.track !== b.track || endOf(a) <= b.start_ms || endOf(b) <= a.start_ms,
    ),
  );
}

describe("timeline", () => {
  test("gaps lie between the blocks of a track", () => {
    const s = scenario(
      block("network", 1000, 1000),
      block("network", 3000, 500),
      block("api", 0, 9),
    );
    expect(gaps(s, "network", -1).slice(0, 3)).toEqual([
      [0, 1000],
      [2000, 3000],
      [3500, 86_400_000],
    ]);
    expect(gaps(s, "network", 0)[0]).toEqual([0, 3000]);
  });

  test("a move stops at a neighbour and jumps it when dragged far enough", () => {
    const s = scenario(block("network", 0, 1000), block("network", 3000, 1000));
    expect(moveBlock(s, 0, 2500)?.block[0]?.start_ms).toBe(2000);
    expect(moveBlock(s, 0, 3800)?.block[0]?.start_ms).toBe(4000);
    expect(moveBlock(s, 0, -500)?.block[0]?.start_ms).toBe(0);
    // Onto another track at the same time, or the closest free spot there.
    const other = scenario(block("network", 0, 1000), block("api", 0, 2000));
    expect(moveBlock(other, 0, 0, "api")?.block[0]).toMatchObject({ track: "api", start_ms: 2000 });
  });

  test("resizing stays between neighbours and keeps a minimum length", () => {
    const s = scenario(block("api", 1000, 1000), block("api", 3000, 1000));
    expect(resizeBlock(s, 0, "end", 9000).block[0]?.duration_ms).toBe(2000);
    expect(resizeBlock(s, 0, "end", 0).block[0]?.duration_ms).toBe(100);
    expect(resizeBlock(s, 1, "start", 0).block[1]).toMatchObject({
      start_ms: 2000,
      duration_ms: 2000,
    });
    expect(resizeBlock(s, 1, "start", 3999).block[1]).toMatchObject({
      start_ms: 3900,
      duration_ms: 100,
    });
  });

  test("a block under the minimum never shrinks or pushes into a neighbour", () => {
    const s = scenario(block("api", 0, 1000), block("api", 1000, 50));
    expect(resizeBlock(s, 1, "start", 1200).block[1]).toMatchObject({
      start_ms: 1000,
      duration_ms: 50,
    });
    expect(resizeBlock(s, 1, "end", 900).block[1]?.duration_ms).toBe(50);
    expect(resizeBlock(s, 1, "end", 1300).block[1]?.duration_ms).toBe(300);
  });

  test("edits never make blocks overlap", () => {
    // A fixed pseudo-random walk over moves, resizes and adds.
    let seed = 7;
    const rand = (n: number) => {
      seed = (Math.imul(seed, 1_103_515_245) + 12_345) >>> 0;
      return (seed >>> 8) % n;
    };
    const tracks: Track[] = ["network", "api", "data"];
    let s = scenario();
    for (let step = 0; step < 600; step++) {
      const i = rand(Math.max(1, s.block.length));
      const track = tracks[rand(3)] ?? "network";
      const at = rand(60_000);
      switch (rand(4)) {
        case 0:
          s = addBlock(s, track, at, 100 + rand(8000))?.scenario ?? s;
          break;
        case 1:
          s = moveBlock(s, i, at, rand(2) ? track : undefined) ?? s;
          break;
        default:
          s = resizeBlock(s, i, rand(2) ? "start" : "end", at);
      }
      expect(tidy(s)).toBe(true);
      expect(s.block.every((b) => b.duration_ms >= 100 && b.start_ms >= 0)).toBe(true);
    }
    expect(s.block.length).toBeGreaterThan(10);
  });

  test("a set length grows to fit an edit", () => {
    const s: ScenarioConfig = { ...scenario(block("data", 0, 1000)), length_ms: 2000 };
    expect(moveBlock(s, 0, 1500)?.length_ms).toBe(2500);
    expect(scenarioLength(s)).toBe(2000);
    expect(scenarioLength(scenario(block("data", 500, 700)))).toBe(1200);
  });

  test("a new block uses the track's default module", () => {
    const added = addBlock(scenario(), "api", 1234);
    expect(added?.index).toBe(0);
    expect(added?.scenario.block[0]).toMatchObject({
      track: "api",
      start_ms: 1200,
      module: "error",
    });
    expect(activeAt(added?.scenario ?? scenario(), 1300)).toEqual([0]);
  });

  test("times read and print as people write them", () => {
    expect(formatClock(0)).toBe("0:00");
    expect(formatClock(62_500)).toBe("1:02.5");
    expect(formatClock(3_600_000)).toBe("1:00:00");
    expect(secondsToMs("12.5")).toBe(12_500);
    expect(secondsToMs(" 3 s")).toBe(3000);
    expect(secondsToMs("0,25")).toBe(250);
    expect(secondsToMs("1,5")).toBe(1500);
    // 1.5 s or 1500 s: it can't be told.
    expect(secondsToMs("1,500")).toBeNull();
    expect(secondsToMs("12,000 s")).toBeNull();
    expect(secondsToMs("1.2345")).toBeNull();
    expect(secondsToMs("-1")).toBeNull();
    expect(secondsToMs("1e3")).toBeNull();
  });

  test("the ruler spans a little past the end", () => {
    expect(viewSpan(scenario())).toBe(12_000);
    expect(viewSpan(scenario(block("network", 0, 60_000)))).toBe(70_000);
    expect(ticks(60_000, 8)).toEqual([0, 10_000, 20_000, 30_000, 40_000, 50_000, 60_000]);
  });

  test("the playhead moves on between messages and wraps when looping", () => {
    const playback: Playback = {
      state: "playing",
      scenario: "s",
      position_ms: 900,
      length_ms: 1000,
      loop: true,
      iteration: 0,
      active: [],
      at_ms: 0,
    };
    expect(playheadAt(playback, 100, 300)).toBe(100);
    expect(playheadAt({ ...playback, loop: false }, 100, 300)).toBe(1000);
    expect(playheadAt({ ...playback, state: "paused" }, 100, 300)).toBe(900);
  });

  test("blocks describe themselves", () => {
    expect(describeBlock(block("network", 0, 1))).toBe("Offline");
    expect(
      describeBlock({
        track: "api",
        start_ms: 0,
        duration_ms: 1,
        path: "**",
        probability: 30,
        module: "error",
        status: 429,
      }),
    ).toBe("Error 429 30%");
    expect(describeBlock({ track: "api", start_ms: 0, duration_ms: 1, rules: ["a", "b"] })).toBe(
      "Rack: a, b",
    );
  });

  test("active blocks read as names, or as what they do", () => {
    const s = scenario({ ...block("network", 0, 1), name: "tunnel" }, block("api", 0, 1));
    expect(activeLabel(s, [0, 1])).toBe("tunnel, Offline");
    expect(activeLabel(s, [5])).toBe("");
    expect(activeLabel(undefined, [0, 1])).toBe("2 blocks on");
    expect(activeLabel(undefined, [])).toBe("");
  });

  test("new ids skip the taken ones", () => {
    expect(nextScenarioId(["SCN-01"])).toBe("SCN-02");
    expect(copyId("preset:bad-deploy", [])).toBe("bad-deploy");
    expect(copyId("preset:bad-deploy", ["bad-deploy"])).toBe("bad-deploy-2");
    expect(copyId("mine", ["mine"])).toBe("mine-2");
  });
});

describe("cueList", () => {
  test("lists starts and ends in time order, an end before a start at the same time", () => {
    const s = scenario(
      block("api", 5000, 5000),
      block("network", 0, 5000),
      block("data", 5000, 1000),
    );
    expect(cueList(s)).toEqual([
      { at: 0, index: 1, edge: "start" },
      { at: 5000, index: 1, edge: "end" },
      { at: 5000, index: 0, edge: "start" },
      { at: 5000, index: 2, edge: "start" },
      { at: 6000, index: 2, edge: "end" },
      { at: 10000, index: 0, edge: "end" },
    ]);
  });

  test("an empty scenario has no cues", () => {
    expect(cueList(scenario())).toEqual([]);
  });
});

describe("cueAt", () => {
  const cues = cueList(scenario(block("network", 1000, 2000), block("api", 2000, 3000)));

  test("finds the last cue at or before a moment", () => {
    expect(cueAt(cues, 0)).toBe(-1);
    expect(cueAt(cues, 1000)).toBe(0);
    expect(cueAt(cues, 2500)).toBe(1);
    expect(cueAt(cues, 3000)).toBe(2);
    expect(cueAt(cues, 99_000)).toBe(3);
  });

  test("an empty list has nothing", () => {
    expect(cueAt([], 500)).toBe(-1);
  });
});

describe("aheadOf", () => {
  const at = (at_ms: number): Playback => ({
    state: "playing",
    scenario: "ride",
    position_ms: 0,
    length_ms: 60_000,
    loop: false,
    iteration: 0,
    active: [],
    at_ms,
  });

  test("a seek holds until a message from Vulna's time of the seek or later", () => {
    const sent = { ms: 5000, at: 0, taken: null };
    expect(aheadOf(sent, at(2000))).toBe(true);
    const taken = { ...sent, taken: 1500 };
    expect(aheadOf(taken, at(1400))).toBe(true);
    expect(aheadOf(taken, at(1500))).toBe(false);
    expect(aheadOf(taken, at(1600))).toBe(false);
  });
});
