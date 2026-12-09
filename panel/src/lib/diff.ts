import type { CapturedBody } from "../bindings/CapturedBody";

export type LineKind = "same" | "removed" | "added";

export interface DiffLine {
  text: string;
  kind: LineKind;
}

export interface Diff {
  /** Lines of the left side, with the ones missing on the right marked `removed`. */
  left: DiffLine[];
  /** Lines of the right side, with the ones new on the right marked `added`. */
  right: DiffLine[];
  /** Lines that differ on either side. */
  changed: number;
}

/** Above this many cells the middle part is compared as one changed block. */
const MAX_CELLS = 2_000_000;

/**
 * A line diff: the common head and tail are matched directly, the middle by
 * longest common subsequence.
 */
export function diffLines(a: readonly string[], b: readonly string[]): Diff {
  let head = 0;
  while (head < a.length && head < b.length && a[head] === b[head]) head++;
  let tail = 0;
  while (
    tail < a.length - head &&
    tail < b.length - head &&
    a[a.length - 1 - tail] === b[b.length - 1 - tail]
  ) {
    tail++;
  }
  const midA = a.slice(head, a.length - tail);
  const midB = b.slice(head, b.length - tail);
  const keepA = new Array<boolean>(midA.length).fill(false);
  const keepB = new Array<boolean>(midB.length).fill(false);

  if (midA.length > 0 && midB.length > 0 && midA.length * midB.length <= MAX_CELLS) {
    const n = midA.length;
    const m = midB.length;
    // lcs[i][j]: length of the LCS of midA[i..] and midB[j..].
    const lcs = new Uint32Array((n + 1) * (m + 1));
    const at = (i: number, j: number) => i * (m + 1) + j;
    for (let i = n - 1; i >= 0; i--) {
      for (let j = m - 1; j >= 0; j--) {
        lcs[at(i, j)] =
          midA[i] === midB[j]
            ? (lcs[at(i + 1, j + 1)] ?? 0) + 1
            : Math.max(lcs[at(i + 1, j)] ?? 0, lcs[at(i, j + 1)] ?? 0);
      }
    }
    let i = 0;
    let j = 0;
    while (i < n && j < m) {
      if (midA[i] === midB[j]) {
        keepA[i] = true;
        keepB[j] = true;
        i++;
        j++;
      } else if ((lcs[at(i + 1, j)] ?? 0) >= (lcs[at(i, j + 1)] ?? 0)) {
        i++;
      } else {
        j++;
      }
    }
  }

  const same = (text: string): DiffLine => ({ text, kind: "same" });
  const left = [
    ...a.slice(0, head).map(same),
    ...midA.map((text, i): DiffLine => ({ text, kind: keepA[i] ? "same" : "removed" })),
    ...a.slice(a.length - tail).map(same),
  ];
  const right = [
    ...b.slice(0, head).map(same),
    ...midB.map((text, i): DiffLine => ({ text, kind: keepB[i] ? "same" : "added" })),
    ...b.slice(b.length - tail).map(same),
  ];
  const changed = keepA.filter((k) => !k).length + keepB.filter((k) => !k).length;
  return { left, right, changed };
}

/** Base64 characters per line when a binary body is shown. */
const BASE64_LINE = 64;

/**
 * JSON is re-indented so a change shows up on its own line; anything else is
 * split as is. Binary bodies are shown as base64, so they still compare.
 */
export function bodyLines(body: CapturedBody): string[] {
  if (body.text === null) {
    const b64 = body.base64 ?? "";
    if (b64 === "") return [];
    const lines = [`(binary, ${formatBytes(body.kept)}, as base64)`];
    for (let i = 0; i < b64.length; i += BASE64_LINE) lines.push(b64.slice(i, i + BASE64_LINE));
    return lines;
  }
  if (body.text === "") return [];
  return body.partial ? body.text.split(/\r?\n/) : textLines(body.text);
}

/**
 * Lines of a complete text: JSON is re-indented so a change shows up on its own
 * line, anything else is split as is.
 */
export function textLines(text: string): string[] {
  try {
    const parsed: unknown = JSON.parse(text);
    // Re-indent only when nothing changes on the way through JavaScript:
    // big integers, `1.0`, `1e400` or duplicate keys would.
    if (JSON.stringify(parsed) === stripJsonWhitespace(text)) {
      return JSON.stringify(parsed, null, 2).split("\n");
    }
  } catch {
    // Not JSON; shown as sent.
  }
  return text.split(/\r?\n/);
}

/** JSON text without the whitespace between tokens. */
function stripJsonWhitespace(text: string): string {
  let out = "";
  let inString = false;
  for (let i = 0; i < text.length; i++) {
    const c = text.charAt(i);
    if (inString) {
      out += c;
      if (c === "\\") out += text.charAt(++i);
      else if (c === '"') inString = false;
    } else if (c === '"') {
      inString = true;
      out += c;
    } else if (!/\s/.test(c)) {
      out += c;
    }
  }
  return out;
}

/** Index of the first changed line on either side, or `null`. */
export function firstChangedLine(diff: Diff): number | null {
  const left = diff.left.findIndex((l) => l.kind !== "same");
  const right = diff.right.findIndex((l) => l.kind !== "same");
  const found = [left, right].filter((i) => i >= 0);
  return found.length > 0 ? Math.min(...found) : null;
}

/** `512 B`, `1.2 KiB`, `64 KiB`, `3.4 MiB`, the same as the terminal log. */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${String(bytes)} B`;
  const [value, unit] = bytes < 1024 * 1024 ? [bytes / 1024, "KiB"] : [bytes / 1024 ** 2, "MiB"];
  return Number.isInteger(value) ? `${String(value)} ${unit}` : `${value.toFixed(1)} ${unit}`;
}

/** `1.2 KiB, gzip, decoded`, `210 KiB, first 64 KiB kept`, ... for the line above a body. */
export function describeBody(body: CapturedBody): string {
  const parts = [formatBytes(body.size)];
  if (body.encoding) parts.push(body.decoded ? `${body.encoding}, decoded` : body.encoding);
  if (body.kept < body.size) parts.push(`first ${formatBytes(body.kept)} kept`);
  if (body.state === "streaming") parts.push("still arriving");
  if (body.state === "failed") parts.push("broke off");
  if (body.state === "abandoned") parts.push("not read to the end");
  return parts.join(", ");
}
