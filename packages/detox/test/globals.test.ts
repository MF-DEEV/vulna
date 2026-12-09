// Detox runs on Jest, whose hooks are globals; setupVulna registers its own
// through them. Bun's test runner keeps its hooks in a module, so they are
// put where Jest has them.
import { afterAll, afterEach, beforeAll, expect, test } from "bun:test";

import { setupVulna } from "../src/index.ts";
import { binary, upstream } from "../../client/test/support.ts";

Object.assign(globalThis, { beforeAll, afterEach, afterAll });

const api = upstream();
const reversed: number[] = [];
const device = {
  getPlatform: () => "android",
  reverseTcpPort: (port: number) => {
    reversed.push(port);
    return Promise.resolve();
  },
  unreverseTcpPort: () => Promise.resolve(),
};

const vulna = setupVulna({
  device,
  start: {
    binary,
    target: api.url,
  },
});

let port = 0;
beforeAll(async () => {
  port = Number(new URL(vulna.proxyUrl).port);
  await vulna.client.addRule({ id: "orders-500", module: "error", status: 500, enabled: false });
});

afterAll(() => api.stop());

const status = async (): Promise<number> => {
  const res = await fetch(`http://127.0.0.1:${String(port)}/api/orders`);
  await res.arrayBuffer();
  return res.status;
};

test("the proxy is the device's own localhost port", () => {
  expect(reversed).toEqual([port]);
  expect(vulna.proxyUrl).toBe(`http://localhost:${String(port)}`);
  expect(vulna.launchArgs()).toEqual({ vulnaProxyUrl: vulna.proxyUrl });
});

test("a test breaks the API", async () => {
  await vulna.arm();
  await vulna.enableRule("orders-500");
  expect(await status()).toBe(500);
});

test("and the next one finds it as it was", async () => {
  expect((await vulna.client.rule("orders-500")).enabled).toBe(false);
  expect((await vulna.client.status()).armed).toBe(false);
  expect(await status()).toBe(200);
});
