import { test as base } from "@playwright/test";
import { VulnaClient, VulnaScope, startVulna } from "@vulna/client";
import type { RunningVulna, StartOptions } from "@vulna/client";

export { expect } from "@playwright/test";
export * from "@vulna/client";

/** A Vulna a worker uses: one it started, or one it attached to. */
export interface VulnaServer {
  readonly client: VulnaClient;
  /** Where the app sends its API calls. */
  readonly proxyUrl: string;
  /** The panel, with the control API under `/api`. */
  readonly panelUrl: string;
}

/** The `vulna` fixture: a scope whose changes are undone after the test. */
export interface VulnaFixture extends VulnaScope {
  readonly proxyUrl: string;
  readonly panelUrl: string;
}

export interface VulnaOptions {
  /**
   * Attach to a Vulna that already runs, by its panel address.
   * `VULNA_PANEL_URL` (which `vulna run` sets) when left out.
   */
  vulnaUrl: string | undefined;
  /** Otherwise start one per worker, with these options. */
  vulnaStart: StartOptions | undefined;
}

interface WorkerFixtures extends VulnaOptions {
  vulnaServer: VulnaServer;
}

interface TestFixtures {
  vulna: VulnaFixture;
}

/**
 * Playwright's `test`, with a `vulna` fixture. Each worker attaches to the
 * Vulna that `vulna run` started (or `vulnaUrl` names), or starts its own
 * from `vulnaStart`. Rules, scenarios, ARM and capture changed through the
 * fixture are put back after each test, and a failed test gets the requests
 * it made attached as `vulna-requests.json`.
 */
export const test = base.extend<TestFixtures, WorkerFixtures>({
  vulnaUrl: [undefined, { scope: "worker", option: true }],
  vulnaStart: [undefined, { scope: "worker", option: true }],

  vulnaServer: [
    async ({ vulnaUrl, vulnaStart }, use) => {
      const url = vulnaUrl ?? process.env["VULNA_PANEL_URL"];
      if (url !== undefined) {
        const client = new VulnaClient({ url });
        const status = await client.ready();
        // `vulna run` gives the proxy's address too; another Vulna's comes from its status.
        const fromRun = vulnaUrl === undefined ? process.env["VULNA_PROXY_URL"] : undefined;
        await use({ client, proxyUrl: fromRun ?? status.proxy_url, panelUrl: client.url });
        return;
      }
      if (vulnaStart === undefined) {
        throw new Error(
          "no Vulna to use: run the tests under `vulna run`, or set the `vulnaUrl` or `vulnaStart` option",
        );
      }
      const running: RunningVulna = await startVulna(vulnaStart);
      try {
        await use(running);
      } finally {
        await running.stop();
      }
    },
    { scope: "worker" },
  ],

  vulna: async ({ vulnaServer }, use, testInfo) => {
    const { client, proxyUrl, panelUrl } = vulnaServer;
    const [last] = await client.events({ limit: 1 });
    const scope = Object.assign(new VulnaScope(client), { proxyUrl, panelUrl });
    try {
      await use(scope);
    } finally {
      if (testInfo.status !== testInfo.expectedStatus) {
        const requests = await client.events({ after: last?.seq ?? 0 }).catch(() => []);
        await testInfo.attach("vulna-requests.json", {
          body: JSON.stringify(requests, null, 2),
          contentType: "application/json",
        });
      }
      await scope.restore();
    }
  },
});
