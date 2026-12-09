// The session report from the `vulna run` take, rendered the way GitHub shows
// it in a job summary.
import { readFile } from "node:fs/promises";
import { join } from "node:path";

import { renderMarkdown } from "../lib/markdown.ts";
import type { PanelScene } from "../lib/scene.ts";
import { OUT } from "../lib/stack.ts";

const PAGE = join(OUT, "report.html");

export const report: PanelScene = {
  kind: "panel",
  name: "ci-report",
  about: "The Markdown session report of the vulna run take, as a GitHub job summary shows it",
  traffic: 0,
  url: `file://${PAGE}`,
  viewport: { width: 1000, height: 760 },
  setup: async () => {
    const md = await readFile(join(OUT, "tape-work/ci-run/report.md"), "utf8").catch(() => {
      throw new Error("no report from the ci-run take yet; record ci-run first");
    });
    await renderMarkdown(md, PAGE);
  },
  output: { width: 900, fps: 10, poster: 1 },
  run: async (d, { page, action }) => {
    await action();
    await d.wait(1500);
    await d.move({ x: 500, y: 400 }, 400);
    await d.wheel(380, 12);
    await d.wait(1500);
    const summary = page.locator("summary").first();
    if (await summary.isVisible()) {
      await d.click(summary);
      await d.wait(1200);
    }
    await d.wheel(420, 12);
    await d.wait(1800);
    await d.wheel(500, 12);
    await d.wait(1800);
  },
};
