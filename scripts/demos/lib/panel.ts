// Ways around the panel and the shop inside its Device view.
import type { FrameLocator, Locator, Page } from "playwright-core";

import type { Director } from "./director.ts";

export async function tab(page: Page, name: "Monitor" | "Device" | "Rack" | "Scenarios") {
  await page.getByRole("tab", { name }).click();
  await page.waitForTimeout(600);
}

/** The Device tab with the shop in its frame, at phone size. */
export async function deviceFrame(page: Page, size = "Phone"): Promise<FrameLocator> {
  await tab(page, "Device");
  await page.getByRole("radio", { name: "Frame", exact: true }).click();
  await page.getByRole("radio", { name: size, exact: true }).click();
  const shop = page.locator("iframe.dv-frame").first().contentFrame();
  await shop.getByRole("link", { name: "Halftone", exact: true }).waitFor({ timeout: 15_000 });
  await page.waitForTimeout(800);
  return shop;
}

/** A module's card in the Rack, by its rule id. */
export function rackModule(page: Page, id: string): Locator {
  return page.locator("article.mod", { has: page.getByRole("switch", { name: `${id} on` }) });
}

/** Scrolls the page so the element sits near the top, smoothly. */
export async function scrollTo(d: Director, target: Locator, offset = 90, ms = 700) {
  const top = await target.evaluate((el) => el.getBoundingClientRect().top + window.scrollY);
  const from = await d.page.evaluate(() => window.scrollY);
  const to = Math.max(0, top - offset);
  const steps = Math.max(2, Math.round(ms / 16));
  for (let i = 1; i <= steps; i++) {
    const t = i / steps;
    const e = t < 0.5 ? 2 * t * t : 1 - (-2 * t + 2) ** 2 / 2;
    await d.page.evaluate(
      (y) => {
        window.scrollTo(0, y);
      },
      from + (to - from) * e,
    );
    await d.page.waitForTimeout(16);
  }
}

/** Waits until the log shows a row whose text matches. */
export async function logRow(page: Page, text: string | RegExp, timeout = 20_000) {
  const row = page.locator(".log .row", { hasText: text }).first();
  await row.waitFor({ timeout });
  return row;
}
