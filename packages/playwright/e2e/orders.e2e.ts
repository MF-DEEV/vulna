import { expect, test } from "@vulna/playwright";

test.beforeEach(async ({ page, vulna }) => {
  await page.goto(`/?api=${encodeURIComponent(vulna.proxyUrl)}`);
});

test("the app lists orders through Vulna", async ({ page, vulna }) => {
  await expect(page.getByRole("status")).toHaveText("3 orders");
  const [request] = await vulna.client.events({ limit: 1 });
  expect(request?.path).toBe("/api/orders");
});

test("a rule turns the orders into a 500 for one test", async ({ page, vulna }) => {
  await vulna.arm();
  await vulna.enableRule("orders-500");
  await page.getByRole("button", { name: "Reload" }).click();
  await expect(page.getByRole("status")).toHaveText("Could not load orders (500)");
});

test("the next test gets the rule back as it was", async ({ page, vulna }) => {
  await expect(page.getByRole("status")).toHaveText("3 orders");
  const rule = await vulna.client.rule("orders-500");
  expect(rule.enabled).toBe(false);
  expect((await vulna.client.status()).armed).toBe(false);
});

test("a scenario slows the app down, then takes the API out", async ({ page, vulna }) => {
  await vulna.play("outage");
  await vulna.client.waitForBlock("slow");
  const started = Date.now();
  await page.getByRole("button", { name: "Reload" }).click();
  await expect(page.getByRole("status")).toHaveText("3 orders");
  expect(Date.now() - started).toBeGreaterThanOrEqual(300);

  await vulna.client.waitForBlock("down");
  await page.getByRole("button", { name: "Reload" }).click();
  await expect(page.getByRole("status")).toHaveText("Could not load orders (503)");
});

test("the subway tunnel cuts the connection", async ({ page, vulna }) => {
  await vulna.play("preset:subway-tunnel", { atMs: 30_000 });
  await vulna.client.waitForBlock("tunnel");
  await page.getByRole("button", { name: "Reload" }).click();
  await expect(page.getByRole("status")).toHaveText("No connection");
});
