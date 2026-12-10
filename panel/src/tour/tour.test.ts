import { describe, expect, test } from "bun:test";
import { aimAt, easeInOut, moved, placeCard, SHEET_BELOW, spotlight, travelMs } from "./geometry";
import { OFF, reduce, watching, type StepInfo, type TourEvent, type TourState } from "./machine";
import { autoStart, parseSaved } from "./persist";
import {
  anyRuleOn,
  bodyOf,
  CHAPTERS,
  DEMO_RULE,
  ruleToEnable,
  STEPS,
  stepsFor,
  TUNNEL,
  type TourSnapshot,
} from "./steps";

const snapshot = (over: Partial<TourSnapshot> = {}): TourSnapshot => ({
  online: true,
  demo: true,
  armed: false,
  rules: [{ id: DEMO_RULE, enabled: false }],
  view: "monitor",
  picked: false,
  pickKey: null,
  pickedBroken: false,
  chromium: true,
  browser: "stopped",
  frontend: true,
  playing: null,
  ...over,
});

describe("steps", () => {
  test("cover the four chapters in order, with unique ids", () => {
    const ids = STEPS.map((s) => s.id);
    expect(new Set(ids).size).toBe(ids.length);
    const chapters = [...new Set(STEPS.map((s) => s.chapter))];
    expect(chapters).toEqual(CHAPTERS.map((c) => c.id));
  });

  test("Show me opens a step's view first, so it works after Back", () => {
    const withView = STEPS.filter((s) => s.view);
    expect(withView.map((s) => s.id)).toEqual([
      "rule",
      "sphere",
      "inspect",
      "device",
      "rewind",
      "scenario",
    ]);
    for (const step of withView) {
      const first = step.show?.[0];
      const opens = first?.kind === "click" ? [first.target, first.fallback] : [];
      expect(opens, step.id).toEqual([`#tab-${step.view ?? ""}`, `show-${step.view ?? ""}`]);
    }
  });

  test("every step that does something has a check and a target", () => {
    for (const step of STEPS.filter((s) => s.show)) {
      expect(step.done, step.id).toBeDefined();
      expect(step.target?.length, step.id).toBeGreaterThan(0);
      expect(step.show?.at(-1)?.kind === "settle" || step.id === "sphere", step.id).toBe(true);
    }
  });

  test("the checks follow the panel's state", () => {
    const check = (id: string, now: Partial<TourSnapshot>, entry: Partial<TourSnapshot> = {}) =>
      STEPS.find((s) => s.id === id)?.done?.(snapshot(now), snapshot(entry));
    expect(check("arm", {})).toBe(false);
    expect(check("arm", { armed: true })).toBe(true);
    expect(check("rule", { rules: [{ id: "x", enabled: true }] })).toBe(true);
    expect(check("inspect", { picked: true, pickKey: 4 })).toBe(true);
    expect(check("inspect", { picked: true, pickKey: 4, view: "rack" })).toBe(false);
    expect(
      check("inspect", { picked: true, pickKey: 4 }, { picked: true, pickKey: 4 }),
      "a pick from before the step doesn't count",
    ).toBe(false);
    expect(check("rewind", { view: "device", picked: true, pickKey: 9 }, { pickKey: 4 })).toBe(
      true,
    );
    expect(check("rewind", { view: "device", picked: true, pickKey: 4 }, { pickKey: 4 })).toBe(
      false,
    );
    expect(check("device", { view: "device" })).toBe(false);
    expect(check("device", { view: "device", browser: "running" })).toBe(true);
    expect(check("device", { view: "device", chromium: false }), "no Chromium").toBe(true);
    expect(check("scenario", { playing: TUNNEL })).toBe(true);
    expect(check("scenario", { playing: "preset:black-friday" })).toBe(false);
  });

  test("leave out the Device view without a frontend", () => {
    expect(stepsFor(snapshot()).map((s) => s.id)).toContain("device");
    const ids = stepsFor(snapshot({ frontend: false })).map((s) => s.id);
    expect(ids).not.toContain("device");
    expect(ids).not.toContain("rewind");
    expect(ids).toContain("scenario");
  });

  test("pick the demo's rule, else the first", () => {
    expect(ruleToEnable(snapshot())).toBe(DEMO_RULE);
    expect(ruleToEnable(snapshot({ rules: [{ id: "slow", enabled: false }] }))).toBe("slow");
    expect(ruleToEnable(snapshot({ rules: [] }))).toBeNull();
    expect(anyRuleOn(snapshot())).toBe(false);
  });

  test("speak to the demo under --demo", () => {
    const welcome = STEPS[0];
    if (!welcome) throw new Error("no steps");
    expect(bodyOf(welcome, true)).toContain("demo app");
    expect(bodyOf(welcome, false)).not.toContain("demo app");
  });

  test("have no long dashes in what they say", () => {
    for (const step of STEPS) {
      for (const text of [step.title, step.body, step.demoBody ?? "", step.doneText ?? ""]) {
        expect(text, step.id).not.toMatch(/[\u2013\u2014]/);
      }
    }
  });
});

