import type { ModuleKind } from "../bindings/ModuleKind";
import type { RuleConfig } from "../bindings/RuleConfig";

export type LatencyRule = Extract<RuleConfig, { module: "latency" }>;
export type ErrorRule = Extract<RuleConfig, { module: "error" }>;

const PREFIX: Record<ModuleKind, string> = { latency: "LAT", error: "ERR" };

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
 * A new module starts on every request but gently, so adding one to an armed
 * proxy doesn't take the whole app down at once.
 */
export function defaultRule(kind: ModuleKind, id: string): RuleConfig {
  const common = { id, enabled: true, path: "**", probability: 100 };
  return kind === "latency"
    ? { ...common, module: "latency", delay_ms: 500, jitter_ms: 100 }
    : { ...common, module: "error", status: 500, probability: 10 };
}

/** Where a rule applies, as shown on the module's patch cable. */
export function patchLabel(rule: RuleConfig): string {
  const where = rule.path === "**" ? "every request" : rule.path;
  return rule.method ? `${rule.method} ${where}` : where;
}

export const clamp = (value: number, min: number, max: number) =>
  Math.min(max, Math.max(min, value));

/** Rounds to the nearest multiple of `step` counted from `min`. */
export function snap(value: number, min: number, step: number): number {
  return min + Math.round((value - min) / step) * step;
}
