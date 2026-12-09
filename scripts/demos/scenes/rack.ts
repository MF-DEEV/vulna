// The Rack: adding a module, its controls, the filter, and what saving to
// vulna.toml looks like from the file's side.
import { readFile, writeFile } from "node:fs/promises";

import type { Page } from "playwright-core";

import type { Director } from "../lib/director.ts";
import { fileView } from "../lib/fileview.ts";
import { rackModule, scrollTo, tab } from "../lib/panel.ts";
import type { PanelScene } from "../lib/scene.ts";
import { arm, setRule, withoutRules } from "../lib/stack.ts";

/** Clears a text field and types into it like a person, then leaves it. */
async function retype(d: Director, field: ReturnType<Page["locator"]>, text: string) {
  await d.click(field);
  await d.page.keyboard.press("ControlOrMeta+A");
  await d.type(text, 60);
  await d.page.keyboard.press("Tab");
}

/** Adds a module from the empty socket at the end of the Rack. */
async function addModule(d: Director, kind: string) {
  await d.click(d.page.getByRole("button", { name: "Add module" }).last());
  await d.wait(500);
  await d.click(
    d.page
      .getByRole("group", { name: "Add a module" })
      .getByRole("button", { name: new RegExp(`^${kind}`) }),
  );
  await d.wait(700);
}

export const add: PanelScene = {
  kind: "panel",
  name: "rack-add",
  about: "Rack: add a Latency module, point it at a path, turn its fader and knobs, switch it on",
  config: withoutRules,
  setup: () => arm(true),
  viewport: { width: 1440, height: 900 },
  output: {
    speed: 1.6,
    width: 1000,
    fps: 10,
    clip: { x: 0, y: 60, width: 1000, height: 640 },
    poster: 9,
  },
  run: async (d, { page, action }) => {
    await tab(page, "Rack");
    await action();
    await d.wait(1000);
    await addModule(d, "Latency");
    const mod = rackModule(page, "LAT-01");
    await retype(d, mod.getByRole("textbox", { name: "LAT-01 path" }), "/api/products/*");
    await d.wait(400);
    await d.drag(
      mod.getByRole("slider", { name: "LAT-01 delay" }),
      (p) => ({ x: p.x, y: p.y - 12 }),
      900,
    );
    await d.drag(
      mod.getByRole("slider", { name: "LAT-01 jitter" }),
      (p) => ({ x: p.x, y: p.y - 60 }),
      800,
    );
    await d.drag(
      mod.getByRole("slider", { name: "LAT-01 fires" }),
      (p) => ({ x: p.x, y: p.y + 25 }),
      700,
    );
    await d.click(mod.getByRole("switch", { name: "LAT-01 on" }));
    await d.wait(5000);
  },
};

export const edit: PanelScene = {
  kind: "panel",
  name: "rack-edit",
  about: "Rack: filter on and off, change a status and a path glob, switch a module on",
  setup: async () => {
    await setRule("slow-catalog", { enabled: true });
    await setRule("images-404", { enabled: true });
    await arm(true);
  },
  viewport: { width: 1440, height: 900 },
  output: {
    speed: 1.3,
    width: 1100,
    fps: 10,
    clip: { x: 0, y: 60, width: 1440, height: 800 },
    poster: 2,
  },
  run: async (d, { page, action }) => {
    await tab(page, "Rack");
    await action();
    await d.wait(900);
    await d.click(page.getByRole("radio", { name: /^On/ }));
    await d.wait(1400);
    await d.click(page.getByRole("radio", { name: /^Off/ }));
    await d.wait(1000);
    const mod = rackModule(page, "catalog-500");
    await d.click(mod.getByRole("radio", { name: "503" }));
    await d.wait(400);
    await retype(d, mod.getByRole("textbox", { name: "catalog-500 path" }), "/api/products/**");
    await d.wait(400);
    await d.click(mod.getByRole("switch", { name: "catalog-500 on" }));
    await d.wait(1200);
    await d.click(page.getByRole("radio", { name: /^All/ }));
    await d.wait(1800);
  },
};

const FILE = { width: 520, height: 640 };

