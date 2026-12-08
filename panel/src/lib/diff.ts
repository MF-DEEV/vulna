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

/** JSON is re-indented so a change shows up on its own line; anything else is split as is. */
export function bodyLines(body: CapturedBody): string[] {
  if (body.text === null) {
    return body.base64 === "" || body.base64 === null ? [] : [`(binary, ${String(body.kept)} B)`];
  }
  if (body.text === "") return [];
  if (!body.partial) {
    try {
      return JSON.stringify(JSON.parse(body.text), null, 2).split("\n");
    } catch {
      // Not JSON; shown as sent.
    }
  }
  return body.text.split(/\r?\n/);
}

/** `512 B`, `1.2 KB`, `3.4 MB`. */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${String(bytes)} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/** `1.2 KB, gzip`, `64 KB of 210.0 KB kept`, ... for the line above a body. */
export function describeBody(body: CapturedBody): string {
  const parts = [formatBytes(body.size)];
  if (body.encoding) parts.push(body.decoded ? `${body.encoding}, decoded` : body.encoding);
  if (body.kept < body.size) parts.push(`first ${formatBytes(body.kept)} kept`);
  if (body.state === "streaming") parts.push("still arriving");
  if (body.state === "failed") parts.push("broke off");
  if (body.state === "abandoned") parts.push("not read to the end");
  return parts.join(", ");
}
