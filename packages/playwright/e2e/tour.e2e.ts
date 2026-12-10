import { spawn, type ChildProcess } from "node:child_process";
import { mkdtempSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";

import { expect, test, type Page } from "@playwright/test";

// The panel's first-run tour on `vulna --demo`: it starts by itself, "Show me"
// does every step on the real panel, and undo puts the panel back.

const binary = process.env["VULNA_BIN"] ?? join(import.meta.dirname, "../../../target/debug/vulna");
const chromium = process.env["PLAYWRIGHT_CHROMIUM_PATH"];

let vulna: ChildProcess | undefined;
let dir = "";
let panel = "";

test.describe.configure({ mode: "serial" });
// It starts a Vulna of its own; under `vulna run` (CI's second pass) it would only add time.
test.skip(process.env["VULNA_PANEL_URL"] !== undefined, "runs with its own vulna --demo");

test.beforeAll(async () => {
  dir = mkdtempSync(join(tmpdir(), "vulna-tour-"));
  const env = Object.fromEntries(
    Object.entries(process.env).filter(([key]) => !key.startsWith("VULNA_")),
  );
  vulna = spawn(
    binary,
    [
      "--demo",
      "-q",
      "-p",
      "0",
      "--panel-port",
      "0",
      "--frontend-port",
      "0",
      ...(chromium === undefined ? [] : ["--chromium", chromium]),
    ],
    { cwd: dir, env, stdio: ["ignore", "pipe", "inherit"] },
  );
  if (!vulna.stdout) throw new Error("no stdout from vulna");
  const lines = createInterface({ input: vulna.stdout });
  for await (const line of lines) {
    const match = /^\s+panel\s+(http:\/\/\S+)/.exec(line);
    if (match?.[1]) {
      panel = match[1];
      break;
    }
  }
  expect(panel, "the banner names the panel").not.toBe("");
});

test.afterAll(async () => {
  if (vulna && vulna.exitCode === null) {
    const exited = new Promise((resolve) => vulna?.once("exit", resolve));
    vulna.kill("SIGTERM");
    await exited;
  }
  if (dir) {
    expect(readdirSync(dir), "the demo saves nothing").toEqual([]);
    rmSync(dir, { recursive: true, force: true });
  }
});

interface Status {
  armed: boolean;
  demo: boolean;
  playback: { state: string; scenario: string | null };
  device: { browser: string; chromium: string | null };
}

const status = async (): Promise<Status> =>
  (await (await fetch(`${panel}/api/status`)).json()) as Status;
const rulesOn = async (): Promise<string[]> =>
  ((await (await fetch(`${panel}/api/rules`)).json()) as { id: string; enabled: boolean }[])
    .filter((r) => r.enabled)
    .map((r) => r.id);

async function stepTitle(page: Page): Promise<string> {
  return ((await page.locator("#tour-title").textContent()) ?? "").trim();
}

/** Clicks "Show me" when the step has one, then waits for Next (or Finish). */
async function showMe(page: Page): Promise<void> {
  const show = page.getByRole("button", { name: "Show me" });
  if (await show.isVisible()) await show.click();
  await expect(page.getByRole("button", { name: /^(Next|Finish)$/ })).toBeVisible({
    timeout: 30_000,
  });
}

test("the tour starts by itself and Show me does every step", async ({ page }) => {
  test.setTimeout(180_000);
  const before = await status();
  expect(before.demo).toBe(true);
  expect(before.armed).toBe(false);

  await page.goto(panel);
  const card = page.getByRole("dialog", { name: "Vulna sits between your app and its API" });
  await expect(card).toBeVisible();
  await expect(card).toHaveAttribute("aria-modal", "false");
  await expect(page.locator("#tour-title")).toBeFocused();
  await expect(page.locator(".tour-cursor")).toHaveAttribute("aria-hidden", "true");

  const seen: string[] = [];
  for (let i = 0; i < 20; i++) {
    const title = await stepTitle(page);
    seen.push(title);
    await showMe(page);
    if (title === "Turn ARM on") expect((await status()).armed).toBe(true);
    if (title === "Switch a rule on") expect(await rulesOn()).toContain("items-500");
    if (title === "Open a broken request") {
      await expect(page.locator("#details .d-chip")).toBeVisible();
      await expect(page.locator("#log .row.sel.hit")).toHaveCount(1);
    }
    if (title === "See the app next to its traffic" && (await status()).device.chromium) {
      expect((await status()).device.browser).toBe("running");
    }
    if (title === "Play a scenario") {
      const { playback } = await status();
      expect(playback).toMatchObject({ state: "playing", scenario: "preset:subway-tunnel" });
    }
    const next = page.getByRole("button", { name: /^(Next|Finish)$/ });
    if ((await next.textContent())?.trim() === "Finish") break;
    await next.click();
  }
  expect(seen).toEqual([
    "Vulna sits between your app and its API",
    "Point your app at the proxy",
    "Turn ARM on",
    "Switch a rule on",
    "Watch it break",
    "Open a broken request",
    "See the app next to its traffic",
    "Rewind to a broken request",
    "Play a scenario",
    "Run the same thing in CI",
    "Put Vulna in front of your API",
  ]);

  await page.getByRole("button", { name: "Undo the tour's changes" }).click();
  await expect(
    page.locator(".tour-undo").getByText("Back as it was", { exact: true }),
  ).toBeVisible();
  const after = await status();
  expect(after.armed).toBe(false);
  expect(after.playback.state).toBe("stopped");
  expect(after.device.browser).not.toBe("running");
  expect(await rulesOn()).toEqual([]);

  await page.getByRole("button", { name: "Finish" }).click();
  await expect(page.locator(".tour-card")).toHaveCount(0);

  // Finished: a reload leaves it alone, and ⌘K starts it again.
  await page.reload();
  await expect(page.getByRole("tab", { name: "Monitor" })).toBeVisible();
  await page.waitForTimeout(1500);
  await expect(page.locator(".tour-card")).toHaveCount(0);
  await page.keyboard.press(process.platform === "darwin" ? "Meta+k" : "Control+k");
  await page.getByRole("combobox").fill("tour");
  await page.keyboard.press("Enter");
  await expect(page.locator("#tour-title")).toHaveText("Vulna sits between your app and its API");
});

test("I'll do it waits for the viewer, and Esc skips", async ({ page }) => {
  // As after a reload on the third step.
  await page.goto(panel);
  await page.evaluate(() => {
    localStorage.setItem("vulna.tour", JSON.stringify({ status: "running", step: "arm" }));
  });
  await page.reload();
  await expect(page.locator("#tour-title")).toHaveText("Turn ARM on");
  await page.getByRole("button", { name: "I'll do it" }).click();
  await expect(page.locator(".tour-wait-line")).toContainText("Your turn.");
  await expect(page.locator("button.arm"), "focus goes to the control to use").toBeFocused();
  // The overlay lets the click through to the real switch.
  await page.locator("button.arm").click();
  await expect(page.locator(".tour-done-line")).toHaveText("Armed. Rules now apply to traffic.");
  expect((await status()).armed).toBe(true);

  await page.locator("#tour-title").focus();
  await page.keyboard.press("Escape");
  await expect(page.locator(".tour-card")).toHaveCount(0);
  await page.reload();
  await expect(page.getByRole("tab", { name: "Monitor" })).toBeVisible();
  await page.waitForTimeout(1500);
  await expect(page.locator(".tour-card"), "skipped under --demo stays skipped").toHaveCount(0);
  await fetch(`${panel}/api/arm`, {
    method: "PUT",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ armed: false }),
  });
});
