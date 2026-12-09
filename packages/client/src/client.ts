import type {
  ApiErrorBody,
  ArmRequest,
  CaptureRequest,
  CapturedExchange,
  ImportRequest,
  ImportResult,
  LoopRequest,
  SeekRequest,
  StartRequest,
  Playback,
  RequestEvent,
  RuleConfig,
  RuleInput,
  RulePatch,
  ScenarioConfig,
  ScenarioInput,
  ServerMessage,
  SessionReport,
  Status,
} from "./types.ts";

/** An error answer from the control API, or no answer at all. */
export class VulnaError extends Error {
  /** The HTTP status; 0 when Vulna couldn't be reached. */
  readonly status: number;
  /** The key at fault, as `vulna.toml` spells it, when the error is about one. */
  readonly field: string | undefined;
  /** The scenario block at fault, from 0. */
  readonly block: number | undefined;

  constructor(message: string, status: number, body?: ApiErrorBody) {
    super(message);
    this.name = "VulnaError";
    this.status = status;
    this.field = body?.field;
    this.block = body?.block;
  }
}

export interface VulnaClientOptions {
  /** The panel's address, with the control API under `/api`. `VULNA_PANEL_URL`, else `http://127.0.0.1:8090`. */
  url?: string;
  /** How long one call may take, in milliseconds. 10 s by default. */
  timeoutMs?: number;
}

export interface PlayOptions {
  /** Where to start; the beginning by default. */
  atMs?: number;
  /** Overrides the scenario's own `loop` for this run. */
  loop?: boolean;
}

export interface WaitOptions {
  /** Give up after this long, in milliseconds. 30 s by default. */
  timeoutMs?: number;
  signal?: AbortSignal;
}

export interface BlockWaitOptions extends WaitOptions {
  /** The scenario the block belongs to; whichever plays by default. */
  scenario?: string;
}

export type ReportFormat = "json" | "markdown" | "junit";

const DEFAULT_URL = "http://127.0.0.1:8090";

/** A typed client for Vulna's control API. */
export class VulnaClient {
  /** The panel's address, without a trailing slash. */
  readonly url: string;
  readonly #timeoutMs: number;

  constructor(options: VulnaClientOptions = {}) {
    const url = options.url ?? process.env["VULNA_PANEL_URL"] ?? DEFAULT_URL;
    this.url = url.replace(/\/+$/, "");
    this.#timeoutMs = options.timeoutMs ?? 10_000;
  }

  status(): Promise<Status> {
    return this.#json("GET", "/status");
  }

  /** Waits until the control API answers. */
  async ready(options: WaitOptions = {}): Promise<Status> {
    options.signal?.throwIfAborted();
    const deadline = Date.now() + (options.timeoutMs ?? 30_000);
    for (;;) {
      try {
        return await this.status();
      } catch (err) {
        if (!(err instanceof VulnaError) || err.status !== 0 || Date.now() > deadline) {
          throw err;
        }
      }
      await sleep(100, options.signal);
    }
  }

  async arm(armed = true): Promise<Status> {
    return this.#json("PUT", "/arm", { armed } satisfies ArmRequest);
  }

  disarm(): Promise<Status> {
    return this.arm(false);
  }

  setCapture(enabled: boolean): Promise<Status> {
    return this.#json("PUT", "/capture", { enabled } satisfies CaptureRequest);
  }

  rules(): Promise<RuleConfig[]> {
    return this.#json("GET", "/rules");
  }

  rule(id: string): Promise<RuleConfig> {
    return this.#json("GET", `/rules/${encodeURIComponent(id)}`);
  }

  addRule(rule: RuleInput): Promise<RuleConfig> {
    return this.#json("POST", "/rules", rule);
  }

  /** Replaces rule `id`; the new rule may carry another id, which renames it. */
  putRule(id: string, rule: RuleInput): Promise<RuleConfig> {
    return this.#json("PUT", `/rules/${encodeURIComponent(id)}`, rule);
  }

  /**
   * Changes some of rule `id`'s keys and keeps the rest. A patch that
   * changes `module` keeps only the match, and takes the module's
   * parameters from the patch.
   */
  async patchRule(id: string, patch: RulePatch): Promise<RuleConfig> {
    const rule = await this.rule(id);
    const base =
      patch.module === undefined || patch.module === rule.module
        ? rule
        : {
            id: rule.id,
            enabled: rule.enabled,
            path: rule.path,
            probability: rule.probability,
            ...(rule.method === undefined ? {} : { method: rule.method }),
            ...(rule.header === undefined ? {} : { header: rule.header }),
          };
    return this.putRule(id, { ...base, ...patch } as RuleInput);
  }

  enableRule(id: string): Promise<RuleConfig> {
    return this.patchRule(id, { enabled: true });
  }

  disableRule(id: string): Promise<RuleConfig> {
    return this.patchRule(id, { enabled: false });
  }

