import { join } from "node:path";

import { defineConfig } from "@playwright/test";
import type { VulnaOptions } from "@vulna/playwright";

const shop = join(import.meta.dirname, "../../../examples/shop");
const webPort = Number(process.env["SHOP_WEB_PORT"] ?? 19210);
const apiPort = Number(process.env["SHOP_API_PORT"] ?? 19211);
// Under `vulna run` every worker shares that one Vulna, so they take turns.
const attached = process.env["VULNA_PANEL_URL"] !== undefined;
const chromium = process.env["PLAYWRIGHT_CHROMIUM_PATH"];

export default defineConfig<VulnaOptions>({
  testDir: ".",
  testMatch: "*.e2e.ts",
  outputDir: join(import.meta.dirname, "test-results"),
  workers: attached ? 1 : 2,
  timeout: 45_000,
  forbidOnly: process.env["CI"] !== undefined,
  reporter:
    process.env["CI"] === undefined
      ? "list"
      : [
          ["list"],
          ["html", { open: "never", outputFolder: join(import.meta.dirname, "playwright-report") }],
        ],
  use: {
    baseURL: `http://127.0.0.1:${String(webPort)}`,
    vulnaStart: {
      binary: process.env["VULNA_BIN"] ?? join(import.meta.dirname, "../../../target/debug/vulna"),
      target: `http://127.0.0.1:${String(apiPort)}`,
      config: join(shop, "vulna.toml"),
      args: ["--frontend", `http://127.0.0.1:${String(webPort)}`, "--frontend-port", "0"],
    },
    ...(chromium === undefined ? {} : { launchOptions: { executablePath: chromium } }),
  },
  webServer: {
    command: `bun ${join(shop, "server.ts")}`,
    url: `http://127.0.0.1:${String(webPort)}/config.json`,
    env: { SHOP_WEB_PORT: String(webPort), SHOP_API_PORT: String(apiPort) },
  },
});
