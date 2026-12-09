// Scenarios: the player, the timeline editor, and moving a scenario between
// machines as a file.
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";

import { scrollTo, tab } from "../lib/panel.ts";
import type { PanelScene } from "../lib/scene.ts";
import { OUT } from "../lib/stack.ts";

export const player: PanelScene = {
  kind: "panel",
  name: "scenarios-player",
  about: "Scenarios: play the subway tunnel preset, seek into the tunnel, pause, loop",
  traffic: 9,
  output: { speed: 1.4, width: 1200, fps: 10, poster: 6 },
  run: async (d, { page, action }) => {
    await tab(page, "Scenarios");
    await action();
    await d.wait(1000);
    await d.click(page.locator(".sc-item", { hasText: "Subway tunnel" }));
    await d.wait(900);
    await d.click(page.getByRole("button", { name: "Play", exact: true }));
    await d.wait(800);
    // Seek to just before the tunnel, 0:27 of 1:00.
    const ruler = page.getByRole("slider", { name: /Playhead|Start position/ });
    await d.click(ruler, { dx: 27 / 60 + 0.004, dy: 0.5 });
    await d.wait(3600);
    await d.click(page.getByRole("button", { name: "Pause", exact: true }));
    await d.wait(900);
    await d.click(page.getByRole("switch", { name: "Loop" }));
    await d.wait(600);
    await d.click(page.getByRole("button", { name: "Resume", exact: true }));
    await d.wait(1500);
  },
};

export const editor: PanelScene = {
  kind: "panel",
  name: "scenarios-editor",
  about: "The timeline editor: drag a block, stretch it, edit it in the inspector, add one",
  traffic: 4,
  viewport: { width: 1440, height: 1000 },
  output: { speed: 1.7, width: 1200, fps: 10, poster: 3 },
  run: async (d, { page, action }) => {
    await tab(page, "Scenarios");
    await page.locator(".sc-item", { hasText: "Flash sale" }).click();
    await page.waitForTimeout(500);
    await page.evaluate(() => {
      window.scrollTo(0, 200);
    });
    await action();
    await d.wait(1000);
    const block = page.getByRole("button", { name: /^Block 2, turned away/ });
    await d.drag(block, (p) => ({ x: p.x + 120, y: p.y }), 1100);
    await d.wait(700);
    await d.drag(
      block.locator("xpath=..").locator(".blk-grip.end"),
      (p) => ({ x: p.x + 45, y: p.y }),
      900,
    );
    await d.wait(700);
    await d.drag(block, (p) => ({ x: p.x, y: p.y + 60 }), 800);
    await d.wait(800);
    await d.click(page.getByRole("button", { name: /^Block 2, turned away/ }));
    await d.wait(600);
    await scrollTo(d, page.getByRole("button", { name: /^Block 2, turned away/ }), 160, 700);
    await d.wait(500);
    await d.click(page.getByRole("radio", { name: "503" }).last());
    await d.wait(900);
    await d.click(page.getByRole("button", { name: "Add a block to the api track" }));
    await d.wait(2000);
  },
};

export const share: PanelScene = {
  kind: "panel",
  name: "scenarios-share",
  about: "Export a scenario as TOML, import it back, and take new ids when its id is taken",
  traffic: 0,
  output: { speed: 1.2, width: 1200, fps: 10, poster: 6 },
  run: async (d, { page, action }) => {
    await tab(page, "Scenarios");
    await page.locator(".sc-item", { hasText: "Train ride" }).click();
    await page.waitForTimeout(500);
    await action();
    await d.wait(1000);
    const download = page.waitForEvent("download");
    download.catch(() => {});
    await d.click(page.getByRole("link", { name: "Export TOML" }));
    const file = join(OUT, "train-ride.toml");
    await (await download).saveAs(file);
    // A teammate's version of the same scenario, with 3G where EDGE was.
    const text = await readFile(file, "utf8");
    if (!text.includes('profile = "edge"')) throw new Error("the export has no EDGE block");
    await writeFile(file, text.replace('profile = "edge"', 'profile = "3g"'));
    await d.wait(800);
    await d.click(page.getByRole("button", { name: "Import a file" }));
    await d.wait(700);
    await d.move(page.locator("#import-file"));
    await page.locator("#import-file").setInputFiles(file);
    await d.wait(1600);
    await d.click(page.getByRole("button", { name: "Import", exact: true }));
    await d.wait(1600);
    await d.click(page.getByRole("button", { name: "Import under new ids" }));
    await d.wait(2600);
  },
};
