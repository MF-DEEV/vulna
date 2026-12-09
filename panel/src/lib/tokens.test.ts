import { describe, expect, test } from "bun:test";
import { parseHex } from "./tokens";

describe("parseHex", () => {
  test("reads #rrggbb and #rgb as 0..1 channels", () => {
    expect(parseHex("#ff0000")).toEqual([1, 0, 0]);
    expect(parseHex(" #0f0 ")).toEqual([0, 1, 0]);
    expect(parseHex("72e6ee")?.map((c) => Math.round(c * 255))).toEqual([0x72, 0xe6, 0xee]);
  });
  test("anything else is null", () => {
    expect(parseHex("rgb(1 2 3)")).toBeNull();
    expect(parseHex("#12345")).toBeNull();
    expect(parseHex("")).toBeNull();
  });
});
