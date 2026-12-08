import { describe, expect, test } from "bun:test";
import type { CapturedBody } from "../bindings/CapturedBody";
import { bodyLines, describeBody, diffLines, firstChangedLine, formatBytes } from "./diff";

const body = (over: Partial<CapturedBody> = {}): CapturedBody => ({
  size: 10,
  kept: 10,
  state: "complete",
  error: null,
  encoding: null,
  decoded: false,
  text: "",
  base64: null,
  partial: false,
  note: null,
  ...over,
});

const kinds = (lines: { kind: string }[]) => lines.map((l) => l.kind[0]).join("");

describe("diffLines", () => {
  test("identical input has no changes", () => {
    const d = diffLines(["a", "b"], ["a", "b"]);
    expect(d.changed).toBe(0);
    expect(kinds(d.left)).toBe("ss");
  });

  test("marks a changed line on both sides", () => {
    const d = diffLines(
      ["{", '  "name": "Ola",', '  "id": 1', "}"],
      ["{", '  "name": null,', '  "id": 1', "}"],
    );
    expect(kinds(d.left)).toBe("srss");
    expect(kinds(d.right)).toBe("sass");
    expect(d.changed).toBe(2);
  });

  test("insertions and deletions in the middle keep the rest aligned", () => {
    const d = diffLines(["a", "b", "c", "d", "e"], ["a", "c", "x", "d", "e"]);
    expect(kinds(d.left)).toBe("srsss");
    expect(kinds(d.right)).toBe("ssass");
  });

  test("a replaced body is all changed", () => {
    const d = diffLines(["ok"], ["{", '  "error": "boom"', "}"]);
    expect(d.changed).toBe(4);
    expect(diffLines([], ["x"]).right[0]?.kind).toBe("added");
  });

  test("huge inputs fall back to one changed block", () => {
    const a = Array.from({ length: 3000 }, (_, i) => `a${String(i)}`);
    const b = Array.from({ length: 3000 }, (_, i) => `b${String(i)}`);
    const d = diffLines(["head", ...a, "tail"], ["head", ...b, "tail"]);
    expect(d.changed).toBe(6000);
    expect(d.left[0]?.kind).toBe("same");
    expect(d.right.at(-1)?.kind).toBe("same");
  });
});

describe("bodyLines", () => {
  test("re-indents complete JSON", () => {
    expect(bodyLines(body({ text: '{"a":1,"b":[true]}' }))).toEqual([
      "{",
      '  "a": 1,',
      '  "b": [',
      "    true",
      "  ]",
      "}",
    ]);
  });

  test("leaves partial and non-JSON bodies alone", () => {
    expect(bodyLines(body({ text: '{"a":1', partial: true }))).toEqual(['{"a":1']);
    expect(bodyLines(body({ text: "line 1\r\nline 2" }))).toEqual(["line 1", "line 2"]);
    expect(bodyLines(body({ text: "" }))).toEqual([]);
  });

  test("binary bodies are compared as base64", () => {
    expect(bodyLines(body({ text: null, base64: "AAE=", kept: 2 }))).toEqual([
      "(binary, 2 B, as base64)",
      "AAE=",
    ]);
    const a = bodyLines(body({ text: null, base64: "AAE=", kept: 2 }));
    const b = bodyLines(body({ text: null, base64: "AAI=", kept: 2 }));
    expect(diffLines(a, b).changed).toBe(2);
  });

  test("JSON that would change in a JavaScript round trip is left as sent", () => {
    for (const text of ['{"a":1.0}', '{"a":1e400}', '{"a":1,"a":2}', '{"s":"\\u00e9"}']) {
      expect(bodyLines(body({ text }))).toEqual([text]);
    }
    expect(bodyLines(body({ text: '{ "a" : [1, "x y"] }' }))).toEqual([
      "{",
      '  "a": [',
      "    1,",
      '    "x y"',
      "  ]",
      "}",
    ]);
  });

  test("JSON with numbers too big for JavaScript is left as sent", () => {
    const text = '{"id":12345678901234567890}';
    expect(bodyLines(body({ text }))).toEqual([text]);
    expect(
      diffLines(bodyLines(body({ text })), bodyLines(body({ text: text.replace("0}", "1}") })))
        .changed,
    ).toBe(2);
  });

  test("finds the first changed line", () => {
    expect(firstChangedLine(diffLines(["a", "b", "c"], ["a", "b", "x"]))).toBe(2);
    expect(firstChangedLine(diffLines(["a"], ["a"]))).toBeNull();
  });
});

describe("describeBody", () => {
  test("names size, encoding and what was kept", () => {
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1536)).toBe("1.5 KiB");
    expect(formatBytes(3 * 1024 * 1024)).toBe("3 MiB");
    expect(describeBody(body({ size: 2048, kept: 2048, encoding: "gzip", decoded: true }))).toBe(
      "2 KiB, gzip, decoded",
    );
    expect(describeBody(body({ size: 100_000, kept: 65_536, state: "failed" }))).toBe(
      "97.7 KiB, first 64 KiB kept, broke off",
    );
  });
});
