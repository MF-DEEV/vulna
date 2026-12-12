import { counts, describeSession } from "./replay.ts";
import type { Session } from "./session.ts";

export const REPO = "https://github.com/MF-DEEV/vulna";
const DOCS = `${REPO}/blob/main/docs`;

export interface Preset {
  id: string;
  name: string;
  description: string;
  blocks: { name: string; track: string; start: number; end: number; module: string }[];
}

export interface PageData {
  session: Session;
  presets: Preset[];
  report: string;
}

export function escape(text: string): string {
  return text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

const number = (n: number) => n.toLocaleString("en-GB");

/** The built-in scenarios, each with what it plays. */
export function renderPresets(presets: readonly Preset[]): string {
  const items = presets.map(
    (p) =>
      `<div><dt>${escape(p.name)} <code>${escape(p.id)}</code></dt><dd>${escape(p.description)}</dd></div>`,
  );
  return `<div class="presets"><h3>The built-in scenarios</h3><dl>${items.join("")}</dl></div>`;
}

/** The totals row at the top of a Markdown report, as a row of figures. */
export function renderReport(markdown: string): string {
  const lines = markdown.split("\n").filter((l) => l.startsWith("|"));
  const [head, , row] = lines;
  if (head === undefined || row === undefined) return "";
  const cells = (line: string) =>
    line
      .split("|")
      .slice(1, -1)
      .map((c) => c.trim());
  const keep = ["Requests", "Failed", "Reset connections", "p50", "p95", "Max"];
  const names = cells(head);
  const values = cells(row);
  const picked = keep
    .map((k) => [k, values[names.indexOf(k)]] as const)
    .filter((pair): pair is readonly [string, string] => pair[1] !== undefined);
  return `<dl class="stats">${picked
    .map(([k, v]) => `<div><dt>${escape(k)}</dt><dd>${escape(v)}</dd></div>`)
    .join("")}</dl>`;
}

/** The files under media/ the page uses: each recording and its poster, at every size. */
export function mediaNamedIn(html: string): string[] {
  const names = new Set<string>();
  for (const m of html.matchAll(/(?:src|data-src|data-src-2x|poster)="\.\/media\/([\w.@-]+)"/g)) {
    if (m[1] !== undefined) names.add(m[1]);
  }
  for (const m of html.matchAll(/\.\/media\/([\w.@-]+) \d+w/g)) {
    if (m[1] !== undefined) names.add(m[1]);
  }
  return [...names].sort();
}

/** A JPEG's width and height, read from its frame header. */
export function jpegSize(bytes: Uint8Array): { width: number; height: number } | null {
  let i = 2;
  while (i + 9 < bytes.length) {
    if (bytes[i] !== 0xff) return null;
    const marker = bytes[i + 1] ?? 0;
    const length = ((bytes[i + 2] ?? 0) << 8) | (bytes[i + 3] ?? 0);
    // SOF0 to SOF15, except DHT (C4), JPG (C8) and DAC (CC), carry the size.
    if (marker >= 0xc0 && marker <= 0xcf && ![0xc4, 0xc8, 0xcc].includes(marker)) {
      const height = ((bytes[i + 5] ?? 0) << 8) | (bytes[i + 6] ?? 0);
      const width = ((bytes[i + 7] ?? 0) << 8) | (bytes[i + 8] ?? 0);
      return { width, height };
    }
    i += 2 + length;
  }
  return null;
}

/**
 * Points every recording at its twice-as-wide version where one exists:
 * `data-src-2x` on the video, and a `srcset` on the poster so the browser
 * picks the size the screen needs. `widthOf` gives a poster's pixel width,
 * or null when the file isn't there.
 */
export function withLargerMedia(html: string, widthOf: (file: string) => number | null): string {
  const out = html.replace(/data-src="\.\/media\/([\w.-]+)\.mp4"/g, (all, name: string) =>
    widthOf(`${name}@2x.jpg`) === null ? all : `${all} data-src-2x="./media/${name}@2x.mp4"`,
  );
  return out.replace(/<img\s+src="\.\/media\/([\w.-]+)\.jpg"/g, (all, name: string) => {
    const small = widthOf(`${name}.jpg`);
    const large = widthOf(`${name}@2x.jpg`);
    if (small === null || large === null) return all;
    return `${all} srcset="./media/${name}.jpg ${String(small)}w, ./media/${name}@2x.jpg ${String(large)}w"`;
  });
}

export function renderPage(template: string, data: PageData): string {
  const n = counts(data.session);
  const replacements: Record<string, string> = {
    "@DOCS@": DOCS,
    "@REPO@": REPO,
    "@CHART_SUMMARY@": escape(describeSession(data.session)),
    "@CHART_TOTALS@": escape(
      `${number(n.requests)} requests and ${number(n.resets)} reset connections in ${String(
        Math.round(data.session.lengthMs / 1000),
      )} seconds.`,
    ),
    "@PRESETS@": renderPresets(data.presets),
    "@REPORT@": renderReport(data.report),
  };
  let html = template;
  for (const [key, value] of Object.entries(replacements)) {
    // A function, so `$&` and the like in the data stay as they are.
    html = html.replaceAll(key, () => value);
  }
  const left = /@[A-Z_]+@/.exec(html);
  if (left) throw new Error(`page.html has an unknown placeholder: ${left[0]}`);
  return html;
}
