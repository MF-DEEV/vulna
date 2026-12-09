import { VulnaClient, VulnaScope, startVulna } from "@vulna/client";
import type { RunningVulna, StartOptions } from "@vulna/client";

export * from "@vulna/client";

/** The parts of Detox's `device` the helper uses. */
export interface DetoxDevice {
  getPlatform(): string;
  reverseTcpPort?(port: number): Promise<void>;
  unreverseTcpPort?(port: number): Promise<void>;
}

type Hook = (fn: () => Promise<void>, timeout?: number) => void;

/** The test runner's lifecycle hooks; Jest's globals by default. */
export interface Hooks {
  beforeAll: Hook;
  afterEach: Hook;
  afterAll: Hook;
}

export interface VulnaDetoxOptions {
  /** Attach to a running Vulna by its panel address; `VULNA_PANEL_URL` when left out. */
  url?: string;
  /** Otherwise start one for the test file, with these options. */
  start?: StartOptions;
  /** Detox's `device`; the global one when left out. */
  device?: DetoxDevice;
  /**
   * On Android, make the proxy's port the device's own `localhost` port with
   * `adb reverse`, so the app reaches it as it would on the machine. On by
   * default.
   */
  reverse?: boolean;
  hooks?: Hooks;
  /** How long setting up and tearing down may take, in milliseconds. */
  timeoutMs?: number;
}

/**
 * Vulna for a Detox test file. Rules, scenarios, ARM and capture changed
 * through it are put back after each test.
 */
export class VulnaDetox extends VulnaScope {
  #proxyUrl: string | undefined;
  #panelUrl: string | undefined;

  /** Where the app sends its API calls, as the device sees it. */
  get proxyUrl(): string {
    if (this.#proxyUrl === undefined) {
      throw new Error("Vulna isn't set up yet; use it inside a test or a hook after beforeAll");
    }
    return this.#proxyUrl;
  }

  get panelUrl(): string {
    if (this.#panelUrl === undefined) {
      throw new Error("Vulna isn't set up yet; use it inside a test or a hook after beforeAll");
    }
    return this.#panelUrl;
  }

  /** Launch arguments that tell the app where the proxy is: `device.launchApp({ launchArgs })`. */
  launchArgs(): { vulnaProxyUrl: string } {
    return { vulnaProxyUrl: this.proxyUrl };
  }

  /** @internal */
  connect(proxyUrl: string, panelUrl: string): void {
    this.#proxyUrl = proxyUrl;
    this.#panelUrl = panelUrl;
  }
}

/**
 * Sets Vulna up for the test file: attaches to the Vulna `vulna run`
 * started (or `url` names), or starts one, in `beforeAll`; puts back what a
 * test changed in `afterEach`; and stops what it started in `afterAll`.
 * Call it at the top of the file, like Detox's own setup.
 */
export function setupVulna(options: VulnaDetoxOptions = {}): VulnaDetox {
  const hooks = options.hooks ?? jestHooks();
  const timeout = options.timeoutMs ?? 30_000;
  const url = options.url ?? process.env["VULNA_PANEL_URL"];
  if (url === undefined && options.start === undefined) {
    throw new Error(
      "no Vulna to use: run the tests under `vulna run`, or pass `url` or `start` to setupVulna",
    );
  }
  let running: RunningVulna | undefined;
  let reversed: { device: DetoxDevice; port: number } | undefined;
  let client = url === undefined ? undefined : new VulnaClient({ url });
  const vulna = new VulnaDetox(() => {
    if (client === undefined) {
      throw new Error("Vulna isn't set up yet; use it inside a test or a hook after beforeAll");
    }
    return client;
  });

  hooks.beforeAll(async () => {
    let proxyUrl: string;
    if (client === undefined) {
      running = await startVulna(options.start ?? {});
      client = running.client;
      proxyUrl = running.proxyUrl;
    } else {
      const status = await client.ready({ timeoutMs: timeout });
      const fromRun = options.url === undefined ? process.env["VULNA_PROXY_URL"] : undefined;
      proxyUrl = fromRun ?? status.proxy_url;
    }
    const device = options.device ?? globalDevice();
    if (options.reverse !== false && device?.getPlatform() === "android" && device.reverseTcpPort) {
      const port = Number(new URL(proxyUrl).port);
      await device.reverseTcpPort(port);
      reversed = { device, port };
      proxyUrl = `http://localhost:${String(port)}`;
    }
    vulna.connect(proxyUrl, client.url);
  }, timeout);

  hooks.afterEach(() => vulna.restore(), timeout);

  hooks.afterAll(async () => {
    try {
      if (reversed?.device.unreverseTcpPort) {
        await reversed.device.unreverseTcpPort(reversed.port);
      }
    } finally {
      await running?.stop();
    }
  }, timeout);

  return vulna;
}

function jestHooks(): Hooks {
  const scope = globalThis as Partial<Hooks>;
  const { beforeAll, afterEach, afterAll } = scope;
  if (beforeAll === undefined || afterEach === undefined || afterAll === undefined) {
    throw new Error("no beforeAll/afterEach/afterAll globals; pass `hooks` to setupVulna");
  }
  return { beforeAll, afterEach, afterAll };
}

function globalDevice(): DetoxDevice | undefined {
  return (globalThis as { device?: DetoxDevice }).device;
}
