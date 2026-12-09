import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { mkdtempSync, writeFileSync } from "node:fs";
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

  test("edits, exports, seeks and loops scenarios, and reads captured bodies", async () => {
    const client = vulna.client;
    const toml = await client.exportScenario("blink");
    expect(toml).toContain('id = "blink"');
    expect(JSON.parse(await client.exportScenario("blink", "json"))).toHaveProperty("scenario");

    await client.addScenario({
      id: "copy",
      block: [{ track: "api", start_ms: 0, duration_ms: 5000, module: "error", status: 500 }],
    });
    const renamed = await client.putScenario("copy", {
      id: "copy2",
      block: [{ track: "api", start_ms: 0, duration_ms: 5000, module: "timeout", after_ms: 10 }],
    });
    expect(renamed.id).toBe("copy2");
    await client.play("copy2");
    expect((await client.seek(2000)).position_ms).toBeGreaterThanOrEqual(2000);
    expect((await client.setLoop(true)).loop).toBe(true);
    expect(await get("/t")).toBe(504);
    await client.stop();
    await client.deleteScenario("copy2");
    await client.disarm();

    await client.setCapture(true);
    await get("/captured");
    const [event] = await client.events({ limit: 1 });
    const status = await client.status();
    const exchange = await client.eventBody(event?.seq ?? 0, status.run_id);
    expect(exchange.request.headers.length).toBeGreaterThan(0);
    const stale = await client
      .eventBody(event?.seq ?? 0, status.run_id + 1)
      .catch((e: unknown) => e);
    expect((stale as VulnaError).status).toBe(404);
    await client.setCapture(false);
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

describe("review fixes", () => {
  test("an arm-only scope leaves the playing scenario playing", async () => {
    const client = vulna.client;
    await client.play("preset:subway-tunnel");
    const before = await client.playback();
    const scope = new VulnaScope(client);
    await scope.disarm();
    expect((await client.playback()).state).toBe("paused");
    // `vulna run` would take a stop for the scenario's end.
    const stopped = client.waitForStop({ timeoutMs: 1500 }).then(
      () => true,
      () => false,
    );
    await new Promise((resolve) => setTimeout(resolve, 200));
    await scope.restore();
    expect(await stopped).toBe(false);
    const after = await client.playback();
    expect(after.state).toBe("playing");
    expect(after.scenario).toBe("preset:subway-tunnel");
    expect(after.position_ms).toBeGreaterThanOrEqual(before.position_ms);
    expect((await client.status()).armed).toBe(true);
    await client.stop();
    await client.disarm();
  });

  test("a scope's stop puts a SAFE, paused scenario back as it was", async () => {
    const client = vulna.client;
    await client.play("preset:subway-tunnel", { atMs: 5000 });
    await client.disarm();
    const scope = new VulnaScope(client);
    await scope.stop();
    await scope.restore();
    const status = await client.status();
    expect(status.armed).toBe(false);
    expect(status.playback.state).toBe("paused");
    expect(status.playback.position_ms).toBeGreaterThanOrEqual(5000);
    await client.stop();
  });

  test("an aborted signal ends a wait at once", async () => {
    const signal = AbortSignal.abort(new Error("gave up"));
    const started = Date.now();
    const waited = await vulna.client
      .waitForPlayback(() => false, { signal })
      .catch((e: unknown) => e);
    expect(String(waited)).toContain("gave up");
    const ready = await new VulnaClient({ url: "http://127.0.0.1:9" })
      .ready({ signal })
      .catch((e: unknown) => e);
    expect(String(ready)).toContain("gave up");
    expect(Date.now() - started).toBeLessThan(500);
  });

  test("a block wait by name waits out another scenario", async () => {
    const client = vulna.client;
    await client.play("preset:subway-tunnel");
    const waiting = client.waitForBlock("down", { timeoutMs: 5000 });
    await new Promise((resolve) => setTimeout(resolve, 100));
    await client.play("blink");
    expect((await waiting).scenario).toBe("blink");
    await client.stop();
    await client.disarm();
  });

  test("a patch can change the module", async () => {
    const client = vulna.client;
    const scope = new VulnaScope(client);
    const latency = await scope.patchRule("orders-500", { module: "latency", delay_ms: 5 });
    expect(latency).toMatchObject({ id: "orders-500", module: "latency", delay_ms: 5 });
    expect(latency).not.toHaveProperty("status");
    await scope.restore();
    expect((await client.rule("orders-500")).module).toBe("error");
  });

  test("calls made at once keep the state from before all of them", async () => {
    const client = vulna.client;
    const before = await client.rules();
    const scope = new VulnaScope(client);
    await Promise.all([
      scope.addRule({ id: "a", module: "latency", delay_ms: 1 }),
      scope.addRule({ id: "b", module: "latency", delay_ms: 1 }),
    ]);
    await scope.restore();
    expect(await client.rules()).toEqual(before);
  });

  test("startVulna takes a --duration of its own", async () => {
    const short = await startVulna({ binary, target: api.url, args: ["--duration", "300ms"] });
    await new Promise((resolve) => setTimeout(resolve, 1000));
    expect(await short.stop()).toBe(0);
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
