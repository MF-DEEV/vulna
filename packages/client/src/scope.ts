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
  #rules: RuleConfig[] | undefined;
  #scenarios: string[] = [];
  #armed: boolean | undefined;
  #capture: boolean | undefined;
  #playback: Playback | undefined;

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
   * Plays a scenario. On restore it stops, and a scenario that was playing
   * before (the one `vulna run` plays, say) carries on where it would be by
   * then.
   */
  async play(scenario: string, options: PlayOptions = {}): Promise<Playback> {
    await this.#keepPlayback();
    await this.#keepArmed();
    return this.client.play(scenario, options);
  }

  async stop(): Promise<Playback> {
    await this.#keepPlayback();
    return this.client.stop();
  }

  async arm(armed = true): Promise<void> {
    await this.#keepArmed();
    await this.#keepPlayback();
    await this.client.arm(armed);
  }

  disarm(): Promise<void> {
    return this.arm(false);
  }

  async setCapture(enabled: boolean): Promise<void> {
    if (this.#capture === undefined) {
      this.#capture = (await this.client.status()).capture.enabled;
    }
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
    const playback = this.#playback;
    if (playback !== undefined) {
      await attempt(() => this.client.stop());
    }
    for (const id of this.#scenarios.reverse()) {
      await attempt(() => this.client.deleteScenario(id));
    }
    const rules = this.#rules;
    if (rules !== undefined) {
      await attempt(async () => {
        const now = await this.client.rules();
        if (JSON.stringify(now) !== JSON.stringify(rules)) {
          await this.client.replaceRules(rules);
        }
      });
    }
    if (playback !== undefined) {
      await attempt(() => resume(this.client, playback));
    }
    const armed = this.#armed;
    if (armed !== undefined) {
      await attempt(() => this.client.arm(armed));
    }
    const capture = this.#capture;
    if (capture !== undefined) {
      await attempt(() => this.client.setCapture(capture));
    }
    this.#rules = undefined;
    this.#scenarios = [];
    this.#armed = undefined;
    this.#capture = undefined;
    this.#playback = undefined;
    if (errors.length > 0) {
      throw new AggregateError(errors, "Vulna could not be put back as it was");
    }
  }

  async #keepRules(): Promise<void> {
    this.#rules ??= await this.client.rules();
  }

  async #keepArmed(): Promise<void> {
    this.#armed ??= (await this.client.status()).armed;
  }

  async #keepPlayback(): Promise<void> {
    this.#playback ??= await this.client.playback();
  }
}

/**
 * Starts `before` again where it would be now, if it was playing and
 * hasn't ended since. A paused scenario comes back paused where it was.
 */
async function resume(client: VulnaClient, before: Playback): Promise<void> {
  if (before.scenario === null || before.state === "stopped" || before.length_ms <= 0) {
    return;
  }
  let at = before.position_ms;
  if (before.state === "playing") {
    at += Math.max(0, Date.now() - before.at_ms);
  }
  if (at >= before.length_ms) {
    if (!before.loop) {
      return;
    }
    at %= before.length_ms;
  }
  await client.play(before.scenario, { atMs: Math.floor(at), loop: before.loop });
  if (before.state === "paused") {
    await client.pause();
  }
}
