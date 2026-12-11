import { describe, expect, test } from "bun:test";

import { MOODS, curveLength, mix, onCurve } from "../src/backdrop.ts";

const page = await Bun.file(new URL("../src/page.html", import.meta.url)).text();
const css = await Bun.file(new URL("../src/styles/site.css", import.meta.url)).text();

describe("the background", () => {
  test("mixes colours part of the way", () => {
    expect(mix([0, 0, 0], [100, 200, 50], 0)).toEqual([0, 0, 0]);
    expect(mix([0, 0, 0], [100, 200, 50], 0.5)).toEqual([50, 100, 25]);
    expect(mix([10, 20, 30], [100, 200, 50], 1)).toEqual([100, 200, 50]);
  });

  test("has a mood for every section of the page, and only for those", () => {
    const ids = [...page.matchAll(/<section class="[^"]*" id="([a-z]+)"/g)].map((m) => m[1]);
    expect(ids.length).toBeGreaterThan(5);
    expect(Object.keys(MOODS).sort()).toEqual([...ids].sort() as string[]);
    for (const mood of Object.values(MOODS)) {
      expect(mood.light).toBeGreaterThan(0);
      expect(mood.light).toBeLessThanOrEqual(1);
    }
  });

  test("sits behind the page, and the page has no background of its own to hide it", () => {
    expect(page).toContain('<div class="backdrop" data-backdrop aria-hidden="true">');
    expect(css).toMatch(/\.backdrop \{[^}]*position: fixed;[^}]*z-index: -1;/);
    expect(css).toMatch(/body \{\n {2}margin: 0;\n {2}overflow-x: clip;\n\}/);
  });

  test("meteors fly on curves: through the ends, bent towards the middle point", () => {
    const a = { x: 0, y: 0 };
    const c = { x: 50, y: 100 };
    const b = { x: 100, y: 0 };
    expect(onCurve(a, c, b, 0)).toEqual(a);
    expect(onCurve(a, c, b, 1)).toEqual(b);
    expect(onCurve(a, c, b, 0.5)).toEqual({ x: 50, y: 50 });
    // Longer than the straight line, shorter than the way through the bend.
    const len = curveLength(a, c, b);
    expect(len).toBeGreaterThan(100);
    expect(len).toBeLessThan(2 * Math.hypot(50, 100));
    expect(curveLength(a, { x: 50, y: 0 }, b)).toBeCloseTo(100, 5);
  });

  test("scroll boxes hold the hidden labels inside them", () => {
    expect(css).toMatch(/\.table-scroll \{\n {2}position: relative;/);
  });
});
