import { counts, describeSession } from "./replay.ts";
import type { Session } from "./session.ts";

export const REPO = "https://github.com/MF-DEEV/vulna";
const DOCS = `${REPO}/blob/main/docs`;
const EXAMPLE = `${REPO}/tree/main/examples/shop`;
const TRACKS = ["network", "api", "data"] as const;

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

/** The presets as timelines, one lane per track they use, on a shared 60 s scale. */
export function renderPresets(presets: readonly Preset[]): string {
  const scale = Math.max(60_000, ...presets.flatMap((p) => p.blocks.map((b) => b.end)));
  const pct = (ms: number) => `${((ms / scale) * 100).toFixed(3)}%`;
  const items = presets.map((p) => {
    const lanes = TRACKS.filter((t) => p.blocks.some((b) => b.track === t)).map((track) => {
      const blocks = p.blocks
        .filter((b) => b.track === track)
        .map(
          (b) =>
            `<span class="block" style="left:${pct(b.start)};width:${pct(b.end - b.start)}" title="${escape(
              `${b.name}, ${String(b.start / 1000)} to ${String(b.end / 1000)} s`,
            )}"><span>${escape(b.name)}</span></span>`,
        )
        .join("");
      return `<div class="lane"><span class="lane-label">${track}</span>${blocks}</div>`;
    });
    const spoken = p.blocks
      .map(
        (b) =>
          `${b.name} on ${b.track} from ${String(b.start / 1000)} to ${String(b.end / 1000)} s`,
      )
      .join("; ");
    return `<li class="preset">
  <div><h3 class="preset-name">${escape(p.name)}</h3><p class="preset-id">${escape(p.id)}</p><p class="preset-desc">${escape(p.description)}</p></div>
  <div class="lanes" role="img" aria-label="${escape(spoken)}">${lanes.join("")}<div class="ruler" aria-hidden="true"><span>0 s</span><span>${String(scale / 2000)} s</span><span>${String(scale / 1000)} s</span></div></div>
</li>`;
  });
  return `<ol class="presets">${items.join("\n")}</ol>`;
}

/** The totals table at the top of a Markdown report, as HTML. */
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
  return `<div class="report-scroll" data-scroll-label="The report's totals"><table class="report-table"><thead><tr>${picked
    .map(([k]) => `<th scope="col">${escape(k)}</th>`)
    .join("")}</tr></thead><tbody><tr>${picked
    .map(([, v]) => `<td>${escape(v)}</td>`)
    .join("")}</tr></tbody></table></div>`;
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
    "@EXAMPLE@": EXAMPLE,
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
