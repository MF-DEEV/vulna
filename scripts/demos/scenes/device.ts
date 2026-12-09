// The Device view: the frame and its sizes, Vulna's own Chromium with its
// recording, the screenshots, and the request drawer next to the screen.
import { chromium } from "playwright-core";

import type { Director, Point } from "../lib/director.ts";
import { deviceFrame, logRow, tab } from "../lib/panel.ts";
import type { PanelScene } from "../lib/scene.ts";
import { FRONTEND, PORTS, api, arm, setRule } from "../lib/stack.ts";

const PHONE = { width: 390, height: 844 };

/**
 * Where elements of the shop sit on a phone-sized page, measured in a browser
 * of this script's own that talks to the shop's API directly, so the
 * measuring never shows up in Vulna's log.
 */
async function measure(path: string, names: string[]): Promise<Map<string, Point>> {
  const executablePath = process.env["PLAYWRIGHT_CHROMIUM_PATH"];
  const browser = await chromium.launch({
    ...(executablePath === undefined ? {} : { executablePath }),
    handleSIGINT: false,
    handleSIGTERM: false,
    handleSIGHUP: false,
  });
  try {
    const page = await browser.newPage({ viewport: PHONE, isMobile: true, hasTouch: true });
    const api = encodeURIComponent(`http://127.0.0.1:${String(PORTS.shopApi)}`);
    await page.goto(`http://127.0.0.1:${String(PORTS.shopWeb)}${path}?api=${api}`);
    await page.getByText(/\d+ prints/).waitFor();
    const out = new Map<string, Point>();
    for (const name of names) {
      const box = await page.getByRole("button", { name, exact: true }).first().boundingBox();
      if (box !== null) out.set(name, { x: box.x + box.width / 2, y: box.y + box.height / 2 });
    }
    return out;
  } finally {
    await browser.close();
  }
}

/** Taps a point of the phone's page on the Device view's screen. */
async function tapScreen(d: Director, at: Point | undefined): Promise<void> {
  if (at === undefined) throw new Error("nothing measured there");
  const box = await d.page.locator(".dv-canvas").boundingBox();
  if (box === null) throw new Error("no device screen");
  const scale = box.width / PHONE.width;
  await d.click({ x: box.x + at.x * scale, y: box.y + at.y * scale });
}

async function startChromium(d: Director, visible: boolean): Promise<void> {
  const { page } = d;
  const pick = page.getByRole("radio", { name: "Chromium", exact: true });
  const start = page.getByRole("button", { name: "Start Chromium" });
  await pick.click();
  await page.getByRole("radio", { name: "Phone", exact: true }).click();
  if (visible) await d.click(start);
  else await start.click();
  await page.locator(".dv-canvas").waitFor({ timeout: 30_000 });
  await page.waitForTimeout(1500);
}

async function stopDevice(): Promise<void> {
  await api("DELETE", "/device/browser").catch(() => {});
}

export const frame: PanelScene = {
  kind: "panel",
  name: "device-frame",
  about: "Device view, Frame: the shop at phone, tablet and laptop size, rotated, and an address",
  traffic: 0,
  viewport: { width: 1440, height: 1000 },
  output: { speed: 1.5, width: 1200, fps: 10, poster: 1 },
  run: async (d, { page, action }) => {
    await deviceFrame(page);
    await action();
    await d.wait(1200);
    for (const size of ["Tablet", "Laptop", "Fill", "Phone"]) {
      await d.click(page.getByRole("radio", { name: size, exact: true }));
      await d.wait(1100);
    }
    await d.click(page.getByRole("button", { name: /Rotate/ }));
    await d.wait(1300);
    await d.click(page.getByRole("button", { name: /Rotate/ }));
    await d.wait(800);
    const address = page.locator(".dv-nav input").first();
    await d.click(address);
    await page.keyboard.press("ControlOrMeta+A");
    await d.type("/p/orbit", 80);
    await page.keyboard.press("Enter");
    await d.wait(2200);
  },
};

