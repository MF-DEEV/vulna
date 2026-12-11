import { describe, expect, test } from "bun:test";

import { ACTS, ROUND, actLength, stepAt, stillStep, type ModuleId } from "../src/flow.ts";
import { splitFigure } from "../src/motion.ts";

const page = await Bun.file(new URL("../src/page.html", import.meta.url)).text();

describe("the hero illustration", () => {
  test("finds the beat a moment falls in", () => {
    const act = [{ ms: 100 }, { ms: 300 }, { ms: 50 }];
    expect(stepAt(act, 0)).toEqual({ index: 0, progress: 0 });
    expect(stepAt(act, 250)).toEqual({ index: 1, progress: 0.5 });
    expect(stepAt(act, 449).index).toBe(2);
    expect(stepAt(act, 450)).toEqual({ index: 3, progress: 0 });
    expect(actLength(act)).toBe(450);
  });

  test("every module's act starts at the phone and ends with the phone showing something", () => {
    for (const [id, act] of Object.entries(ACTS)) {
      expect(act[0]?.move?.from, id).toBe("app");
      expect(act.at(-1)?.app, id).toBeDefined();
      expect(act.at(-1)?.app, id).not.toBe("loading");
      for (const step of act) expect(step.ms, id).toBeGreaterThan(0);
    }
  });

  test("every module but the plain round trip says when it acts", () => {
    for (const [id, act] of Object.entries(ACTS)) {
      if (id === "pass") continue;
      expect(
        act.some((s) => s.chip === true),
        id,
      ).toBe(true);
      expect(stillStep(act), id).toBe(act.findIndex((s) => s.chip === true));
    }
  });

  test("broken answers end on an error, corrupted ones on bad data", () => {
    const ends = (id: ModuleId) => ACTS[id].at(-1)?.app;
    expect(ends("pass")).toBe("ok");
    expect(ends("latency")).toBe("ok");
    expect(ends("error")).toBe("error");
    expect(ends("timeout")).toBe("timeout");
    expect(ends("drop")).toBe("noanswer");
    expect(ends("offline")).toBe("offline");
    expect(ends("mutate")).toBe("mutated");
  });

  test("the round plays each module once, and the page has a button for each", () => {
    expect(new Set(ROUND).size).toBe(ROUND.length);
    expect([...ROUND].sort() as string[]).toEqual(Object.keys(ACTS).sort());
    for (const id of ROUND.filter((m) => m !== "pass")) {
      expect(page).toContain(`data-module="${id}"`);
    }
  });

  test("the phone has a message for every way an answer can fail", () => {
    for (const msg of ["error", "timeout", "noanswer", "offline"]) {
      expect(page).toContain(`data-msg="${msg}"`);
    }
  });
});

describe("counting figures", () => {
  test("splits a report cell into its number and unit", () => {
    expect(splitFigure("1868")).toEqual({ value: 1868, decimals: 0, unit: "" });
    expect(splitFigure("0.3 ms")).toEqual({ value: 0.3, decimals: 1, unit: " ms" });
    expect(splitFigure(" 2.2 s ")).toEqual({ value: 2.2, decimals: 1, unit: " s" });
    expect(splitFigure("n/a")).toBeNull();
  });
});
