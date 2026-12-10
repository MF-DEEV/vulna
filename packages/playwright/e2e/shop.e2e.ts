import type { Page } from "@playwright/test";
import { expect, test } from "@vulna/playwright";
import type { VulnaFixture } from "@vulna/playwright";

// The Halftone shop in examples/shop, broken with the rules in its vulna.toml.

async function open(page: Page, vulna: VulnaFixture, path = "/"): Promise<void> {
  const join = path.includes("?") ? "&" : "?";
  await page.goto(`${path}${join}api=${encodeURIComponent(vulna.proxyUrl)}`);
}

async function ordersFor(vulna: VulnaFixture, email: string): Promise<number> {
  const res = await fetch(`${vulna.proxyUrl}/api/orders?email=${encodeURIComponent(email)}`);
  return ((await res.json()) as { items: unknown[] }).items.length;
}

async function checkout(page: Page, email: string): Promise<void> {
  await page.getByRole("button", { name: "Add to cart" }).click();
  await page.getByRole("link", { name: "Go to cart" }).click();
  await page.getByRole("link", { name: "Check out" }).click();
  await page.getByLabel("Full name").fill("Ada Lovelace");
  await page.getByLabel("Email").fill(email);
  await page.getByLabel("Street and number").fill("1 Analytical Way");
  await page.getByLabel("City").fill("Dublin");
  await page.getByLabel("Postcode").fill("D01 F5P2");
  await page.getByLabel("Card number").fill("4242 4242 4242 4242");
}

const email = () => `${crypto.randomUUID().slice(0, 8)}@example.com`;

test.describe("through Vulna", () => {
  test("the shop lists its prints through the proxy", async ({ page, vulna }) => {
    await open(page, vulna);
    await expect(page.getByText("12 prints")).toBeVisible();
    await expect
      .poll(async () => (await vulna.client.events({ limit: 100 })).map((e) => e.path))
      .toEqual(expect.arrayContaining(["/api/products", "/img/tide-03-thumb.png"]));
  });

  test("a rule turns the catalogue into a 500 for one test", async ({ page, vulna }) => {
    await vulna.arm();
    await vulna.enableRule("catalog-500");
    await open(page, vulna);
    await expect(
      page.getByRole("heading", { name: "Something went wrong on our side" }),
    ).toBeVisible();
    await expect(page.getByText("The server answered 500.")).toBeVisible();
  });

  test("the next test gets the rule back as it was", async ({ page, vulna }) => {
    await open(page, vulna);
    await expect(page.getByText("12 prints")).toBeVisible();
    expect((await vulna.client.rule("catalog-500")).enabled).toBe(false);
    expect((await vulna.client.status()).armed).toBe(false);
  });

  test("a scenario slows the shop down, then takes the catalogue out", async ({ page, vulna }) => {
    await vulna.addScenario({
      id: "outage",
      name: "Outage",
      block: [
        {
          name: "slow",
          track: "network",
          start_ms: 0,
          duration_ms: 4000,
          module: "latency",
          delay_ms: 400,
        },
        {
          name: "down",
          track: "api",
          start_ms: 4000,
          duration_ms: 8000,
          module: "error",
          path: "/api/products",
          status: 500,
        },
      ],
    });
    await open(page, vulna);
    await expect(page.getByText("12 prints")).toBeVisible();
    const [last] = await vulna.client.events({ limit: 1 });
    const slow = vulna.client.waitForBlock("slow");
    await vulna.play("outage");
    await slow;
    await page.getByRole("button", { name: "Landscape" }).click();
    await expect(page.getByText("5 prints")).toBeVisible();
    const slowed = (await vulna.client.events({ after: last?.seq ?? 0 })).find((e) =>
      e.path.startsWith("/api/products"),
    );
    expect(slowed?.applied.some((a) => a.scenario?.scenario === "outage")).toBe(true);

    await vulna.client.waitForBlock("down");
    await page.getByRole("button", { name: "Abstract" }).click();
    await expect(
      page.getByRole("heading", { name: "Something went wrong on our side" }),
    ).toBeVisible();
  });

  test("the shop's flash sale slows the catalogue down", async ({ page, vulna }) => {
    const [last] = await vulna.client.events({ limit: 1 });
    const rush = vulna.client.waitForBlock("rush");
    await vulna.play("flash-sale");
    await rush;
    await open(page, vulna);
    await expect(page.getByText("12 prints")).toBeVisible();
    const events = await vulna.client.events({ after: last?.seq ?? 0 });
    const catalogue = events.find((e) => e.path === "/api/products");
    expect(catalogue?.applied.some((a) => a.scenario?.scenario === "flash-sale")).toBe(true);
  });

  test("the subway tunnel cuts the shop off", async ({ page, vulna }) => {
    await vulna.play("preset:subway-tunnel", { atMs: 30_000 });
    await vulna.client.waitForBlock("tunnel");
    await open(page, vulna);
    await expect(page.getByRole("heading", { name: "Can't reach the shop" })).toBeVisible();
  });
});

