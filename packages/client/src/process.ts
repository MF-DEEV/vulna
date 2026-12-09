import { spawn } from "node:child_process";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { constants, tmpdir } from "node:os";
import { join } from "node:path";

import { VulnaClient } from "./client.ts";

export interface StartOptions {
  /** The `vulna` binary: `VULNA_BIN`, else `vulna` on `PATH`. */
  binary?: string;
  /** The upstream, as `--target`. */
  target?: string;
  /** A config file, as `-c`. */
  config?: string;
  /** A scenario to play once it runs. */
  scenario?: string;
  /** Proxy and panel ports; 0, the default, lets the system pick free ones. */
  port?: number;
  panelPort?: number;
  /** More arguments for `vulna run`, such as `["--seed", "7"]`. */
  args?: string[];
  cwd?: string;
  /** Pass Vulna's stderr (its banner and request log) through. Off by default. */
  log?: boolean;
  /** How long to wait for Vulna to listen, in milliseconds. 15 s by default. */
  timeoutMs?: number;
}

export interface RunningVulna {
  readonly proxyUrl: string;
  readonly panelUrl: string;
  readonly client: VulnaClient;
  readonly pid: number;
  /** Stops Vulna with SIGTERM (SIGKILL after 10 s) and returns its exit code. */
  stop(): Promise<number | null>;
}

interface Ready {
  proxy_url: string;
  panel_url: string;
}

/**
 * Starts `vulna run` without a command, with edits kept in memory, and
 * resolves once its ready file says where the proxy and the panel are.
 */
export async function startVulna(options: StartOptions = {}): Promise<RunningVulna> {
  const dir = await mkdtemp(join(tmpdir(), "vulna-"));
  const readyFile = join(dir, "ready.json");
  const args = [
    "run",
    "-q",
    "-p",
    String(options.port ?? 0),
    "--panel-port",
    String(options.panelPort ?? 0),
    "--ready-file",
    readyFile,
  ];
  if (!(options.args ?? []).some((a) => a === "--duration" || a.startsWith("--duration="))) {
    // Until stop() rather than until a scenario ends.
    args.push("--duration", "8760h");
  }
  if (options.target !== undefined) {
    args.push("--target", options.target);
  }
  if (options.config !== undefined) {
    args.push("--config", options.config);
  }
  if (options.scenario !== undefined) {
    args.push("--scenario", options.scenario);
  }
  args.push(...(options.args ?? []));

  const child = spawn(options.binary ?? process.env["VULNA_BIN"] ?? "vulna", args, {
    cwd: options.cwd,
    stdio: ["ignore", "ignore", "pipe"],
  });
  let stderr = "";
  child.stderr.setEncoding("utf8");
  child.stderr.on("data", (chunk: string) => {
    if (options.log === true) {
      process.stderr.write(chunk);
    }
    stderr = (stderr + chunk).slice(-4096);
  });
  const exited = new Promise<number | null>((resolve) => {
    child.once("exit", (code, signal) => {
      resolve(code ?? (signal === null ? null : 128 + constants.signals[signal]));
    });
  });
  let spawnError: Error | undefined;
  child.once("error", (err) => {
    spawnError = err;
  });

  const cleanup = (): Promise<void> => rm(dir, { recursive: true, force: true });
  const deadline = Date.now() + (options.timeoutMs ?? 15_000);
  let ready: Ready | undefined;
  while (ready === undefined) {
    if (spawnError !== undefined || child.exitCode !== null || child.signalCode !== null) {
      await cleanup();
      const why =
        spawnError?.message ?? `it exited with ${String(child.exitCode ?? child.signalCode)}`;
      throw new Error(`Vulna didn't start: ${why}\n${stderr}`);
    }
    if (Date.now() > deadline) {
      child.kill("SIGKILL");
      await cleanup();
      throw new Error(
        `Vulna wasn't ready within ${String(options.timeoutMs ?? 15_000)} ms\n${stderr}`,
      );
    }
    try {
      ready = JSON.parse(await readFile(readyFile, "utf8")) as Ready;
    } catch {
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
  }

  const pid = child.pid ?? 0;
  let stopped: Promise<number | null> | undefined;
  return {
    proxyUrl: ready.proxy_url,
    panelUrl: ready.panel_url,
    client: new VulnaClient({ url: ready.panel_url }),
    pid,
    stop() {
      stopped ??= (async () => {
        if (child.exitCode === null && child.signalCode === null) {
          child.kill("SIGTERM");
          const timer = setTimeout(() => child.kill("SIGKILL"), 10_000);
          try {
            return await exited;
          } finally {
            clearTimeout(timer);
            await cleanup();
          }
        }
        await cleanup();
        return exited;
      })();
      return stopped;
    },
  };
}
