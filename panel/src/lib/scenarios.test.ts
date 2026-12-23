import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { createRoot, createSignal } from "solid-js";
import type { ScenarioConfig } from "../bindings/ScenarioConfig";
import { createScenarios, type Scenarios } from "./scenarios";
import { addBlock, moveBlock } from "./timeline";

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

const ride = (): ScenarioConfig => ({
  id: "ride",
  loop: false,
  block: [
    {
      track: "network",
      start_ms: 0,
      duration_ms: 1000,
      path: "**",
      probability: 100,
      module: "offline",
    },
  ],
});

function setup(initial: ScenarioConfig[]) {
  return createRoot((dispose) => {
    const [server, setServer] = createSignal<readonly ScenarioConfig[]>(initial);
    const scenarios: Scenarios = createScenarios(server);
    return { scenarios, setServer, dispose };
  });
}

describe("scenario store", () => {
  test("nudges wait and go out as one save", async () => {
    handler = (_m, _u, body) => json(200, body);
    const { scenarios, dispose } = setup([ride()]);
    for (const at of [100, 200, 300]) {
      scenarios.edit("ride", (s) => moveBlock(s, 0, at) ?? s);
    }
    expect(scenarios.list()[0]?.block[0]?.start_ms).toBe(300);
    expect(scenarios.pending("ride")).toBe(true);
    expect(calls).toHaveLength(0);
    await tick(450);
    expect(calls).toHaveLength(1);
    expect(calls[0]?.method).toBe("PUT");
    expect(calls[0]?.url).toBe("/api/scenarios/ride");
    expect((calls[0]?.body as ScenarioConfig).block[0]?.start_ms).toBe(300);
    dispose();
  });

  test("a flush sends a waiting edit at once and waits for the answer", async () => {
    handler = async (_m, _u, body) => {
      await tick(30);
      return json(200, body);
    };
    const { scenarios, dispose } = setup([ride()]);
    await scenarios.flush("ride");
    expect(calls).toHaveLength(0);
    scenarios.edit("ride", (s) => moveBlock(s, 0, 100) ?? s);
    const flushed = scenarios.flush("ride");
    expect(calls).toHaveLength(1);
    // An edit made meanwhile goes out right after, and is waited for too.
    scenarios.edit("ride", (s) => moveBlock(s, 0, 200) ?? s, true);
    await flushed;
    expect(calls).toHaveLength(2);
    expect((calls[1]?.body as ScenarioConfig).block[0]?.start_ms).toBe(200);
    dispose();
  });

  test("a refused save goes back to what Vulna runs and says where", async () => {
    handler = () =>
      json(422, {
        error: "scenario `ride`, block 1: invalid path glob `x`",
        field: "path",
        block: 0,
      });
    const { scenarios, dispose } = setup([ride()]);
    scenarios.edit("ride", (s) => moveBlock(s, 0, 500) ?? s, true);
    await tick(10);
    expect(scenarios.list()[0]?.block[0]?.start_ms).toBe(0);
    expect(scenarios.errorFor("ride")).toEqual({
      message: "scenario `ride`, block 1: invalid path glob `x`",
      field: "path",
      block: 0,
    });
    dispose();
  });

  test("a refused add doesn't mark a block that is still there", async () => {
    handler = () =>
      json(422, { error: "scenario `ride`, block 2: bad", field: "status", block: 1 });
    const { scenarios, dispose } = setup([ride()]);
    scenarios.edit("ride", (s) => addBlock(s, "api", 0)?.scenario ?? s, true);
    await tick(10);
    expect(scenarios.list()[0]?.block).toHaveLength(1);
    expect(scenarios.errorFor("ride")).toMatchObject({ field: "status", block: null });
    dispose();
  });

  test("the draft stays until the echo arrives", async () => {
    handler = (_m, _u, body) => json(200, body);
    const { scenarios, setServer, dispose } = setup([ride()]);
    scenarios.edit("ride", (s) => moveBlock(s, 0, 700) ?? s, true);
    await tick(10);
    expect(scenarios.list()[0]?.block[0]?.start_ms).toBe(700);
    expect(scenarios.pending("ride")).toBe(false);
    const echoed = moveBlock(ride(), 0, 700);
    if (echoed) setServer([echoed]);
    expect(scenarios.list()[0]?.block[0]?.start_ms).toBe(700);
    dispose();
  });

  test("new scenarios and copies take the next free id", async () => {
    let taken = 1;
    handler = (_m, _u, body) =>
      (body as ScenarioConfig).id === "SCN-02" && taken-- > 0
        ? json(409, { error: "scenario `SCN-02` already exists", field: "id" })
        : json(201, body);
    const { scenarios, dispose } = setup([{ ...ride(), id: "SCN-01" }]);
    expect(await scenarios.create()).toBe("SCN-03");
    expect(calls.map((c) => (c.body as ScenarioConfig).id)).toEqual(["SCN-02", "SCN-03"]);
    calls = [];
    const preset: ScenarioConfig = { ...ride(), id: "preset:subway-tunnel", name: "Subway tunnel" };
    expect(await scenarios.copy(preset)).toBe("subway-tunnel");
    expect(calls[0]?.body).toMatchObject({ name: "Subway tunnel (copy)", block: preset.block });
    dispose();
  });

  test("a rename sends the old id in the path and the new one in the body", async () => {
    handler = (_m, _u, body) => json(200, body);
    const { scenarios, dispose } = setup([ride()]);
    expect(await scenarios.rename("ride", "commute")).toBe(true);
    expect(calls[0]).toMatchObject({
      method: "PUT",
      url: "/api/scenarios/ride",
      body: { id: "commute" },
    });
    handler = () => json(409, { error: "scenario `x` already exists", field: "id" });
    expect(await scenarios.rename("ride", "x")).toBe(false);
    expect(scenarios.errorFor("ride")?.field).toBe("id");
    dispose();
  });
});