test.describe("states", () => {
  test("slow answers show skeletons, then the prints", async ({ page, vulna }) => {
    await vulna.arm();
    await vulna.enableRule("slow-catalog");
    await open(page, vulna);
    await expect(page.getByRole("status").filter({ hasText: "Loading prints…" })).toBeVisible();
    await expect(page.locator(".skeleton").first()).toBeVisible();
    await expect(page.getByText("12 prints")).toBeVisible();
  });

  test("a 503 is retried twice, then Try again works once it's back", async ({ page, vulna }) => {
    await vulna.arm();
    await vulna.patchRule("catalog-busy", { enabled: true, probability: 100 });
    const [last] = await vulna.client.events({ limit: 1 });
    await open(page, vulna);
    await expect(page.getByText("Still trying, attempt 2 of 3…")).toBeVisible();
    await expect(
      page.getByRole("heading", { name: "Something went wrong on our side" }),
    ).toBeVisible();
    const tries = (await vulna.client.events({ after: last?.seq ?? 0 })).filter(
      (e) => e.path === "/api/products",
    );
    expect(tries).toHaveLength(3);

    await vulna.disableRule("catalog-busy");
    await page.getByRole("button", { name: "Try again" }).click();
    await expect(page.getByText("12 prints")).toBeVisible();
  });

  test("a search with no results says so and can be cleared", async ({ page, vulna }) => {
    await open(page, vulna);
    await page.getByRole("searchbox", { name: "Search prints" }).fill("zzz");
    await expect(page.getByRole("heading", { name: "No prints match “zzz”" })).toBeVisible();
    await page.getByRole("button", { name: "Clear search" }).click();
    await expect(page.getByText("12 prints")).toBeVisible();
  });

  test("images that fail show a note in their place", async ({ page, vulna }) => {
    await vulna.arm();
    await vulna.patchRule("images-404", { enabled: true, probability: 100 });
    await open(page, vulna);
    await expect(page.getByText("12 prints")).toBeVisible();
    await expect(page.getByText("Image didn't load").first()).toBeVisible();
  });

  test("a product that never answers times out with a message", async ({ page, vulna }) => {
    await vulna.arm();
    await vulna.enableRule("product-hang");
    await open(page, vulna, "/p/orbit");
    await expect(page.getByText("Loading print…")).toBeVisible();
    await expect(
      page.getByRole("heading", { name: "The shop is taking too long to answer" }),
    ).toBeVisible({ timeout: 8000 });
  });

  test("a list with some broken items still shows the rest", async ({ page, vulna }) => {
    await vulna.arm();
    await vulna.addRule({
      id: "drop-one-id",
      module: "mutate",
      path: "/api/products",
      mutations: ["missing_key"],
      rate: 1,
      seed: 1,
    });
    const errors: Error[] = [];
    page.on("pageerror", (err) => errors.push(err));
    await open(page, vulna);
    // Seed 1 takes the id off Blue Dots and the price off Low Sun.
    await expect(page.getByText("11 prints")).toBeVisible();
    await expect(
      page.getByText("1 more couldn't be shown because their data was broken."),
    ).toBeVisible();
    await expect(page.getByRole("link", { name: /Low Sun.*Price unknown/ })).toBeVisible();
    expect(errors).toEqual([]);
  });
});

