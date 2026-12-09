import type { DropMode } from "../bindings/DropMode";
import type { NetworkProfile } from "../bindings/NetworkProfile";
import type { ModuleKind } from "../bindings/ModuleKind";
import type { Mutation } from "../bindings/Mutation";
import type { RuleConfig } from "../bindings/RuleConfig";
import { formatBytes } from "./diff";
import { formatPercent, ruleTarget } from "./events";

export type LatencyRule = Extract<RuleConfig, { module: "latency" }>;
export type ErrorRule = Extract<RuleConfig, { module: "error" }>;
export type MutateRule = Extract<RuleConfig, { module: "mutate" }>;

const PREFIX: Record<ModuleKind, string> = {
  latency: "LAT",
  error: "ERR",
  drop: "DRP",
  timeout: "TMO",
  bandwidth: "NET",
  offline: "OFF",
  mutate: "MUT",
};

export type BandwidthRule = Extract<RuleConfig, { module: "bandwidth" }>;

/** Network profiles with the Rack's labels and their numbers (as in Vulna). */
export const NETWORK_PROFILES: readonly {
  value: NetworkProfile;
  label: string;
  down: number;
  up: number;
  latency: number;
}[] = [
  { value: "edge", label: "EDGE", down: 240, up: 200, latency: 400 },
  { value: "3g", label: "3G", down: 780, up: 330, latency: 100 },
  { value: "4g", label: "4G", down: 50_000, up: 10_000, latency: 50 },
  { value: "wifi", label: "Wi-Fi", down: 40_000, up: 33_000, latency: 1 },
  { value: "custom", label: "custom", down: 0, up: 0, latency: 0 },
];

/** Upper bound for a custom rate, as in Vulna. */
export const MAX_KBPS = 10_000_000;

/** `780 kbps`, `50 Mbps`. */
export function formatKbps(kbps: number): string {
  if (kbps >= 1000 && kbps % 1000 === 0) return `${String(kbps / 1000)} Mbps`;
  if (kbps >= 1000) return `${(kbps / 1000).toFixed(1)} Mbps`;
  return `${String(kbps)} kbps`;
}

/**
 * What a `throttled …` tag stands for: the preset's numbers, or the custom
 * download rate. `null` for a tag that is not a Bandwidth one.
 */
export function describeThrottleTag(tag: string): string | null {
  const name = tag.replace(/^throttled /, "");
  if (name === tag) return null;
  const preset = NETWORK_PROFILES.find((p) => p.label === name && p.value !== "custom");
  if (!preset) return `a ${name} download rate`;
  return `${name} (${formatKbps(preset.down)} down, ${formatKbps(preset.up)} up, ${String(preset.latency)} ms round trip)`;
}

/** What a Bandwidth rule's network does, e.g. `780 kbps down, 330 kbps up, +100 ms`. */
export function describeNetwork(rule: BandwidthRule): string {
  const preset = NETWORK_PROFILES.find((p) => p.value === rule.profile);
  const custom = rule.profile === "custom";
  const down = custom ? (rule.down_kbps ?? 0) : (preset?.down ?? 0);
  const up = custom ? (rule.up_kbps ?? down) : (preset?.up ?? 0);
  const latency = custom ? (rule.latency_ms ?? 0) : (preset?.latency ?? 0);
  return `${formatKbps(down)} down, ${formatKbps(up)} up, +${String(latency)} ms`;
}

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
  bandwidth: "Bandwidth",
  offline: "Offline",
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
    case "bandwidth":
      return { ...common, module: "bandwidth", profile: "3g" };
    case "offline":
      return { ...common, module: "offline" };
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

/** The rule switched to `profile`; a preset drops the custom numbers. */
export function withProfile(rule: RuleConfig, profile: NetworkProfile): RuleConfig {
  if (rule.module !== "bandwidth") return rule;
  if (profile === "custom") {
    const from = NETWORK_PROFILES.find((p) => p.value === rule.profile);
    return {
      ...rule,
      profile,
      down_kbps: rule.down_kbps ?? from?.down ?? 1000,
      up_kbps: rule.up_kbps ?? from?.up ?? 1000,
      latency_ms: rule.latency_ms ?? from?.latency ?? 0,
    };
  }
  const next: BandwidthRule = { ...rule, profile };
  delete next.down_kbps;
  delete next.up_kbps;
  delete next.latency_ms;
  return next;
}

/** The rule with one of its custom numbers set, or taken out when `undefined`. */
export function withNetworkNumber(
  rule: RuleConfig,
  key: "down_kbps" | "up_kbps" | "latency_ms",
  value: number | undefined,
): RuleConfig {
  if (rule.module !== "bandwidth") return rule;
  const next: BandwidthRule = { ...rule };
  if (value !== undefined) next[key] = value;
  else if (key === "down_kbps") delete next.down_kbps;
  else if (key === "up_kbps") delete next.up_kbps;
  else delete next.latency_ms;
  return next;
}

/** Whether an Offline rule covers every request at 100%, so Vulna resets whole connections. */
export const takesNetworkDown = (rule: RuleConfig): boolean =>
  rule.module === "offline" &&
  rule.path === "**" &&
  !rule.method &&
  !rule.header &&
  rule.probability >= 100;

/**
 * What a rule does, in a few words for a card: `+1500 ms ± 500 ms`,
 * `answers 503`, `null, wrong type in 15% of values`.
 */
export function ruleEffect(rule: RuleConfig): string {
  switch (rule.module) {
    case "latency":
      return rule.jitter_ms > 0
        ? `+${String(rule.delay_ms)} ms ± ${String(rule.jitter_ms)} ms`
        : `+${String(rule.delay_ms)} ms`;
    case "error":
      return `answers ${String(rule.status)}`;
    case "drop":
      return rule.mode === "hang"
        ? "holds the connection open"
        : rule.mode === "before_headers"
          ? "closes before the headers"
          : rule.after_bytes === undefined
            ? "cuts the body halfway"
            : `cuts the body after ${formatBytes(rule.after_bytes)}`;
    case "timeout":
      return `${String(rule.status)} after ${String(rule.after_ms / 1000)} s`;
    case "bandwidth": {
      const preset = NETWORK_PROFILES.find((p) => p.value === rule.profile);
      return rule.profile === "custom"
        ? describeNetwork(rule)
        : `throttled to ${preset?.label ?? ""}`;
    }
    case "offline":
      return "resets connections";
    case "mutate": {
      const kinds =
        rule.mutations.length === 0 || rule.mutations.length === MUTATIONS.length
          ? "any corruption"
          : rule.mutations.map((m) => MUTATIONS.find((x) => x.kind === m)?.label ?? m).join(", ");
      return `${kinds} in ${formatPercent(rule.rate)} of values`;
    }
  }
}