  async deleteRule(id: string): Promise<void> {
    await this.#request("DELETE", `/rules/${encodeURIComponent(id)}`);
  }

  /** Replaces the whole list, which also sets the order. */
  replaceRules(rules: RuleInput[]): Promise<RuleConfig[]> {
    return this.#json("PUT", "/rules", rules);
  }

  scenarios(): Promise<ScenarioConfig[]> {
    return this.#json("GET", "/scenarios");
  }

  /** A user scenario or a preset. */
  scenario(id: string): Promise<ScenarioConfig> {
    return this.#json("GET", `/scenarios/${encodeURIComponent(id)}`);
  }

  presets(): Promise<ScenarioConfig[]> {
    return this.#json("GET", "/presets");
  }

  addScenario(scenario: ScenarioInput): Promise<ScenarioConfig> {
    return this.#json("POST", "/scenarios", scenario);
  }

  /** Replaces scenario `id`; the new one may carry another id, which renames it. */
  putScenario(id: string, scenario: ScenarioInput): Promise<ScenarioConfig> {
    return this.#json("PUT", `/scenarios/${encodeURIComponent(id)}`, scenario);
  }

  /** A scenario (a preset too) with the Rack rules it uses, as a TOML or JSON file. */
  async exportScenario(id: string, format: "toml" | "json" = "toml"): Promise<string> {
    const res = await this.#request(
      "GET",
      `/scenarios/${encodeURIComponent(id)}/export?format=${format}`,
    );
    return res.text();
  }

  async deleteScenario(id: string): Promise<void> {
    await this.#request("DELETE", `/scenarios/${encodeURIComponent(id)}`);
  }

  /** Adds a scenario file (TOML or JSON) and the rules it uses, all or nothing. */
  importScenario(text: string, rename = false): Promise<ImportResult> {
    return this.#json("POST", "/import", { text, rename } satisfies ImportRequest);
  }

  playback(): Promise<Playback> {
    return this.#json("GET", "/playback");
  }

  /** Plays a scenario or a preset (`preset:subway-tunnel`), arming Vulna if it is SAFE. */
  play(scenario: string, options: PlayOptions = {}): Promise<Playback> {
    return this.#json("POST", "/playback/start", {
      scenario,
      ...(options.atMs === undefined ? {} : { at_ms: options.atMs }),
      ...(options.loop === undefined ? {} : { loop: options.loop }),
    } satisfies StartRequest);
  }

  stop(): Promise<Playback> {
    return this.#json("POST", "/playback/stop");
  }

  pause(): Promise<Playback> {
    return this.#json("POST", "/playback/pause");
  }

  resume(): Promise<Playback> {
    return this.#json("POST", "/playback/resume");
  }

  seek(atMs: number): Promise<Playback> {
    return this.#json("POST", "/playback/seek", { at_ms: atMs } satisfies SeekRequest);
  }

  /** Turns looping on or off for the scenario that plays. */
  setLoop(loop: boolean): Promise<Playback> {
    return this.#json("POST", "/playback/loop", { loop } satisfies LoopRequest);
  }

  /**
   * Waits until a block of the playing scenario is on: by its `name`, or by
   * its index in the `block` list, from 0. Resolves with the playback that
   * turned it on. Follows the WebSocket feed, so a short block isn't missed.
   */
  async waitForBlock(block: string | number, options: BlockWaitOptions = {}): Promise<Playback> {
    const index = async (scenario: string): Promise<number> => {
      if (typeof block === "number") {
        return block;
      }
      const config = await this.scenario(scenario);
      const found = config.block.findIndex((b) => b.name === block);
      // Another scenario than the one asked for may play meanwhile.
      if (found < 0 && scenario === options.scenario) {
        throw new VulnaError(`scenario \`${scenario}\` has no block named \`${block}\``, 404);
      }
      return found;
    };
    const indices = new Map<string, number>();
    const wanted = options.scenario;
    if (wanted !== undefined) {
      indices.set(wanted, await index(wanted));
    }
    return this.waitForPlayback(async (playback) => {
      const scenario = playback.scenario;
      if (scenario === null || (wanted !== undefined && scenario !== wanted)) {
        return false;
      }
      let i = indices.get(scenario);
      if (i === undefined) {
        i = await index(scenario);
        indices.set(scenario, i);
      }
      return playback.state !== "stopped" && playback.active.includes(i);
    }, options);
  }

  /** Waits until the scenario stops, by reaching its end or being stopped. */
  waitForStop(options: WaitOptions = {}): Promise<Playback> {
    return this.waitForPlayback((playback) => playback.state === "stopped", options);
  }

  /**
   * Waits until `done` holds for the player's state, checked now and on
   * every change the WebSocket feed reports.
   */
  async waitForPlayback(
    done: (playback: Playback) => boolean | Promise<boolean>,
    options: WaitOptions = {},
  ): Promise<Playback> {
    const timeoutMs = options.timeoutMs ?? 30_000;
    const socket = new WebSocket(`${this.url.replace(/^http/, "ws")}/api/ws`);
    const controller = new AbortController();
    const signals = [controller.signal, AbortSignal.timeout(timeoutMs)];
    if (options.signal) {
      signals.push(options.signal);
    }
    const aborted = AbortSignal.any(signals);
    if (aborted.aborted) {
      socket.close();
      options.signal?.throwIfAborted();
    }
    try {
      return await new Promise<Playback>((resolve, reject) => {
        let queue = Promise.resolve();
        const check = (playback: Playback): void => {
          queue = queue.then(async () => {
            if (await done(playback)) {
              resolve(playback);
            }
          });
          queue.catch(reject);
        };
        aborted.addEventListener("abort", () => {
          reject(
            options.signal?.aborted === true
              ? (options.signal.reason as Error)
              : new VulnaError(
                  `the playback didn't change as expected within ${String(timeoutMs)} ms`,
                  0,
                ),
          );
        });
        socket.addEventListener("error", () => {
          reject(new VulnaError(`couldn't follow ${this.url}/api/ws`, 0));
        });
        socket.addEventListener("close", () => {
          // Messages already received are checked first.
          const closed = (): void => {
            reject(new VulnaError(`Vulna closed ${this.url}/api/ws`, 0));
          };
          void queue.then(closed, closed);
        });
        socket.addEventListener("message", (event: MessageEvent) => {
          const message = JSON.parse(String(event.data)) as ServerMessage;
          if (message.type === "hello") {
            check(message.status.playback);
          } else if (message.type === "playback") {
            check(message.playback);
          }
        });
      });
    } finally {
      controller.abort();
      socket.close();
    }
  }

  /** Requests in the log, oldest first: the newest `limit`, or those after `seq` `after`. */
  events(options: { after?: number; limit?: number } = {}): Promise<RequestEvent[]> {
    const query = new URLSearchParams();
    if (options.after !== undefined) {
      query.set("after", String(options.after));
    }
    if (options.limit !== undefined) {
      query.set("limit", String(options.limit));
    }
    const suffix = query.size > 0 ? `?${query.toString()}` : "";
    return this.#json("GET", `/events${suffix}`);
  }

  /**
   * The captured headers and bodies of request `seq`. Pass the `run_id`
   * from {@link status} to get a 404, not another request, after Vulna restarted.
   */
  eventBody(seq: number, runId?: number): Promise<CapturedExchange> {
    const run = runId === undefined ? "" : `?run=${String(runId)}`;
    return this.#json("GET", `/events/${String(seq)}/body${run}`);
  }

  /** The session report so far. */
  report(): Promise<SessionReport> {
    return this.#json("GET", "/report");
  }

  /** The session report as Markdown or `JUnit` XML. */
  async reportText(format: Exclude<ReportFormat, "json">): Promise<string> {
    const res = await this.#request("GET", `/report?format=${format}`);
    return res.text();
  }

  /** The requests in the log, as a HAR 1.2 document. */
  async har(options: { broken?: boolean } = {}): Promise<unknown> {
    const res = await this.#request("GET", `/har${options.broken === true ? "?broken=true" : ""}`);
    return res.json();
  }

  async #json<T>(method: string, path: string, body?: unknown): Promise<T> {
    const res = await this.#request(method, path, body);
    return (await res.json()) as T;
  }

  async #request(method: string, path: string, body?: unknown): Promise<Response> {
    const url = `${this.url}/api${path}`;
    let res: Response;
    try {
      res = await fetch(url, {
        method,
        signal: AbortSignal.timeout(this.#timeoutMs),
        ...(body === undefined
          ? {}
          : { body: JSON.stringify(body), headers: { "content-type": "application/json" } }),
      });
    } catch (err) {
      throw new VulnaError(`couldn't reach Vulna at ${url}: ${String(err)}`, 0);
    }
    if (!res.ok) {
      const text = await res.text();
      let parsed: ApiErrorBody | undefined;
      try {
        parsed = JSON.parse(text) as ApiErrorBody;
      } catch {
        parsed = undefined;
      }
      throw new VulnaError(
        `${method} ${path}: ${parsed?.error ?? (text || res.statusText)}`,
        res.status,
        parsed,
      );
    }
    return res;
  }
}

function sleep(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    if (signal?.aborted === true) {
      reject(signal.reason as Error);
      return;
    }
    const abort = (): void => {
      clearTimeout(timer);
      reject(signal?.reason as Error);
    };
    const timer = setTimeout(() => {
      signal?.removeEventListener("abort", abort);
      resolve();
    }, ms);
    signal?.addEventListener("abort", abort, { once: true });
  });
}
