import type { Director } from "../lib/director.ts";
import { scrollTo } from "../lib/panel.ts";
import type { PanelScene } from "../lib/scene.ts";
import { arm, setRule } from "../lib/stack.ts";

async function breakSome(): Promise<void> {
  await setRule("slow-catalog", { enabled: true });
  await setRule("images-404", { enabled: true });
  await setRule("catalog-junk", { enabled: true, method: "GET", path: "/api/products/*" });
  await arm(true);
}

async function busier(): Promise<void> {
  await breakSome();
  await setRule("catalog-busy", { enabled: true });
}

/** Rests the pointer on spots across the sphere until a request's tip shows up. */
async function hoverParticle(d: Director, mid: { x: number; y: number }, r: number) {
  const tip = d.page.locator(".sphere-tip");
  for (let i = 0; i < 30; i++) {
    const a = i * 2.39996;
    const k = 0.25 + 0.6 * ((i * 0.618) % 1);
    await d.move({ x: mid.x + Math.cos(a) * r * k, y: mid.y + Math.sin(a) * r * k }, 320);
    for (let n = 0; n < 10; n++) {
      if (await tip.isVisible()) return true;
      await d.wait(40);
    }
  }
  return false;
}

export const hero: PanelScene = {
  kind: "panel",
  name: "hero",
  about: "The Monitor's live sphere with real traffic: drag it and hover a request",
  traffic: 10,
  setup: breakSome,
  output: { width: 960, fps: 10, clip: { x: 16, y: 136, width: 980, height: 460 }, poster: 2 },
  run: async (d, { page, action }) => {
    await page.waitForTimeout(7000);
    await action();
    await d.wait(1600);
    const canvas = page.locator(".sphere canvas").first();
    const box = await canvas.boundingBox();
    if (box === null) throw new Error("no sphere");
    const mid = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    await d.drag({ x: mid.x - 120, y: mid.y + 30 }, { x: mid.x + 110, y: mid.y - 40 }, 1300);
    await d.wait(900);
    await hoverParticle(d, mid, Math.min(box.width, box.height) * 0.42);
    await d.wait(1800);
  },
};

export const dashboard: PanelScene = {
  kind: "panel",
  name: "monitor-dashboard",
  about: "The Monitor: readouts, throughput, Activity, module cards, the 60 s chart and endpoints",
  traffic: 10,
  setup: busier,
  output: { speed: 1.25, width: 1000, fps: 7, poster: 1, lossy: 35, quality: 70 },
  run: async (d, { page, action }) => {
    await page.waitForTimeout(9000);
    await action();
    await d.wait(1500);
    const chart = page.getByText("Throughput", { exact: true }).locator("xpath=../..");
    await d.move(chart, 600, 0.5, 0.3);
    await d.wait(1200);
    await d.move(page.getByText("Activity", { exact: true }), 600);
    await d.wait(1200);
    await scrollTo(d, page.getByText("Traffic, last 60 s", { exact: false }).first(), 330, 900);
    await d.move(page.locator(".mcard").first(), 600);
    await d.wait(1500);
    await scrollTo(d, page.getByRole("heading", { name: "Endpoints" }), 120, 1100);
    await d.wait(1000);
    await d.click(page.getByRole("button", { name: /Inspect/ }).first());
    await d.wait(2200);
  },
};

export const log: PanelScene = {
  kind: "panel",
  name: "monitor-log",
  about: "The request log: broken only, freeze, and a request's details",
  traffic: 9,
  setup: busier,
  output: {
    speed: 1.25,
    width: 1200,
    fps: 10,
    clip: { x: 0, y: 0, width: 1440, height: 900 },
    poster: 3,
  },
  run: async (d, { page, action }) => {
    await page.waitForTimeout(5000);
    await page.evaluate(() => {
      const bar = document.querySelector(".log-bar");
      bar?.scrollIntoView({ block: "start" });
      window.scrollBy(0, -20);
    });
    await action();
    await d.wait(1500);
    await d.click(page.getByRole("button", { name: /Broken only/ }));
    await d.wait(2000);
    await d.click(page.getByRole("button", { name: /Freeze/ }));
    await d.wait(1500);
    await d.click(page.locator(".log .row").nth(1));
    await d.wait(1200);
    await d.page.keyboard.press("ArrowDown");
    await d.wait(900);
    await d.page.keyboard.press("ArrowDown");
    await d.wait(1500);
    await d.click(page.getByRole("button", { name: /Freeze/ }));
    await d.wait(1500);
  },
};

export const palette: PanelScene = {
  kind: "panel",
  name: "palette",
  about: "The ⌘K palette: arm Vulna, play a preset, turn a rule on",
  traffic: 8,
  output: {
    speed: 1.1,
    width: 1100,
    fps: 10,
    clip: { x: 0, y: 0, width: 1440, height: 620 },
    poster: 2,
  },
  run: async (d, { page, action }) => {
    await page.waitForTimeout(3000);
    await action();
    await d.wait(1000);
    await d.keys(["⌘", "K"], "ControlOrMeta+k", 600);
    await d.type("arm", 110);
    await d.wait(700);
    await page.keyboard.press("Enter");
    await d.wait(1400);
    await d.keys(["⌘", "K"], "ControlOrMeta+k", 600);
    await d.type("subway", 110);
    await d.wait(700);
    await page.keyboard.press("Enter");
    await d.wait(1600);
    await d.keys(["⌘", "K"], "ControlOrMeta+k", 600);
    await d.type("catalog-500", 90);
    await d.wait(700);
    await page.keyboard.press("Enter");
    await d.wait(2400);
  },
};
