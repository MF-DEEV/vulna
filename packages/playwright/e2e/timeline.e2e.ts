import type { Locator, Page } from "@playwright/test";
import { expect, test } from "@vulna/playwright";
import type { VulnaFixture } from "@vulna/playwright";

// The panel's scenario editor, driven with the pointer and the keyboard. Each
// edit is read back from Vulna, so the wiring down to vulna.toml is covered.

const id = "timeline";

async function open(page: Page, vulna: VulnaFixture): Promise<Locator> {
  for (const [scenario, name] of [
    [id, "Timeline"],
    ["other", "Other"],
  ] as const) {
    await vulna.addScenario({
      id: scenario,
      name,
      length_ms: 20_000,
      block: [
        { name: "slow", track: "network", start_ms: 0, duration_ms: 4000, module: "offline" },
        {
          name: "down",
          track: "api",
          start_ms: 8000,
          duration_ms: 4000,
          module: "error",
          status: 500,
        },
      ],
    });
  }
  // A first visit opens the tour, which would cover the timeline.
  await page.addInitScript(() => {
    localStorage.setItem("vulna.tour", JSON.stringify({ status: "finished" }));
  });
  await page.goto(`${vulna.panelUrl}/#/scenarios`);
  await page.locator(`[data-tour="scenario-${id}"]`).click();
  await expect(page.locator("#sc-title")).toHaveText("Timeline");
  return page.getByRole("button", { name: /^Block 2, down/ });
}

const block = async (vulna: VulnaFixture, index: number, scenario = id) => {
  const found = (await vulna.client.scenario(scenario)).block[index];
  if (!found) throw new Error(`${scenario} has no block ${String(index + 1)}`);
  const { track, start_ms, duration_ms } = found;
  return { track, start_ms, duration_ms };
};

async function box(of: Locator) {
  // The mouse works in the window, so what it touches has to be in it.
  await of.scrollIntoViewIfNeeded();
  // Blocks glide to a new size and place, so measure them once they've arrived.
  await of.evaluate(async (el) => {
    const moving = el.closest(".blk")?.getAnimations() ?? [];
    await Promise.allSettled(moving.map((a) => a.finished));
  });
  const found = await of.boundingBox();
  if (!found) throw new Error("not on the page");
  return found;
}

async function drag(page: Page, from: Locator, dx: number): Promise<void> {
  const at = await box(from);
  const [x, y] = [at.x + at.width / 2, at.y + at.height / 2];
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + dx, y, { steps: 5 });
  await page.mouse.up();
}

test("dragging moves and resizes a block", async ({ page, vulna }) => {
  const down = await open(page, vulna);
  const perSecond = (await box(down)).width / 4;
  await drag(page, down, 2 * perSecond);
  await expect
    .poll(() => block(vulna, 1))
    .toEqual({ track: "api", start_ms: 10_000, duration_ms: 4000 });
  await expect(down).toHaveAttribute("aria-current", "true");

  const grip = page.locator(".blk", { has: down }).locator(".blk-grip.end");
  await drag(page, grip, -perSecond);
  await expect
    .poll(() => block(vulna, 1))
    .toEqual({ track: "api", start_ms: 10_000, duration_ms: 3000 });
});

test("the arrow keys move, resize and remove a block", async ({ page, vulna }) => {
  const down = await open(page, vulna);
  const start = async () => (await block(vulna, 1)).start_ms;
  await down.focus();
  await page.keyboard.press("ArrowRight");
  await expect.poll(start).toBeGreaterThan(8000);
  const moved = await start();
  await page.keyboard.press("Shift+ArrowRight");
  await expect.poll(async () => (await block(vulna, 1)).duration_ms).toBeGreaterThan(4000);
  expect(await start()).toBe(moved);
  await page.keyboard.press("ArrowUp");
  await expect.poll(async () => (await block(vulna, 1)).track).toBe("network");

  await page.keyboard.press("Delete");
  expect((await vulna.client.scenario(id)).block).toHaveLength(2);
  await page.keyboard.press("Delete");
  await expect.poll(async () => (await vulna.client.scenario(id)).block.length).toBe(1);
});

test("the inspector sets times and refuses what it can't read", async ({ page, vulna }) => {
  const down = await open(page, vulna);
  await down.click();
  const start = page.getByRole("textbox", { name: "Block 2 start, in seconds" });
  await start.fill("9,5");
  await start.press("Enter");
  await expect.poll(async () => (await block(vulna, 1)).start_ms).toBe(9500);

  await start.fill("1,500");
  await start.press("Enter");
  await expect(page.getByRole("alert")).toContainText("up to three decimals");
  await expect(start).toHaveValue("9.5");
  // News about the scenario, like an earlier edit being saved, leaves it up.
  const saved = await vulna.client.scenario(id);
  await vulna.client.putScenario(id, { ...saved, name: "Renamed" });
  await expect(page.locator("#sc-title")).toHaveText("Renamed");
  await expect(page.getByRole("alert")).toContainText("up to three decimals");
  // The message belongs to this scenario, so it goes with it.
  await page.locator('[data-tour="scenario-other"]').click();
  await expect(page.locator("#sc-title")).toHaveText("Other");
  await expect(page.getByRole("alert")).toHaveCount(0);
  expect(await block(vulna, 1, "other")).toMatchObject({ start_ms: 8000 });
});

test("an export has the edit that was still waiting to be saved", async ({ page, vulna }) => {
  const down = await open(page, vulna);
  await down.focus();
  await page.keyboard.press("ArrowRight");
  const download = page.waitForEvent("download");
  await page.getByRole("link", { name: "Export JSON" }).click();
  const stream = await (await download).createReadStream();
  let text = "";
  for await (const chunk of stream) text += String(chunk);
  const file = JSON.parse(text) as { scenario: { block: { start_ms: number }[] }[] };
  expect(file.scenario[0]?.block[1]?.start_ms).toBe((await block(vulna, 1)).start_ms);
  expect(file.scenario[0]?.block[1]?.start_ms).toBeGreaterThan(8000);
});
