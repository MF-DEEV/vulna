// A second window for takes that show a file next to the panel: the file as
// it is on disk, read again four times a second, with the lines that just
// changed marked.
import { readFile } from "node:fs/promises";
import { basename } from "node:path";

import type { BrowserContext, Page } from "playwright-core";

const PAGE = `<!doctype html><meta charset="utf-8"><style>
  html, body { margin: 0; background: #0d0f12; color: #c9d1d9; height: 100%; }
  body { font: 15px/1.55 ui-monospace, "SF Mono", Menlo, monospace; display: flex; flex-direction: column; }
  header { display: flex; gap: 8px; align-items: center; padding: 12px 16px; background: #16191e;
    border-bottom: 1px solid #2a2f37; color: #8b949e; font-size: 13px; }
  header i { width: 12px; height: 12px; border-radius: 50%; background: #3a3f47; display: inline-block; }
  header b { margin-left: 10px; color: #c9d1d9; font-weight: 500; }
  pre { margin: 0; padding: 14px 0; flex: 1; overflow: hidden; }
  .l { padding: 0 18px; white-space: pre; }
  .l.c { color: #7a8390; }
  .l.k { color: #79c0ff; }
  .l.new { background: rgba(214, 255, 87, .16); box-shadow: inset 3px 0 #d6ff57; transition: background 2s; }
</style><header><i></i><i></i><i></i><b id="name"></b></header><pre id="file"></pre>`;

export interface FileView {
  page: Page;
  stop: () => void;
}

/** Opens the file in a page of its own, `lines` to show from the line matching `from`. */
export async function fileView(
  context: BrowserContext,
  path: string,
  size: { width: number; height: number },
  from: RegExp = /^/,
): Promise<FileView> {
  const page = await context.newPage();
  await page.setViewportSize(size);
  await page.setContent(PAGE);
  await page.evaluate((name) => {
    const el = document.getElementById("name");
    if (el) el.textContent = `${name}  (on disk)`;
  }, basename(path));
  let last: string[] = [];
  const render = async () => {
    const text = await readFile(path, "utf8").catch(() => "");
    const all = text.split("\n");
    const start = Math.max(
      0,
      all.findIndex((l) => from.test(l)),
    );
    const lines = all.slice(start);
    if (lines.join("\n") === last.join("\n")) return;
    const fresh = last.length === 0 ? new Set<number>() : changed(last, lines);
    last = lines;
    await page.evaluate(
      ([shown, marks]) => {
        const pre = document.getElementById("file");
        if (!pre) return;
        pre.innerHTML = "";
        shown.forEach((line, i) => {
          const div = document.createElement("div");
          div.className = "l";
          if (line.startsWith("#")) div.classList.add("c");
          else if (line.startsWith("[")) div.classList.add("k");
          if (marks.includes(i)) div.classList.add("new");
          div.textContent = line === "" ? " " : line;
          pre.appendChild(div);
        });
      },
      [lines, [...fresh]] as const,
    );
  };
  await render();
  let busy = false;
  const timer = setInterval(() => {
    if (busy) return;
    busy = true;
    // The page can close under a tick when a take ends early.
    void render()
      .catch(() => {})
      .finally(() => {
        busy = false;
      });
  }, 250);
  return {
    page,
    stop: () => {
      clearInterval(timer);
    },
  };
}

/** Indices of the lines in `next` that aren't in `prev` at the same place, roughly. */
function changed(prev: string[], next: string[]): Set<number> {
  const out = new Set<number>();
  const seen = new Map<string, number>();
  for (const l of prev) seen.set(l, (seen.get(l) ?? 0) + 1);
  next.forEach((l, i) => {
    const n = seen.get(l) ?? 0;
    if (n > 0) seen.set(l, n - 1);
    else if (l.trim() !== "") out.add(i);
  });
  return out;
}
