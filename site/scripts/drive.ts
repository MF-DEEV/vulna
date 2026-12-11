// Runs under `vulna run` (see record.ts): a few shoppers browse the Halftone
// shop through the proxy while the scenario plays, then the session is saved
// for the chart in the landing page's CI section.
import { writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";

import { type Page, chromium } from "playwright-core";

import { type RecordedEvent, type StoredSession, encode } from "../src/session.ts";

const proxy = need("VULNA_PROXY_URL");
const panel = need("VULNA_PANEL_URL");
const shop = need("SHOP_URL");
const seconds = Number(process.env["RECORD_SECONDS"] ?? 60);
const shoppers = Number(process.env["RECORD_SHOPPERS"] ?? 6);
const out = process.env["RECORD_OUT"] ?? join(import.meta.dir, "../src/data/session.json");

function need(name: string): string {
  const value = process.env[name];
  if (value === undefined) throw new Error(`${name} is not set; run this through record.ts`);
  return value;
}

const PRINTS = ["tide-03", "orbit", "halftone-sun", "field-grid", "dusk-bands", "night-rings"];
const pause = (page: Page, ms: number) => page.waitForTimeout(ms * (0.6 + Math.random() * 0.8));

async function shopper(page: Page, until: number): Promise<void> {
  const at = (path: string) =>
    `${shop}${path}${path.includes("?") ? "&" : "?"}api=${encodeURIComponent(proxy)}`;
  let i = 0;
  while (Date.now() < until) {
    try {
      await page.goto(at("/"), { timeout: 8000, waitUntil: "domcontentloaded" });
      await pause(page, 1000);
      const id = PRINTS[i++ % PRINTS.length] ?? "orbit";
      await page.goto(at(`/p/${id}`), { timeout: 8000, waitUntil: "domcontentloaded" });
      await pause(page, 1200);
    } catch {
      // A shopper in the tunnel just tries again.
    }
    try {
      await page.goto(at("/"), { timeout: 8000, waitUntil: "domcontentloaded" });
      await page.getByRole("button", { name: "Landscape" }).click({ timeout: 2000 });
      await pause(page, 1200);
      await page.getByRole("searchbox").pressSequentially("sun", { delay: 120, timeout: 3000 });
      await pause(page, 1200);
    } catch {
      await pause(page, 600);
    }
  }
}

async function json<T>(path: string): Promise<T> {
  const res = await fetch(`${panel}/api${path}`);
  if (!res.ok) throw new Error(`${path}: ${String(res.status)}`);
  return (await res.json()) as T;
}

interface ApiEvent {
  seq: number;
  started_at_ms: number;
  method: string;
  path: string;
  connection: unknown;
  status: number | null;
  total_ms: number;
  injected_ms: number;
  error: string | null;
  applied: { module: string; tag: string; scenario?: unknown }[];
  body: { state?: string; ms?: number } | null;
}

interface Preset {
  id: string;
  name: string | null;
  description: string | null;
  block: {
    name?: string | null;
    track: string;
    start_ms: number;
    duration_ms: number;
    module?: string;
    rules?: string[];
  }[];
}

interface Report {
  started_at_ms: number;
  timeline: {
    name: string | null;
    module: string | null;
    start_ms: number;
    end_ms: number | null;
  }[];
  totals: { requests: number; failed: number; connections_reset: number };
}

const executablePath = process.env["PLAYWRIGHT_CHROMIUM_PATH"];
const browser = await chromium.launch(executablePath === undefined ? {} : { executablePath });
const until = Date.now() + seconds * 1000;
try {
  await Promise.all(
    Array.from({ length: shoppers }, async (_, n) => {
      const page = await browser.newPage({ viewport: { width: 1200, height: 900 } });
      await page.waitForTimeout(n * 400);
      await shopper(page, until);
    }),
  );
} finally {
  await browser.close();
}

const events: ApiEvent[] = [];
let after = 0;
for (;;) {
  const page = await json<ApiEvent[]>(`/events?after=${String(after)}&limit=1000`);
  if (page.length === 0) break;
  events.push(...page);
  after = page.at(-1)?.seq ?? after;
}
if (events.length >= 5000) {
  console.warn("the request log holds 5000 events, so the start of the session is missing");
}
const report = await json<Report>("/report");
const markdown = await fetch(`${panel}/api/report?format=markdown`);
if (!markdown.ok) throw new Error(`/report: ${String(markdown.status)}`);
const reportMd = await markdown.text();
const presets = await json<Preset[]>("/presets");
const playback = await json<{ scenario: string | null }>("/playback");

const t0 = report.started_at_ms;
const recorded: RecordedEvent[] = events.map((e) => ({
  t: e.started_at_ms - t0,
  // To the end of the body, as the report counts it: a throttled body takes longest.
  ms: Math.round((e.total_ms + (e.body?.ms ?? 0)) * 10) / 10,
  status: e.status,
  reset: e.connection !== null,
  cut: e.body?.state === "failed",
  cancelled: e.status === null && (e.error ?? "").startsWith("client closed"),
  tag: e.applied.map((a) => a.tag).join(", "),
}));
const session: StoredSession = {
  recordedAt: new Date(t0).toISOString(),
  scenario: playback.scenario ?? process.env["RECORD_SCENARIO"] ?? null,
  app: "Halftone (examples/shop)",
  lengthMs: seconds * 1000,
  blocks: report.timeline.map((b) => ({
    name: b.name ?? b.module ?? "block",
    start: b.start_ms,
    end: b.end_ms ?? seconds * 1000,
  })),
  totals: report.totals,
  rows: recorded
    .filter((e) => e.t < seconds * 1000)
    .sort((a, b) => a.t - b.t)
    .map(encode),
};
await writeFile(out, `${JSON.stringify(session)}\n`);
await writeFile(join(dirname(out), "report.md"), reportMd);
await writeFile(
  join(dirname(out), "presets.json"),
  `${JSON.stringify(
    presets.map((p) => ({
      id: p.id,
      name: p.name ?? p.id,
      description: p.description ?? "",
      blocks: p.block.map((b) => ({
        name: b.name ?? b.module ?? "rules",
        track: b.track,
        start: b.start_ms,
        end: b.start_ms + b.duration_ms,
        module: b.module ?? "rules",
      })),
    })),
    null,
    2,
  )}\n`,
);
console.log(
  `${String(session.rows.length)} events, ${String(session.blocks.length)} blocks -> ${out}`,
);