describe("machine", () => {
  const steps: StepInfo[] = [{ actionable: false }, { actionable: true }, { actionable: true }];
  const run = (events: TourEvent[], from: TourState = OFF) =>
    events.reduce((state, event) => reduce(state, event, steps), from);

  test("starts on the first step, or where it is told", () => {
    expect(run([{ type: "start" }])).toEqual({ status: "on", index: 0, phase: "done" });
    expect(run([{ type: "start", at: 1 }])).toEqual({ status: "on", index: 1, phase: "intro" });
    expect(run([{ type: "start", at: 99 }])).toEqual({ status: "on", index: 2, phase: "intro" });
    expect(reduce(OFF, { type: "start" }, [])).toEqual({ status: "finished" });
  });

  test("shows, waits and finishes a step", () => {
    const at1 = run([{ type: "start", at: 1 }]);
    expect(run([{ type: "show" }], at1)).toMatchObject({ phase: "showing" });
    expect(run([{ type: "show" }, { type: "met" }], at1)).toMatchObject({ phase: "done" });
    expect(run([{ type: "show" }, { type: "stalled" }], at1)).toMatchObject({
      phase: "waiting",
    });
    expect(run([{ type: "try" }], at1)).toMatchObject({ phase: "waiting" });
    expect(run([{ type: "try" }, { type: "show" }], at1)).toMatchObject({ phase: "showing" });
    expect(run([{ type: "met" }], at1), "done before asking").toMatchObject({ phase: "done" });
  });

  test("doesn't move while the cursor works", () => {
    const showing = run([{ type: "start", at: 1 }, { type: "show" }]);
    expect(run([{ type: "next" }], showing)).toBe(showing);
    expect(run([{ type: "back" }], showing)).toBe(showing);
    expect(run([{ type: "skip" }], showing)).toEqual({ status: "skipped" });
  });

  test("goes forward and back, and ends after the last step", () => {
    const first = run([{ type: "start" }]);
    expect(run([{ type: "back" }], first)).toBe(first);
    expect(run([{ type: "next" }], first)).toEqual({ status: "on", index: 1, phase: "intro" });
    expect(run([{ type: "next" }, { type: "next" }, { type: "back" }], first)).toEqual({
      status: "on",
      index: 1,
      phase: "intro",
    });
    expect(run([{ type: "next" }, { type: "next" }, { type: "next" }], first)).toEqual({
      status: "finished",
    });
    expect(run([{ type: "finish" }], first)).toEqual({ status: "finished" });
  });

  test("ignores everything but start once off", () => {
    for (const type of ["next", "back", "show", "try", "met", "skip"] as const) {
      expect(reduce(OFF, { type }, steps)).toBe(OFF);
    }
    expect(run([{ type: "start" }], { status: "finished" })).toMatchObject({ status: "on" });
  });

  test("watches a step's check until it is done", () => {
    expect(watching(OFF)).toBe(false);
    expect(watching({ status: "on", index: 1, phase: "intro" })).toBe(true);
    expect(watching({ status: "on", index: 1, phase: "waiting" })).toBe(true);
    expect(watching({ status: "on", index: 1, phase: "done" })).toBe(false);
  });
});

describe("persistence", () => {
  test("reads what it wrote and shrugs at anything else", () => {
    expect(parseSaved(null)).toBeNull();
    expect(parseSaved("{")).toBeNull();
    expect(parseSaved("[]")).toBeNull();
    expect(parseSaved('{"status":"running"}')).toBeNull();
    expect(parseSaved('{"status":"finished"}')).toEqual({ status: "finished" });
    expect(parseSaved('{"status":"skipped","demo":true}')).toEqual({
      status: "skipped",
      demo: true,
    });
    expect(parseSaved('{"status":"running","step":"arm"}')).toEqual({
      status: "running",
      step: "arm",
      before: null,
    });
    const before = { armed: false, rules: [], playing: null, browser: true };
    expect(parseSaved(JSON.stringify({ status: "running", step: "rule", before }))).toMatchObject({
      before,
    });
  });

  test("starts on a first visit, resumes after a reload, and waits once done", () => {
    expect(autoStart(null, false)).toEqual({ at: null });
    expect(autoStart({ status: "running", step: "arm", before: null }, false)).toEqual({
      at: "arm",
    });
    expect(autoStart({ status: "finished" }, false)).toBeNull();
    expect(autoStart({ status: "finished" }, true)).toBeNull();
    expect(autoStart({ status: "skipped", demo: false }, false)).toBeNull();
  });

  test("under --demo, starts again until it has been finished or skipped there", () => {
    expect(autoStart({ status: "skipped", demo: false }, true)).toEqual({ at: null });
    expect(autoStart({ status: "skipped", demo: true }, true)).toBeNull();
  });
});

