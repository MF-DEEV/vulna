import type { DropMode } from "../bindings/DropMode";
import type { ModuleKind } from "../bindings/ModuleKind";
import type { Mutation } from "../bindings/Mutation";
import type { RuleConfig } from "../bindings/RuleConfig";
import { ruleTarget } from "./events";

export type LatencyRule = Extract<RuleConfig, { module: "latency" }>;
export type ErrorRule = Extract<RuleConfig, { module: "error" }>;
export type MutateRule = Extract<RuleConfig, { module: "mutate" }>;

const PREFIX: Record<ModuleKind, string> = {
  latency: "LAT",
  error: "ERR",
  drop: "DRP",
  timeout: "TMO",
  mutate: "MUT",
};

/** How a Drop module breaks the connection, with the Rack's labels. */
export const DROP_MODES: readonly { value: DropMode; label: string }[] = [
  { value: "before_headers", label: "before headers" },
  { value: "mid_body", label: "mid-body" },
  { value: "hang", label: "hang" },
];

/** Status codes offered by the Timeout module. */
export const TIMEOUT_STATUSES = [504, 408, 503] as const;

/** Every mutation, in the order the Rack lists them, with a short label. */
export const MUTATIONS: readonly { kind: Mutation; label: string }[] = [
  { kind: "null", label: "null" },
  { kind: "wrong_type", label: "wrong type" },
  { kind: "missing_key", label: "missing key" },
  { kind: "empty_array", label: "empty array" },
  { kind: "long_string", label: "long string" },
  { kind: "odd_chars", label: "odd chars" },
];

/** The largest seed the API accepts (exact as a JavaScript number). */
export const MAX_SEED = Number.MAX_SAFE_INTEGER;

/** Title of a module kind, as shown on its card. */
export const MODULE_NAME: Record<ModuleKind, string> = {
  latency: "Latency",
  error: "Error",
  drop: "Drop",
  timeout: "Timeout",
  mutate: "Mutate",
};

/** Status codes offered by the Error module's buttons. */
export const ERROR_STATUSES = [500, 502, 503, 504, 429, 401] as const;

/** `LAT-01`, `LAT-02`, ... skipping ids that are taken. */
export function nextId(kind: ModuleKind, rules: readonly RuleConfig[]): string {
  const taken = new Set(rules.map((r) => r.id));
  for (let n = 1; ; n++) {
    const id = `${PREFIX[kind]}-${String(n).padStart(2, "0")}`;
    if (!taken.has(id)) return id;
  }
}

/**
 * A new module starts switched off, matching every request: set it up, then
 * turn it on. Adding one to an armed proxy changes nothing until then.
 */
export function defaultRule(kind: ModuleKind, id: string): RuleConfig {
  const common = { id, enabled: false, path: "**", probability: 100 };
  switch (kind) {
    case "latency":
      return { ...common, module: "latency", delay_ms: 500, jitter_ms: 100 };
    case "error":
      return { ...common, module: "error", status: 500, probability: 10 };
    case "drop":
      return { ...common, module: "drop", mode: "mid_body", probability: 10 };
    case "timeout":
      return { ...common, module: "timeout", after_ms: 5000, status: 504, probability: 10 };
    case "mutate":
      return {
        ...common,
        module: "mutate",
        mutations: MUTATIONS.map((m) => m.kind),
        rate: 10,
        probability: 50,
      };
  }
}

/** Turns one mutation on or off, keeping the Rack's order and at least one on. */
export function toggleMutation(current: readonly Mutation[], kind: Mutation): Mutation[] {
  const on = new Set(current);
  if (on.has(kind)) {
    if (on.size === 1) return [...current];
    on.delete(kind);
  } else {
    on.add(kind);
  }
  return MUTATIONS.map((m) => m.kind).filter((k) => on.has(k));
}

/** Where a rule applies, as shown on the module's patch cable. */
export function patchLabel(rule: RuleConfig): string {
  return ruleTarget(rule.path, rule.method);
}

/** Pixels of wheel or trackpad scroll that make one step on a knob or fader. */
export const WHEEL_NOTCH_PX = 50;

export const clamp = (value: number, min: number, max: number) =>
  Math.min(max, Math.max(min, value));

/** Rounds to the nearest multiple of `step` counted from `min`. */
export function snap(value: number, min: number, step: number): number {
  return min + Math.round((value - min) / step) * step;
}
