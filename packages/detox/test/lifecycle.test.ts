import { afterAll, expect, test } from "bun:test";

import { startVulna } from "@vulna/client";
import { setupVulna } from "../src/index.ts";
import type { Hooks } from "../src/index.ts";
import { binary, upstream } from "../../client/test/support.ts";

type Fn = () => Promise<void>;

/** Hooks the test drives by hand, to check each step. */
function recordedHooks(): Hooks & {
  run: (hook: "beforeAll" | "afterEach" | "afterAll") => Promise<void>;
} {
  const fns: Record<string, Fn[]> = { beforeAll: [], afterEach: [], afterAll: [] };
  return {
    beforeAll: (fn) => fns["beforeAll"]?.push(fn),
    afterEach: (fn) => fns["afterEach"]?.push(fn),
    afterAll: (fn) => fns["afterAll"]?.push(fn),
    run: async (hook) => {
      for (const fn of fns[hook] ?? []) {
        await fn();
      }
    },
  };
}

const api = upstream();
afterAll(() => api.stop());

const alive = (pid: number): boolean => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

test("starts Vulna, undoes each test, and stops it with the reverse", async () => {
  const hooks = recordedHooks();
  const calls: string[] = [];
  const vulna = setupVulna({
    hooks,
    start: { binary, target: api.url },
    device: {
      getPlatform: () => "android",
      reverseTcpPort: (port) => {
        calls.push(`reverse ${String(port)}`);
        return Promise.resolve();
      },
      unreverseTcpPort: (port) => {
        calls.push(`unreverse ${String(port)}`);
        return Promise.resolve();
      },
    },
  });
  expect(() => vulna.proxyUrl).toThrow("isn't set up yet");

  await hooks.run("beforeAll");
  const port = new URL(vulna.proxyUrl).port;
  expect(calls).toEqual([`reverse ${port}`]);
  const panel = vulna.panelUrl;
  expect((await vulna.client.status()).armed).toBe(false);

  await vulna.addRule({ id: "slow", module: "latency", delay_ms: 1 });
  await vulna.play("preset:bad-data");
  await hooks.run("afterEach");
  expect(await vulna.client.rules()).toEqual([]);
  expect((await vulna.client.playback()).state).toBe("stopped");

  const pid = listener(panel);
  expect(pid).toBeGreaterThan(0);
  await hooks.run("afterAll");
  expect(calls).toEqual([`reverse ${port}`, `unreverse ${port}`]);
  expect(alive(pid)).toBe(false);
});

test("attaches to a running Vulna, and leaves an iOS device alone", async () => {
  const running = await startVulna({ binary, target: api.url });
  try {
    const hooks = recordedHooks();
    const vulna = setupVulna({
      hooks,
      url: running.panelUrl,
      device: { getPlatform: () => "ios" },
    });
    await hooks.run("beforeAll");
    expect(vulna.panelUrl).toBe(running.panelUrl);
    expect(vulna.proxyUrl).toBe(running.proxyUrl.replace("127.0.0.1", "localhost"));
    await vulna.arm();
    await hooks.run("afterEach");
    await hooks.run("afterAll");
    expect((await running.client.status()).armed).toBe(false);
    expect(alive(running.pid)).toBe(true);
  } finally {
    await running.stop();
  }
});

test("says what is missing", () => {
  const before = process.env["VULNA_PANEL_URL"];
  delete process.env["VULNA_PANEL_URL"];
  try {
    expect(() => setupVulna({ hooks: recordedHooks() })).toThrow("no Vulna to use");
  } finally {
    if (before !== undefined) {
      process.env["VULNA_PANEL_URL"] = before;
    }
  }
});

/** The process listening on the port of `url`. */
function listener(url: string): number {
  const port = new URL(url).port;
  const out = Bun.spawnSync(["lsof", "-t", `-iTCP:${port}`, "-sTCP:LISTEN"]).stdout.toString();
  return Number(out.trim().split("\n")[0]);
}