describe("geometry", () => {
  const viewport = { width: 1440, height: 900 };
  const card = { width: 360, height: 260 };

  test("keeps the spotlight on screen", () => {
    expect(spotlight({ x: 100, y: 100, width: 50, height: 20 }, viewport, 6)).toEqual({
      x: 94,
      y: 94,
      width: 62,
      height: 32,
    });
    const edge = spotlight({ x: 0, y: 0, width: 1440, height: 64 }, viewport, 6);
    expect(edge.x).toBe(2);
    expect(edge.x + edge.width).toBe(1438);
  });

  test("puts the card beside the target without covering it", () => {
    const left = placeCard({ x: 40, y: 100, width: 200, height: 40 }, card, viewport);
    expect(left.side).toBe("right");
    expect(left.x).toBeGreaterThanOrEqual(256);
    const right = placeCard({ x: 1300, y: 10, width: 120, height: 44 }, card, viewport);
    expect(right.side).toBe("left");
    expect(right.x + card.width).toBeLessThanOrEqual(1300 - 16);
    expect(right.y).toBeGreaterThanOrEqual(16);
    const wide = placeCard({ x: 0, y: 80, width: 1440, height: 200 }, card, viewport);
    expect(wide.side).toBe("below");
    expect(wide.y).toBe(296);
    expect(placeCard(null, card, viewport).side).toBe("center");
    const huge = placeCard({ x: 0, y: 0, width: 1440, height: 900 }, card, viewport);
    expect(huge.side).toBe("center");
  });

  test("is a sheet on a narrow screen, away from the target", () => {
    const phone = { width: 400, height: 860 };
    const sheet = { width: 368, height: 300 };
    expect(SHEET_BELOW).toBeGreaterThan(phone.width);
    const top = placeCard({ x: 10, y: 10, width: 100, height: 40 }, sheet, phone);
    expect(top).toEqual({ x: 16, y: 860 - 300 - 16, side: "sheet-bottom" });
    const low = placeCard({ x: 10, y: 700, width: 100, height: 40 }, sheet, phone);
    expect(low).toEqual({ x: 16, y: 16, side: "sheet-top" });
    // In the middle with room above only: above it goes.
    const middle = placeCard({ x: 10, y: 380, width: 380, height: 200 }, sheet, phone);
    expect(middle.side).toBe("sheet-top");
    // Room nowhere: the roomier side.
    const tall = placeCard({ x: 10, y: 100, width: 380, height: 600 }, sheet, phone);
    expect(tall.side).toBe("sheet-bottom");
    expect(placeCard(null, sheet, phone).side).toBe("sheet-bottom");
  });

  test("aims the cursor at the target and times the trip by distance", () => {
    expect(aimAt({ x: 100, y: 200, width: 40, height: 20 })).toEqual({ x: 120, y: 211 });
    const near = travelMs({ x: 0, y: 0 }, { x: 10, y: 0 });
    const far = travelMs({ x: 0, y: 0 }, { x: 1200, y: 800 });
    expect(near).toBe(380);
    expect(far).toBe(950);
    expect(travelMs({ x: 0, y: 0 }, { x: 600, y: 0 })).toBeGreaterThan(near);
  });

  test("eases in and out", () => {
    expect(easeInOut(0)).toBe(0);
    expect(easeInOut(1)).toBe(1);
    expect(easeInOut(0.5)).toBeCloseTo(0.5);
    expect(easeInOut(0.1)).toBeLessThan(0.1);
    expect(easeInOut(0.9)).toBeGreaterThan(0.9);
  });

  test("notices a target that moved", () => {
    const a = { x: 0, y: 0, width: 10, height: 10 };
    expect(moved(a, { ...a, x: 1 })).toBe(false);
    expect(moved(a, { ...a, y: 4 })).toBe(true);
    expect(moved(null, a)).toBe(true);
    expect(moved(null, null)).toBe(false);
  });
});
