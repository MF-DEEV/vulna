// Starts what a recording needs: the Halftone shop, a release build of Vulna
// in front of it, and a stream of real shoppers' requests through the proxy;
// or `vulna --demo` on its own. Everything listens on 19400-19419 (or from
// DEMO_PORT_BASE on), so a Vulna on the default ports keeps running untouched.
import { copyFile, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";

import type { Subprocess } from "bun";

export const ROOT = join(import.meta.dir, "../../..");
export const OUT = join(import.meta.dir, "../out");

/** The first of the 20 ports a recording uses; the tapes assume 19400. */
const BASE = Number(process.env["DEMO_PORT_BASE"] ?? 19400);
if (!Number.isInteger(BASE) || BASE < 1024 || BASE > 65_000) {
  throw new Error(
    `DEMO_PORT_BASE must be a port number, got ${String(process.env["DEMO_PORT_BASE"])}`,
  );
}
/** Whether the ports are the ones the terminal tapes type out. */
export const DEFAULT_PORTS = BASE === 19400;

export const PORTS = {
  proxy: BASE,
  panel: BASE + 1,
  frontend: BASE + 2,
  shopWeb: BASE + 10,
  shopApi: BASE + 11,
} as const;

export const PROXY = `http://localhost:${String(PORTS.proxy)}`;
export const PANEL = `http://localhost:${String(PORTS.panel)}`;
export const FRONTEND = `http://localhost:${String(PORTS.frontend)}`;

export const VULNA_BIN = resolve(process.env["VULNA_BIN"] ?? join(ROOT, "target/release/vulna"));

const children = new Set<Subprocess>();

/** Remembers a process this run started, so stopAll() can stop it. */
export function track(proc: Subprocess, name?: string): Subprocess {
  children.add(proc);
  if (name !== undefined) console.log(`  started ${name} (pid ${String(proc.pid)})`);
  void proc.exited.then(() => children.delete(proc));
  return proc;
}

/** Stops every process this module started, and only those. */
export async function stopAll(): Promise<void> {
  const running = [...children];
  for (const proc of running) proc.kill("SIGTERM");
  await Promise.race([Promise.all(running.map((p) => p.exited)), Bun.sleep(5000)]);
  for (const proc of children) proc.kill("SIGKILL");
}

/** Throws when something already answers at the address, such as one left over from a run. */
async function mustBeFree(url: string, what: string): Promise<void> {
  const answered = await fetch(url, { signal: AbortSignal.timeout(1000) }).then(
    () => true,
    () => false,
  );
  if (answered) throw new Error(`something already answers at ${url}, where ${what} goes`);
}

async function waitFor(url: string, what: string, proc: Subprocess): Promise<void> {
  for (let i = 0; i < 150; i++) {
    if (proc.exitCode !== null) throw new Error(`${what} exited with ${String(proc.exitCode)}`);
    try {
      if ((await fetch(url, { signal: AbortSignal.timeout(1000) })).ok) return;
    } catch {
      // Not listening yet.
    }
    await Bun.sleep(100);
  }
  throw new Error(`${what} didn't start at ${url}`);
}

export async function startShop(): Promise<void> {
  await mustBeFree(`http://127.0.0.1:${String(PORTS.shopWeb)}/config.json`, "the shop");
  const shop = track(
    Bun.spawn(["bun", join(ROOT, "examples/shop/server.ts")], {
      env: {
        ...process.env,
        SHOP_WEB_PORT: String(PORTS.shopWeb),
        SHOP_API_PORT: String(PORTS.shopApi),
        SHOP_API_URL: PROXY,
      },
      stdout: "ignore",
      stderr: "inherit",
    }),
    "the Halftone shop",
  );
  await waitFor(`http://127.0.0.1:${String(PORTS.shopWeb)}/config.json`, "the shop", shop);
}

export interface VulnaOptions {
  /** Extra flags, such as `--screenshots`. */
  args?: string[];
  /** Extra environment, such as an adb server port. */
  env?: Record<string, string>;
  /** Rewrites the shop's vulna.toml first. */
  config?: (toml: string) => string;
}

export interface Vulna {
  proc: Subprocess;
  /** The copy of the shop's vulna.toml this Vulna reads and saves to; empty for `--demo`. */
  config: string;
}

/**
 * Starts Vulna on a fresh copy of the shop's vulna.toml (body capture on, every
 * rule off, SAFE), so the panel saves its edits to that copy.
 */
export async function startVulna(opts: VulnaOptions = {}): Promise<Vulna> {
  const work = join(OUT, "work");
  await rm(work, { recursive: true, force: true });
  await mkdir(work, { recursive: true });
  const config = join(work, "vulna.toml");
  await mustBeFree(`${PANEL}/api/status`, "Vulna");
  const source = join(ROOT, "examples/shop/vulna.toml");
  if (opts.config === undefined) await copyFile(source, config);
  else await writeFile(config, opts.config(await readFile(source, "utf8")));
  const proc = track(
    Bun.spawn(
      [
        VULNA_BIN,
        "-q",
        // Relative, so messages that name the file don't show where it lives.
        "-c",
        "vulna.toml",
        "-t",
        `http://127.0.0.1:${String(PORTS.shopApi)}`,
        "--frontend",
        `http://127.0.0.1:${String(PORTS.shopWeb)}`,
        "-p",
        String(PORTS.proxy),
        "--panel-port",
        String(PORTS.panel),
        "--frontend-port",
        String(PORTS.frontend),
        "--seed",
        "7",
        ...(opts.args ?? []),
      ],
      {
        cwd: work,
        env: { ...process.env, ...opts.env },
        stdout: "ignore",
        stderr: "inherit",
      },
    ),
    "vulna",
  );
  await waitFor(`${PANEL}/api/status`, "vulna", proc);
  return { proc, config };
}

/**
 * Starts `vulna --demo`: its own demo app as the upstream and the frontend,
 * with requests of its own, and nothing read from or saved to a config.
 */
export async function startDemo(opts: Pick<VulnaOptions, "args" | "env"> = {}): Promise<Vulna> {
  const work = join(OUT, "work");
  await rm(work, { recursive: true, force: true });
  await mkdir(work, { recursive: true });
  await mustBeFree(`${PANEL}/api/status`, "Vulna");
  const proc = track(
    Bun.spawn(
      [
        VULNA_BIN,
        "--demo",
        "-q",
        "-p",
        String(PORTS.proxy),
        "--panel-port",
        String(PORTS.panel),
        "--frontend-port",
        String(PORTS.frontend),
        "--seed",
        "7",
        ...(opts.args ?? []),
      ],
      {
        cwd: work,
        env: { ...process.env, ...opts.env },
        stdout: "ignore",
        stderr: "inherit",
      },
    ),
    "vulna --demo",
  );
  await waitFor(`${PANEL}/api/status`, "vulna", proc);
  return { proc, config: "" };
}

/** Calls the control API and throws on an error answer. */
export async function api<T = unknown>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(`${PANEL}/api${path}`, {
    signal: AbortSignal.timeout(15_000),
    method,
    headers: body === undefined ? {} : { "content-type": "application/json" },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
  const text = await res.text();
  if (!res.ok) throw new Error(`${method} ${path}: ${String(res.status)} ${text}`);
  return (text === "" ? null : JSON.parse(text)) as T;
}

export interface Rule {
  id: string;
  module: string;
  enabled?: boolean;
  [key: string]: unknown;
}

export async function setRule(id: string, patch: Record<string, unknown>): Promise<void> {
  const rule = await api<Rule>("GET", `/rules/${id}`);
  await api("PUT", `/rules/${id}`, { ...rule, ...patch });
}

export async function arm(armed: boolean): Promise<void> {
  await api("PUT", "/arm", { armed });
}

const PRINTS = ["tide-03", "orbit", "halftone-sun", "field-grid", "dusk-bands", "night-rings"];
const QUERIES = ["s", "su", "sun", "tide", "or", "grid", "night"];

/**
 * Sends shoppers' requests through the proxy until `stop()`: the catalogue,
 * prints with their reviews and images, searches, and now and then an order.
 */
export function traffic(perSecond = 8): { stop: () => Promise<void> } {
  let running = true;
  const pick = <T>(xs: readonly T[]): T => xs[Math.floor(Math.random() * xs.length)] as T;
  async function one(): Promise<void> {
    const id = pick(PRINTS);
    const roll = Math.random();
    const path =
      roll < 0.25
        ? "/api/products"
        : roll < 0.45
          ? `/api/products/${id}`
          : roll < 0.6
            ? `/api/products/${id}/reviews`
            : roll < 0.8
              ? `/img/${id}-thumb.png`
              : `/api/products?q=${pick(QUERIES)}`;
    const init: RequestInit =
      Math.random() < 0.04
        ? {
            method: "POST",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({
              items: [{ id, quantity: 1 }],
              customer: {
                name: "Ada Park",
                email: "ada@example.com",
                address: "1 Quay St",
                city: "Leeds",
                postcode: "LS1 4AP",
                country: "UK",
              },
              card: "4242 4242 4242 4242",
            }),
          }
        : {};
    const url = `${PROXY}${init.method === "POST" ? "/api/orders" : path}`;
    try {
      const res = await fetch(url, { ...init, signal: AbortSignal.timeout(6000) });
      await res.arrayBuffer();
    } catch {
      // Breaking these is the point.
    }
  }
  const loops = Array.from({ length: 4 }, async () => {
    while (running) {
      void one();
      await Bun.sleep((4000 / perSecond) * (0.3 + Math.random() * 1.4));
    }
  });
  return {
    stop: async () => {
      running = false;
      await Promise.all(loops);
    },
  };
}

/** The shop's vulna.toml without its rules and scenarios, for a Rack that starts empty. */
export function withoutRules(toml: string): string {
  const at = toml.search(/^\[\[rule\]\]/m);
  const head = at === -1 ? toml : toml.slice(0, at);
  return head.replace(/(#[^\n]*\n)+$/, "").trimEnd() + "\n";
}
