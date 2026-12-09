import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { createRoot, createSignal } from "solid-js";
import type { RuleConfig } from "../bindings/RuleConfig";
import { errorMessage, harUrl } from "./api";
import { createRack, type Rack } from "./rack";
import { defaultRule } from "./rules";

type Handler = (method: string, url: string, body: unknown) => Response | Promise<Response>;

const realFetch = globalThis.fetch;
let handler: Handler;
let calls: { method: string; url: string; body: unknown }[] = [];

beforeEach(() => {
  calls = [];
  globalThis.fetch = (async (input: string, init?: RequestInit) => {
    const body: unknown = init?.body ? JSON.parse(init.body as string) : undefined;
    calls.push({ method: init?.method ?? "GET", url: input, body });
    return handler(init?.method ?? "GET", input, body);
  }) as typeof fetch;
});
afterEach(() => {
  globalThis.fetch = realFetch;
});

const json = (status: number, value: unknown) =>
  new Response(JSON.stringify(value), { status, headers: { "content-type": "application/json" } });
const tick = (ms = 0) => new Promise((r) => setTimeout(r, ms));

function setup(initial: RuleConfig[]) {
  return createRoot((dispose) => {
    const [server, setServer] = createSignal<readonly RuleConfig[]>(initial);
    const rack: Rack = createRack(server);
    return { rack, setServer, dispose };
  });
}

const lat = (): RuleConfig => defaultRule("latency", "LAT-01");

describe("fieldOf", () => {
  test("puts an error at the field the server names", async () => {
    const { fieldOf } = await import("./rack");
    expect(fieldOf("rule `a`: invalid path glob `api`: must start with `/`")).toBe("path");
    expect(fieldOf("rule `a`: delay_ms must be at most 3600000 ms")).toBe("delay");
    expect(fieldOf("rule `a`: mutations must list at least one mutation, each once")).toBe(
      "mutations",
    );
    expect(fieldOf("rule `a`: seed must be at most 9007199254740991, got 1")).toBe("seed");
    expect(fieldOf("rule `a`: after_ms must be within 1..=3600000 ms, got 0")).toBe("after");
    expect(fieldOf('rule `a`: `after_bytes` only applies to `mode = "mid_body"`')).toBe(
      "afterBytes",
    );
    expect(fieldOf("rule `a`: status must be within 400..=599, got 200")).toBe("status");
    expect(fieldOf("rule `generate`: probability must be within 0..=100")).toBe("probability");
    expect(fieldOf("rule `a`: down_kbps must be within 1..=10000000 kbps, got 0")).toBe("downKbps");
    expect(fieldOf("rule `a`: up_kbps must be within 1..=10000000 kbps, got 0")).toBe("upKbps");
    expect(fieldOf("rule `a`: latency_ms must be at most 3600000 ms (one hour), got 4")).toBe(
      "latencyMs",
    );
    expect(fieldOf("unknown variant `5g`, expected one of `edge`, `3g` for profile")).toBe(
      "profile",
    );
    expect(fieldOf("the rules in vulna.toml were changed outside Vulna")).toBeNull();
    // The rule id must not decide the field.
    expect(fieldOf("rule `status-api`: invalid method `G T`")).toBe("method");
  });
});