export const save: PanelScene = {
  kind: "panel",
  name: "rack-save",
  about: "Rack edits land in vulna.toml on disk, line by line",
  config: withoutRules,
  setup: () => arm(true),
  viewport: { width: 1440, height: 900 },
  panes: {
    clips: [
      { x: 0, y: 60, width: 610, height: 640 },
      { x: 0, y: 0, ...FILE },
    ],
    height: 640,
  },
  output: { speed: 1.3, width: 1130, fps: 10, poster: 8 },
  run: async (d, { page, context, vulna, action }) => {
    await tab(page, "Rack");
    const file = await fileView(context, vulna.config, FILE, /^\[\[upstream\]\]/);
    await page.bringToFront();
    try {
      await action([file.page]);
      await d.wait(1000);
      await addModule(d, "Error");
      const mod = rackModule(page, "ERR-01");
      await d.wait(600);
      await d.click(mod.getByRole("radio", { name: "503" }));
      await d.wait(700);
      await retype(d, mod.getByRole("textbox", { name: "ERR-01 path" }), "/api/orders/**");
      await d.wait(700);
      await d.drag(
        mod.getByRole("slider", { name: "ERR-01 fires" }),
        (p) => ({ x: p.x, y: p.y - 40 }),
        800,
      );
      await d.wait(900);
      await d.click(mod.getByRole("switch", { name: "ERR-01 on" }));
      await d.wait(2200);
    } finally {
      file.stop();
    }
  },
};

export const conflict: PanelScene = {
  kind: "panel",
  name: "rack-conflict",
  about: "A hand edit to vulna.toml while Vulna runs: the next panel edit is refused, not lost",
  config: (toml) =>
    `${withoutRules(toml)}
[[rule]]
id = "slow-feed"
module = "latency"
path = "/api/products"
delay_ms = 800
`,
  setup: () => arm(true),
  viewport: { width: 1440, height: 900 },
  panes: {
    clips: [
      { x: 0, y: 60, width: 610, height: 640 },
      { x: 0, y: 0, ...FILE },
    ],
    height: 640,
  },
  output: { width: 1130, fps: 10, poster: 7 },
  run: async (d, { page, context, vulna, action }) => {
    await tab(page, "Rack");
    const file = await fileView(context, vulna.config, FILE, /^\[\[upstream\]\]/);
    await page.bringToFront();
    try {
      await action([file.page]);
      await d.wait(1500);
      // A teammate's change, saved straight into the file.
      const text = await readFile(vulna.config, "utf8");
      await writeFile(vulna.config, text.replace("delay_ms = 800", "delay_ms = 2000"));
      await d.wait(2000);
      const mod = rackModule(page, "slow-feed");
      await d.drag(
        mod.getByRole("slider", { name: "slow-feed jitter" }),
        (p) => ({ x: p.x, y: p.y - 50 }),
        800,
      );
      await mod.getByRole("alert").first().waitFor({ timeout: 10_000 });
      await scrollTo(d, mod.getByRole("alert").first(), 400, 400);
      await d.wait(3500);
    } finally {
      file.stop();
    }
  },
};

export const mutate: PanelScene = {
  kind: "panel",
  name: "module-mutate",
  about: "Mutate: pick the mutations, preview them on a sample before and after, keep a seed",
  setup: () => arm(true),
  viewport: { width: 1440, height: 1000 },
  output: { speed: 1.6, width: 1200, fps: 10, poster: 5 },
  run: async (d, { page, action }) => {
    await tab(page, "Rack");
    const mod = rackModule(page, "catalog-junk");
    await mod.scrollIntoViewIfNeeded();
    await scrollTo(d, mod, 80, 10);
    await action();
    await d.wait(1000);
    const kinds = mod.getByRole("group", { name: "catalog-junk mutations" });
    await d.click(kinds.getByText("long string"));
    await d.wait(400);
    await d.click(kinds.getByText("odd chars"));
    await d.wait(600);
    await d.click(mod.getByRole("button", { name: "Preview on a sample" }));
    await d.wait(1800);
    const preview = page.locator("dialog[open]");
    await d.click(preview.getByRole("button", { name: /Mutate again/ }));
    await d.wait(1600);
    await d.click(preview.getByRole("button", { name: /Mutate again/ }));
    await d.wait(1600);
    await d.click(preview.getByRole("button", { name: /^Keep seed/ }));
    await d.wait(2000);
  },
};
