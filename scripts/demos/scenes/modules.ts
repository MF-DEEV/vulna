// One take per module: the shop in the Device view's frame on the left, the
// request log on the right, and the module breaking what the shop asks for.
import type { FrameLocator } from "playwright-core";

import type { Director } from "../lib/director.ts";
import { deviceFrame, logRow } from "../lib/panel.ts";
import type { PanelScene, SceneContext } from "../lib/scene.ts";
import { api, arm, setRule } from "../lib/stack.ts";

/** The Device view without its blank right edge. */
const DEVICE = { x: 0, y: 0, width: 1440, height: 1000 } as const;

function moduleScene(
  name: string,
  about: string,
  setup: () => Promise<void>,
  act: (d: Director, shop: FrameLocator, ctx: SceneContext) => Promise<void>,
): PanelScene {
  return {
    kind: "panel",
    name,
    about,
    traffic: 0,
    viewport: { width: 1440, height: 1000 },
    setup: async () => {
      await setup();
      await arm(true);
    },
    output: { width: 1200, fps: 10, clip: DEVICE, poster: 3 },
    run: async (d, ctx) => {
      const shop = await deviceFrame(ctx.page);
      await ctx.action();
      await d.wait(1200);
      await act(d, shop, ctx);
      await d.wait(1800);
    },
  };
}

export const latency = moduleScene(
  "module-latency",
  "Latency: the catalogue takes 1.5 s, the shop shows skeletons",
  () => setRule("slow-catalog", { enabled: true }),
  async (d, shop, { page }) => {
    await d.click(shop.getByRole("button", { name: "Landscape" }));
    await logRow(page, /\+1\d{3}ms/);
    await d.wait(1500);
    await d.click(shop.getByRole("button", { name: "Pattern" }));
    await logRow(page, /\+1\d{3}ms/);
    await d.wait(1200);
  },
);

export const error = moduleScene(
  "module-error",
  "Error: the catalogue answers 500, the shop offers Try again",
  () => setRule("catalog-500", { enabled: true }),
  async (d, shop, { page }) => {
    await d.click(shop.getByRole("button", { name: "Abstract" }));
    await logRow(page, "500 injected");
    await d.wait(1500);
    await d.click(shop.getByRole("button", { name: "Try again" }));
    await d.wait(1200);
  },
);

export const timeout = moduleScene(
  "module-timeout",
  "Timeout: a print's page gives up after 2 s with a 504",
  async () => {
    await api("POST", "/rules", {
      id: "product-timeout",
      module: "timeout",
      method: "GET",
      path: "/api/products/*",
      after_ms: 2000,
      status: 504,
    });
  },
  async (d, shop, { page }) => {
    await d.click(shop.getByRole("link", { name: /Orbit/ }).first());
    await logRow(page, /504/);
    await d.wait(1500);
  },
);

export const drop = moduleScene(
  "module-drop",
  "Drop: a print's page hangs, the shop stops waiting after 5 s",
  () => setRule("product-hang", { enabled: true }),
  async (d, shop) => {
    await d.click(shop.getByRole("link", { name: /Tide 03/ }).first());
    await shop.getByText("taking too long").waitFor({ timeout: 15_000 });
    await d.wait(800);
  },
);

export const bandwidth = moduleScene(
  "module-bandwidth",
  "Bandwidth: images come down over EDGE",
  () => setRule("slow-images", { enabled: true }),
  async (d, shop, { page }) => {
    await d.click(shop.getByRole("link", { name: /Halftone Sun/i }).first());
    await logRow(page, /throttled EDGE/i);
    await d.wait(5000);
  },
);

export const offline = moduleScene(
  "module-offline",
  "Offline: the API goes away, the shop says it can't reach it",
  () => setRule("api-down", { enabled: true }),
  async (d, shop) => {
    await d.click(shop.getByRole("button", { name: "Landscape" }));
    await shop.getByText(/Can.t reach the shop/).waitFor({ timeout: 20_000 });
    await d.wait(600);
  },
);
