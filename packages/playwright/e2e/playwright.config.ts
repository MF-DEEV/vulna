import { join } from "node:path";

import { defineConfig } from "@playwright/test";
import type { VulnaOptions } from "@vulna/playwright";

const pagePort = Number(process.env["DEMO_PAGE_PORT"] ?? 19130);
const apiPort = Number(process.env["DEMO_API_PORT"] ?? 19131);
// Under `vulna run` every worker shares that one Vulna, so they take turns.
const attached = process.env["VULNA_PANEL_URL"] !== undefined;
const chromium = process.env["PLAYWRIGHT_CHROMIUM_PATH"];

export default defineConfig<VulnaOptions>({
  testDir: ".",
  testMatch: "*.e2e.ts",
  outputDir: join(import.meta.dirname, "test-results"),
  workers: attached ? 1 : 2,
  forbidOnly: process.env["CI"] !== undefined,
  reporter:
    process.env["CI"] === undefined
      ? "list"
      : [
          ["list"],
          ["html", { open: "never", outputFolder: join(import.meta.dirname, "playwright-report") }],
        ],
  use: {
    baseURL: `http://127.0.0.1:${String(pagePort)}`,
    vulnaStart: {
      binary: process.env["VULNA_BIN"] ?? join(import.meta.dirname, "../../../target/debug/vulna"),
      target: `http://127.0.0.1:${String(apiPort)}`,
      config: join(import.meta.dirname, "vulna.toml"),
    },
    ...(chromium === undefined ? {} : { launchOptions: { executablePath: chromium } }),
  },
  webServer: {
    command: `bun ${join(import.meta.dirname, "demo.ts")}`,
    url: `http://127.0.0.1:${String(pagePort)}`,
    env: { DEMO_PAGE_PORT: String(pagePort), DEMO_API_PORT: String(apiPort) },
  },
});