export const browser: PanelScene = {
  kind: "panel",
  name: "device-chromium",
  about:
    "Vulna's own Chromium: start it, use the shop as a phone, pick a request to see that moment",
  traffic: 0,
  setup: () => arm(true),
  viewport: { width: 1440, height: 1000 },
  output: { speed: 1.8, width: 1200, fps: 10, poster: 4 },
  cleanup: stopDevice,
  run: async (d, { page, action }) => {
    const at = await measure("/", ["Landscape", "Abstract", "Pattern"]);
    await tab(page, "Device");
    await page.getByRole("radio", { name: "Chromium", exact: true }).click();
    await action();
    await d.wait(800);
    await startChromium(d, true);
    await tapScreen(d, at.get("Landscape"));
    await d.wait(1300);
    await d.keys(["⌘", "K"], "ControlOrMeta+k", 400);
    await d.type("catalog-500", 70);
    await page.keyboard.press("Enter");
    await d.wait(700);
    await tapScreen(d, at.get("Abstract"));
    await logRow(page, "500 injected");
    await d.wait(1500);
    // Back to the moments before: the list, then the error.
    await d.click(await logRow(page, /landscape/i));
    await d.wait(1600);
    await d.click(await logRow(page, "500 injected"));
    await d.wait(1600);
    await d.click(page.getByRole("button", { name: "Live", exact: true }));
    await d.wait(1200);
  },
};

export const screenshots: PanelScene = {
  kind: "panel",
  name: "device-screenshots",
  about: "Screenshots when a module fires: a gallery of what the shop showed at each break",
  traffic: 0,
  args: ["--screenshots"],
  setup: async () => {
    await setRule("catalog-busy", { enabled: true, probability: 100 });
    await arm(true);
  },
  viewport: { width: 1440, height: 1000 },
  output: { speed: 1.4, width: 1200, fps: 10, poster: 9 },
  cleanup: stopDevice,
  run: async (d, { page, action }) => {
    const at = await measure("/", ["Landscape", "Abstract", "Pattern"]);
    await tab(page, "Device");
    await startChromium(d, false);
    await action();
    await d.wait(1000);
    await tapScreen(d, at.get("Landscape"));
    await d.wait(2600);
    await tapScreen(d, at.get("Pattern"));
    await d.wait(3000);
    await d.click(page.getByRole("button", { name: /^Screenshots \(/ }));
    await d.wait(1600);
    await d.click(page.locator(".dv-shot").nth(2));
    await d.wait(2500);
  },
};

export const drawer: PanelScene = {
  kind: "panel",
  name: "drawer",
  about:
    "A request's details: what the API sent, what the app got, the changed values, the diff, the screen",
  traffic: 0,
  setup: async () => {
    await setRule("catalog-junk", { enabled: true, rate: 8 });
    await arm(true);
    await api("POST", "/device/browser", {
      viewport: { ...PHONE, scale: 3, mobile: true },
      url: `${FRONTEND}/`,
    });
  },
  viewport: { width: 1440, height: 1000 },
  output: { width: 1200, fps: 10, poster: 3 },
  cleanup: stopDevice,
  run: async (d, { page, action }) => {
    await page.waitForTimeout(3000);
    await page.evaluate(() => {
      document.querySelector(".log-bar")?.scrollIntoView({ block: "start" });
      window.scrollBy(0, -12);
    });
    await action();
    await d.wait(1000);
    await d.click(await logRow(page, /mutated/));
    await d.wait(2200);
    const details = page.getByRole("complementary", { name: "Request details" });
    await d.move(details, 500, 0.5, 0.4);
    await d.wheel(500, 10);
    await d.wait(1500);
    await d.wheel(700, 10);
    await d.wait(2500);
  },
};

export const bug: PanelScene = {
  kind: "panel",
  name: "shop-bug",
  about: "Finding a bug in the demo shop: a mangled price leaves a print stuck on Loading",
  traffic: 0,
  setup: async () => {
    await setRule("product-junk", { enabled: true });
    await arm(true);
  },
  viewport: { width: 1440, height: 1000 },
  output: { width: 1200, fps: 10, poster: 6 },
  run: async (d, { page, action }) => {
    const shop = await deviceFrame(page);
    await action();
    await d.wait(1200);
    await d.click(shop.getByRole("link", { name: /Orbit/ }).first());
    await d.wait(3500);
    await d.click(await logRow(page, /mutated/));
    await d.wait(3500);
  },
};
