import { describe, expect, test } from "bun:test";

import { MOODS, mix } from "../src/backdrop.ts";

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

  test("scroll boxes hold the hidden labels inside them", () => {
    expect(css).toMatch(/\.table-scroll \{\n {2}position: relative;/);
  });
});
