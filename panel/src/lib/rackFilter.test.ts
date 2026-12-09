import { describe, expect, test } from "bun:test";
import { inFilter, shownIds } from "./rackFilter";

const rules = [
  { id: "a", enabled: true },
  { id: "b", enabled: false },
  { id: "c", enabled: true },
];

describe("inFilter", () => {
  test("All takes everything, On and Off go by the switch", () => {
    expect(inFilter({ enabled: false }, "all")).toBe(true);
    expect(inFilter({ enabled: true }, "on")).toBe(true);
    expect(inFilter({ enabled: false }, "on")).toBe(false);
    expect(inFilter({ enabled: false }, "off")).toBe(true);
    expect(inFilter({ enabled: true }, "off")).toBe(false);
  });
});

describe("shownIds", () => {
  test("a fresh filter lists what matches, in the Rack's order", () => {
    expect(shownIds(rules, "all", null)).toEqual(["a", "b", "c"]);
    expect(shownIds(rules, "on", null)).toEqual(["a", "c"]);
    expect(shownIds(rules, "off", null)).toEqual(["b"]);
  });

  test("a module switched under the same filter stays", () => {
    const switched = [
      { id: "a", enabled: false },
      { id: "b", enabled: false },
      { id: "c", enabled: true },
    ];
    expect(shownIds(switched, "on", new Set(["a", "c"]))).toEqual(["a", "c"]);
    // Changing the filter lets it go.
    expect(shownIds(switched, "on", null)).toEqual(["c"]);
  });

  test("removed modules go even if they were kept, and new ones follow the filter", () => {
    const next = [
      { id: "c", enabled: true },
      { id: "d", enabled: false },
      { id: "e", enabled: true },
    ];
    expect(shownIds(next, "on", new Set(["a", "c"]))).toEqual(["c", "e"]);
    expect(shownIds(next, "off", new Set(["b"]))).toEqual(["d"]);
  });

  test("an empty rack lists nothing", () => {
    expect(shownIds([], "all", null)).toEqual([]);
    expect(shownIds([], "on", new Set(["a"]))).toEqual([]);
  });
});
