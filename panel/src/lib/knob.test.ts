import { describe, expect, test } from "bun:test";
import { angleFraction } from "./knob";

describe("angleFraction", () => {
  test("follows the 270° sweep from bottom left, clockwise", () => {
    expect(angleFraction(-1, 1)).toBeCloseTo(0);
    expect(angleFraction(-1, 0)).toBeCloseTo(45 / 270);
    expect(angleFraction(0, -1)).toBeCloseTo(0.5);
    expect(angleFraction(1, 0)).toBeCloseTo(225 / 270);
    expect(angleFraction(1, 1)).toBeCloseTo(1);
  });

  test("the gap at the bottom goes to the nearer end", () => {
    expect(angleFraction(-0.3, 1)).toBe(0);
    expect(angleFraction(0.3, 1)).toBe(1);
  });
});