test.describe("things to find", () => {
  test("1. reviews that never answer load forever", async ({ page, vulna }) => {
    await vulna.arm();
    await vulna.enableRule("reviews-hang");
    await open(page, vulna, "/p/orbit");
    await expect(page.getByRole("heading", { name: "Orbit" })).toBeVisible();
    await page.waitForTimeout(6000);
    await expect(page.getByText("Loading reviews…")).toBeVisible();
  });

  test("2. a null price leaves the product page loading", async ({ page, vulna }) => {
    await vulna.arm();
    await vulna.patchRule("product-junk", { enabled: true, mutations: ["null"], rate: 100 });
    const crash = page.waitForEvent("pageerror");
    await open(page, vulna, "/p/orbit");
    expect((await crash).message).toMatch(/toFixed/);
    await expect(page.getByText("Loading print…")).toBeVisible();
  });

  test("3a. a double click on a slow checkout places two orders", async ({ page, vulna }) => {
    const me = email();
    await vulna.arm();
    await vulna.enableRule("checkout-slow");
    await open(page, vulna, "/p/orbit");
    await checkout(page, me);
    const place = page.getByRole("button", { name: "Place order" });
    await place.click();
    await expect(page.getByText("Placing your order…")).toBeVisible();
    await place.click();
    await expect(page.getByRole("heading", { name: "Thank you, Ada Lovelace" })).toBeVisible({
      timeout: 10_000,
    });
    await expect.poll(() => ordersFor(vulna, me)).toBe(2);
  });

  test("3b. a lost answer says no order was placed, but there is one", async ({ page, vulna }) => {
    const me = email();
    await vulna.arm();
    await vulna.enableRule("checkout-502");
    await open(page, vulna, "/p/orbit");
    await checkout(page, me);
    await page.getByRole("button", { name: "Place order" }).click();
    await expect(page.getByRole("alert")).toHaveText(
      "We couldn't place your order. You haven't been charged, so try again.",
    );
    expect(await ordersFor(vulna, me)).toBe(1);
  });

  test("4. the offline banner misses an API that is down", async ({ page, vulna }) => {
    await vulna.arm();
    await vulna.enableRule("api-down");
    await open(page, vulna);
    await expect(page.getByRole("heading", { name: "Can't reach the shop" })).toBeVisible();
    await expect(page.getByText("You're offline")).toBeHidden();
  });

  test("5. a slow answer for an older search replaces the newer one", async ({ page, vulna }) => {
    await open(page, vulna);
    await expect(page.getByText("12 prints")).toBeVisible();
    await vulna.arm();
    await vulna.addRule({
      id: "slow-search",
      module: "latency",
      path: "/api/products",
      delay_ms: 2000,
    });
    const search = page.getByRole("searchbox", { name: "Search prints" });
    const first = page.waitForRequest((req) => req.url().endsWith("/api/products?q=s"));
    await search.pressSequentially("s");
    await first;
    // Let it reach Vulna and start its delay before the rule goes off.
    await page.waitForTimeout(300);
    await vulna.disableRule("slow-search");
    await search.pressSequentially("un");
    await expect(page.getByText("2 prints")).toBeVisible();
    await expect(page.getByRole("link", { name: /Tide 03/ })).toBeVisible({ timeout: 5000 });
    await expect(search).toHaveValue("sun");
  });
});

test("the Device view frames the shop next to its traffic", async ({ page, vulna }) => {
  const status = await vulna.client.status();
  test.skip(status.frontend === null, "this Vulna runs without --frontend");
  const panel = await (await fetch(vulna.panelUrl)).text();
  test.skip(
    !panel.includes("<script") && process.env["CI"] === undefined,
    "this Vulna was built without the panel",
  );

  await vulna.arm();
  await vulna.enableRule("catalog-500");
  // As someone who has seen the first-run tour (tour.e2e.ts covers it).
  await page.addInitScript(() => {
    localStorage.setItem("vulna.tour", JSON.stringify({ status: "finished" }));
  });
  await page.goto(`${vulna.panelUrl}/#/device`);
  await page.getByRole("radio", { name: "Frame" }).check();
  const address = page.getByRole("textbox", { name: "Address in your app" });
  await address.fill(`/?api=${encodeURIComponent(vulna.proxyUrl)}`);
  await address.press("Enter");
  const app = page.frameLocator("iframe.dv-frame");
  await expect(
    app.getByRole("heading", { name: "Something went wrong on our side" }),
  ).toBeVisible();
  // The request log next to the screen; the Monitor's cards, hidden here, name the path too.
  const log = page.getByRole("listbox", { name: /^Requests, newest first/ });
  await expect(log.getByText("/api/products").first()).toBeVisible();
});
