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

/** The files under media/ the page uses: each recording and its poster. */
export function mediaNamedIn(html: string): string[] {
  const names = new Set<string>();
  for (const m of html.matchAll(/(?:src|data-src|poster)="\.\/media\/([\w.-]+)"/g)) {
    if (m[1] !== undefined) names.add(m[1]);
  }
  return [...names].sort();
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