describe("rack store", () => {
  test("saves of one rule are sent one after another, newest last", async () => {
    const order: unknown[] = [];
    let release: () => void = () => undefined;
    handler = async (_m, _u, body) => {
      order.push((body as RuleConfig).enabled);
      if (order.length === 1) await new Promise<void>((r) => (release = r));
      return json(200, body);
    };
    const { rack, dispose } = setup([lat()]);
    rack.toggle("LAT-01");
    rack.toggle("LAT-01");
    await tick(10);
    expect(order).toEqual([true]);
    release();
    await tick(10);
    expect(order).toEqual([true, false]);
    dispose();
  });

  test("a successful save keeps showing the saved value until the echo arrives", async () => {
    handler = (_m, _u, body) => json(200, body);
    const { rack, setServer, dispose } = setup([lat()]);
    rack.edit("LAT-01", "delay", (r) => ({ ...r, delay_ms: 900 }), true);
    await tick(10);
    const shown = () => rack.rules()[0] as Extract<RuleConfig, { module: "latency" }>;
    expect(shown().delay_ms).toBe(900);
    expect(rack.pending("LAT-01")).toBe(false);
    setServer([{ ...lat(), delay_ms: 900 } as RuleConfig]);
    await tick();
    expect(shown().delay_ms).toBe(900);
    // A later change from another panel wins.
    setServer([{ ...lat(), delay_ms: 2000 } as RuleConfig]);
    await tick();
    expect(shown().delay_ms).toBe(2000);
    dispose();
  });

  test("a refused save shows the reason and goes back to what Vulna runs", async () => {
    handler = () => json(422, { error: "rule `LAT-01`: invalid path glob `api`" });
    const { rack, dispose } = setup([lat()]);
    rack.edit("LAT-01", "path", (r) => ({ ...r, path: "api" }), true);
    await tick(10);
    expect(rack.rules()[0]?.path).toBe("**");
    expect(rack.errorFor("LAT-01")).toEqual({
      field: "path",
      message: "rule `LAT-01`: invalid path glob `api`",
    });
    dispose();
  });

  test("the key Vulna names beats a guess from the message", async () => {
    // The message mentions `delay_ms`, but Vulna says the fault is the jitter.
    handler = () =>
      json(422, {
        error: "rule `LAT-01`: delay_ms plus jitter_ms is too much",
        field: "jitter_ms",
      });
    const { rack, dispose } = setup([lat()]);
    rack.edit("LAT-01", "delay", (r) => ({ ...r, path: "/x" }), true);
    await tick(10);
    expect(rack.errorFor("LAT-01")?.field).toBe("jitter");
    dispose();
  });

  test("a failed remove drops unsaved edits; a 404 counts as removed", async () => {
    handler = (m) => (m === "DELETE" ? json(409, { error: "changed outside" }) : json(200, {}));
    const { rack, dispose } = setup([lat()]);
    rack.edit("LAT-01", "delay", (r) => ({ ...r, delay_ms: 900 }));
    expect(await rack.remove("LAT-01")).toBe(false);
    const shown = rack.rules()[0] as Extract<RuleConfig, { module: "latency" }>;
    expect(shown.delay_ms).toBe(500);
    handler = () => json(404, { error: "no rule" });
    expect(await rack.remove("LAT-01")).toBe(true);
    expect(rack.errorFor("LAT-01")).toBeUndefined();
    dispose();
  });

  test("add moves to the next id when another panel took it", async () => {
    handler = (_m, _u, body) =>
      (body as RuleConfig).id === "ERR-01"
        ? json(409, { error: "rule `ERR-01` already exists" })
        : json(201, body);
    const { rack, dispose } = setup([]);
    expect(await rack.add("error")).toBe("ERR-02");
    dispose();
  });

  test("a 409 that isn't about the id is shown as it is", async () => {
    handler = () => json(409, { error: "the rules in vulna.toml were changed outside Vulna" });
    const { rack, dispose } = setup([]);
    expect(await rack.add("latency")).toBeNull();
    expect(rack.addError()).toBe("the rules in vulna.toml were changed outside Vulna");
    expect(calls.length).toBe(1);
    dispose();
  });

  test("overlapping adds don't send the same id twice", async () => {
    handler = async (_m, _u, body) => {
      await tick(5);
      return json(201, body);
    };
    const { rack, dispose } = setup([]);
    const [a, b] = await Promise.all([rack.add("latency"), rack.add("latency")]);
    expect([a, b]).toEqual(["LAT-01", null]);
    expect(calls.filter((c) => c.method === "POST").length).toBe(1);
    dispose();
  });
});

describe("api errors", () => {
  test("uses Vulna's message, or the status line for anything else", () => {
    const res = { status: 502, statusText: "Bad Gateway" };
    expect(errorMessage({ status: 422, statusText: "" }, { error: "bad glob" })).toBe("bad glob");
    expect(errorMessage(res, null)).toBe("Vulna answered 502 Bad Gateway.");
    expect(errorMessage(res, { error: { message: "nested" } })).toBe(
      "Vulna answered 502 Bad Gateway.",
    );
  });
});

describe("HAR export", () => {
  test("asks for the broken requests only when the log shows only those", () => {
    expect(harUrl(false)).toBe("/api/har");
    expect(harUrl(true)).toBe("/api/har?broken=true");
  });
});
