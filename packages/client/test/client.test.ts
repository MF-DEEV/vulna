import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { writeFileSync } from "node:fs";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { VulnaClient, VulnaError, VulnaScope, startVulna } from "../src/index.ts";
import type { RunningVulna } from "../src/index.ts";
import { binary, upstream } from "./support.ts";

const CONFIG = `
[[rule]]
id = "orders-500"
module = "error"
path = "/api/orders/**"
status = 500
enabled = false

[[scenario]]
id = "blink"

[[scenario.block]]
name = "slow"
track = "network"
start_ms = 0
duration_ms = 400
module = "latency"
delay_ms = 1

[[scenario.block]]
name = "down"
track = "api"
start_ms = 400
duration_ms = 400
module = "error"
status = 503
`;

let api: ReturnType<typeof upstream>;
let vulna: RunningVulna;
let config: string;

beforeAll(async () => {
  api = upstream();
  const dir = mkdtempSync(join(tmpdir(), "vulna-client-"));
  config = join(dir, "vulna.toml");
  writeFileSync(config, CONFIG);
  vulna = await startVulna({ binary, target: api.url, config });
});

afterAll(async () => {
  expect(await vulna.stop()).toBe(143);
  await api.stop();
});

const get = async (path: string): Promise<number> => {
  const res = await fetch(`${vulna.proxyUrl}${path}`);
  await res.arrayBuffer();
  return res.status;
};

describe("VulnaClient", () => {
  test("reads the status and switches ARM", async () => {
    const status = await vulna.client.status();
    expect(status.armed).toBe(false);
    expect(status.config_path).toBeNull();
    expect((await vulna.client.arm()).armed).toBe(true);
    expect((await vulna.client.disarm()).armed).toBe(false);
  });

  test("defaults to VULNA_PANEL_URL", () => {
    const before = process.env["VULNA_PANEL_URL"];
    process.env["VULNA_PANEL_URL"] = "http://127.0.0.1:1/";
    try {
      expect(new VulnaClient().url).toBe("http://127.0.0.1:1");
    } finally {
      if (before === undefined) {
        delete process.env["VULNA_PANEL_URL"];
      } else {
        process.env["VULNA_PANEL_URL"] = before;
      }
    }
  });

  test("edits rules, and the proxy follows", async () => {
    const client = vulna.client;
    await client.arm();
    expect(await get("/api/orders/1")).toBe(200);
    const enabled = await client.enableRule("orders-500");
    expect(enabled.enabled).toBe(true);
    expect(await get("/api/orders/1")).toBe(500);
    const patched = await client.patchRule("orders-500", { status: 502 });
    expect(patched).toMatchObject({ module: "error", status: 502, enabled: true });
    expect(await get("/api/orders/1")).toBe(502);
    await client.disableRule("orders-500");
    expect(await get("/api/orders/1")).toBe(200);

    const added = await client.addRule({ id: "slow", module: "latency", delay_ms: 5 });
    expect(added).toMatchObject({ path: "**", enabled: true, jitter_ms: 0, probability: 100 });
    await client.deleteRule("slow");
    expect((await client.rules()).map((r) => r.id)).toEqual(["orders-500"]);
    await client.disarm();
  });

  test("turns API errors into VulnaError", async () => {
    const err = await vulna.client
      .addRule({ id: "bad", module: "error", status: 302 })
      .catch((e: unknown) => e);
    expect(err).toBeInstanceOf(VulnaError);
    expect((err as VulnaError).status).toBe(422);
    expect((err as VulnaError).field).toBe("status");
    const missing = await vulna.client.rule("nope").catch((e: unknown) => e);
    expect((missing as VulnaError).status).toBe(404);
    const down = await new VulnaClient({ url: "http://127.0.0.1:9" })
      .status()
      .catch((e: unknown) => e);
    expect((down as VulnaError).status).toBe(0);
  });

  test("plays a scenario and waits for its blocks", async () => {
    const client = vulna.client;
    const started = await client.play("blink");
    expect(started.state).toBe("playing");
    const down = await client.waitForBlock("down", { timeoutMs: 5000 });
    expect(down.active).toEqual([1]);
    expect(await get("/x")).toBe(503);
    const stopped = await client.waitForStop({ timeoutMs: 5000 });
    expect(stopped.scenario).toBeNull();
    expect(await get("/x")).toBe(200);
    await client.disarm();
  });

  test("a block wait times out with a clear error", async () => {
    const err = await vulna.client
      .waitForBlock(0, { scenario: "blink", timeoutMs: 300 })
      .catch((e: unknown) => e);
    expect(err).toBeInstanceOf(VulnaError);
    expect(String(err)).toContain("within 300 ms");
    const unknown = await vulna.client
      .waitForBlock("nope", { scenario: "blink" })
      .catch((e: unknown) => e);
    expect(String(unknown)).toContain("no block named `nope`");
  });

  test("reads events and the report", async () => {
    const client = vulna.client;
    const [last] = await client.events({ limit: 1 });
    await get("/report-me");
    const events = await client.events({ after: last?.seq ?? 0 });
    expect(events.map((e) => e.path)).toEqual(["/report-me"]);
    const report = await client.report();
    expect(report.report_version).toBe(1);
    expect(report.totals.requests).toBeGreaterThan(5);
    expect(report.run).toBeNull();
    expect(await client.reportText("markdown")).toStartWith("## Vulna report");
    expect(await client.reportText("junit")).toStartWith("<?xml");
    const har = (await client.har()) as { log: { entries: unknown[] } };
    expect(har.log.entries.length).toBe(report.totals.requests);
  });
});

describe("VulnaScope", () => {
  test("puts rules, ARM, capture and scenarios back", async () => {
    const client = vulna.client;
    const rulesBefore = await client.rules();
    const scope = new VulnaScope(client);
    await scope.enableRule("orders-500");
    await scope.addRule({ id: "temp", module: "latency", delay_ms: 1 });
    await scope.deleteRule("orders-500");
    await scope.addScenario({
      id: "mine",
      block: [{ track: "api", start_ms: 0, duration_ms: 1000, rules: ["temp"] }],
    });
    await scope.setCapture(true);
    await scope.play("mine");
    expect((await client.status()).armed).toBe(true);

    await scope.restore();
    const status = await client.status();
    expect(status.armed).toBe(false);
    expect(status.capture.enabled).toBe(false);
    expect(status.playback.state).toBe("stopped");
    expect(await client.rules()).toEqual(rulesBefore);
    expect((await client.scenarios()).map((s) => s.id)).toEqual(["blink"]);
    // A second restore has nothing left to do.
    await scope.restore();
  });

  test("brings back the scenario that played before", async () => {
    const client = vulna.client;
    await client.play("preset:subway-tunnel");
    const scope = new VulnaScope(client);
    await scope.play("blink");
    await new Promise((resolve) => setTimeout(resolve, 200));
    await scope.restore();
    const playback = await client.playback();
    expect(playback.scenario).toBe("preset:subway-tunnel");
    expect(playback.state).toBe("playing");
    expect(playback.position_ms).toBeGreaterThanOrEqual(200);
    await client.stop();
    await client.disarm();
  });
});

test("startVulna says why Vulna didn't start", async () => {
  const err = await startVulna({
    binary,
    target: api.url,
    scenario: "nope",
    timeoutMs: 5000,
  }).catch((e: unknown) => e);
  expect(String(err)).toContain("Vulna didn't start");
  const missing = await startVulna({ binary: "/nonexistent/vulna" }).catch((e: unknown) => e);
  expect(String(missing)).toContain("ENOENT");
});
