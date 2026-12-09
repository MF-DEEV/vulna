import type { PlayOptions, VulnaClient } from "./client.ts";
import type {
  Playback,
  RuleConfig,
  RuleInput,
  RulePatch,
  ScenarioConfig,
  ScenarioInput,
} from "./types.ts";

/**
 * Changes to Vulna that undo themselves: everything done through a scope is
 * put back by {@link VulnaScope.restore}, so one test's rules, scenario,
 * ARM and capture switches never leak into the next.
 */
export class VulnaScope {
  readonly #client: VulnaClient | (() => VulnaClient);
  // Promises, taken before the first change, so calls made at once keep the
  // state from before all of them.
  #rules: Promise<RuleConfig[]> | undefined;
  #scenarios: string[] = [];
  #armed: Promise<boolean> | undefined;
  #capture: Promise<boolean> | undefined;
  #playback: Promise<Playback> | undefined;
  #playerTouched = false;

  /** `client` may be a function, for a Vulna whose address is known only later. */
  constructor(client: VulnaClient | (() => VulnaClient)) {
    this.#client = client;
  }

  get client(): VulnaClient {
    return typeof this.#client === "function" ? this.#client() : this.#client;
  }

  async addRule(rule: RuleInput): Promise<RuleConfig> {
    await this.#keepRules();
    return this.client.addRule(rule);
  }

  async putRule(id: string, rule: RuleInput): Promise<RuleConfig> {
    await this.#keepRules();
    return this.client.putRule(id, rule);
  }

  async patchRule(id: string, patch: RulePatch): Promise<RuleConfig> {
    await this.#keepRules();
    return this.client.patchRule(id, patch);
  }

  async enableRule(id: string): Promise<RuleConfig> {
    await this.#keepRules();
    return this.client.enableRule(id);
  }

  async disableRule(id: string): Promise<RuleConfig> {
    await this.#keepRules();
    return this.client.disableRule(id);
  }

  async deleteRule(id: string): Promise<void> {
    await this.#keepRules();
    await this.client.deleteRule(id);
  }

  /** Adds a scenario that is deleted again on restore. */
  async addScenario(scenario: ScenarioInput): Promise<ScenarioConfig> {
    const added = await this.client.addScenario(scenario);
    this.#scenarios.push(added.id);
    return added;
  }

  /**
   * Plays a scenario. On restore it stops, or a scenario that was playing
   * before (the one `vulna run` plays, say) carries on where it would be by
   * then.
   */
  async play(scenario: string, options: PlayOptions = {}): Promise<Playback> {
    await Promise.all([this.#keepPlayback(), this.#keepArmed()]);
    this.#playerTouched = true;
    return this.client.play(scenario, options);
  }

  async stop(): Promise<Playback> {
    await Promise.all([this.#keepPlayback(), this.#keepArmed()]);
    this.#playerTouched = true;
    return this.client.stop();
  }

  /** Arms Vulna, or turns SAFE on, which pauses a playing scenario until restore. */
  async arm(armed = true): Promise<void> {
    await Promise.all([this.#keepPlayback(), this.#keepArmed()]);
    await this.client.arm(armed);
  }

  disarm(): Promise<void> {
    return this.arm(false);
  }

  async setCapture(enabled: boolean): Promise<void> {
    this.#capture ??= this.client.status().then((s) => s.capture.enabled);
    await this.#capture;
    await this.client.setCapture(enabled);
  }

  /** Puts back everything changed through this scope, and forgets it. */
  async restore(): Promise<void> {
    const errors: unknown[] = [];
    const attempt = async (step: () => Promise<unknown>): Promise<void> => {
      try {
        await step();
      } catch (err) {
        errors.push(err);
      }
    };
    const playback = await this.#playback?.catch(() => undefined);
    const armed = await this.#armed?.catch(() => undefined);
    const capture = await this.#capture?.catch(() => undefined);
    const rules = await this.#rules?.catch(() => undefined);
    const touched = this.#playerTouched;

    // A scenario the test played may use rules or scenarios about to go.
    if (touched && playback !== undefined && !playing(playback)) {
      await attempt(() => this.client.stop());
    }
    for (const id of this.#scenarios.reverse()) {
      await attempt(() => this.client.deleteScenario(id));
    }
    if (rules !== undefined) {
      await attempt(async () => {
        const now = await this.client.rules();
        if (JSON.stringify(now) !== JSON.stringify(rules)) {
          await this.client.replaceRules(rules);
        }
      });
    }
    if (touched && playback !== undefined && playing(playback)) {
      await attempt(() => carryOn(this.client, playback));
    }
    if (armed !== undefined) {
      await attempt(async () => {
        await this.client.arm(armed);
        // SAFE paused the scenario that played; arming doesn't resume it.
        const now = await this.client.playback();
        if (armed && !touched && playback?.state === "playing" && now.state === "paused") {
          await this.client.resume();
        }
      });
    }
    if (capture !== undefined) {
      await attempt(() => this.client.setCapture(capture));
    }
    this.#rules = undefined;
    this.#scenarios = [];
    this.#armed = undefined;
    this.#capture = undefined;
    this.#playback = undefined;
    this.#playerTouched = false;
    if (errors.length > 0) {
      throw new AggregateError(errors, "Vulna could not be put back as it was");
    }
  }

  async #keepRules(): Promise<void> {
    this.#rules ??= this.client.rules();
    await this.#rules;
  }

  async #keepArmed(): Promise<void> {
    this.#armed ??= this.client.status().then((s) => s.armed);
    await this.#armed;
  }

  async #keepPlayback(): Promise<void> {
    this.#playback ??= this.client.playback();
    await this.#playback;
  }
}

function playing(playback: Playback): boolean {
  return playback.scenario !== null && playback.state !== "stopped" && playback.length_ms > 0;
}

/**
 * Plays `before` again from where it would be now (by Vulna's clock), or
 * stops the player if it would have ended. Starting replaces whatever
 * plays, so the scenario never seems to stop on the way. A paused scenario
 * comes back paused where it was.
 */
async function carryOn(client: VulnaClient, before: Playback): Promise<void> {
  const scenario = before.scenario;
  if (scenario === null) {
    return;
  }
  let at = before.position_ms;
  if (before.state === "playing") {
    const now = (await client.playback()).at_ms;
    at += Math.max(0, now - before.at_ms);
  }
  if (at >= before.length_ms) {
    if (!before.loop) {
      await client.stop();
      return;
    }
    at %= before.length_ms;
  }
  await client.play(scenario, { atMs: Math.floor(at), loop: before.loop });
  if (before.state === "paused") {
    await client.pause();
  }
}
