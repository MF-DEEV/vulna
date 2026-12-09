export type { ApiErrorBody } from "../../../panel/src/bindings/ApiErrorBody.ts";
export type { CaptureSettings } from "../../../panel/src/bindings/CaptureSettings.ts";
export type { ImportResult } from "../../../panel/src/bindings/ImportResult.ts";
export type { Playback } from "../../../panel/src/bindings/Playback.ts";
export type { PlaybackState } from "../../../panel/src/bindings/PlaybackState.ts";
export type { RequestEvent } from "../../../panel/src/bindings/RequestEvent.ts";
export type { RuleConfig } from "../../../panel/src/bindings/RuleConfig.ts";
export type { ScenarioConfig } from "../../../panel/src/bindings/ScenarioConfig.ts";
export type { ServerMessage } from "../../../panel/src/bindings/ServerMessage.ts";
export type { SessionReport } from "../../../panel/src/bindings/SessionReport.ts";
export type { Status } from "../../../panel/src/bindings/Status.ts";

import type { RuleConfig } from "../../../panel/src/bindings/RuleConfig.ts";
import type { ScenarioConfig } from "../../../panel/src/bindings/ScenarioConfig.ts";

/** Keys Vulna fills in when a new rule leaves them out. */
type Defaulted =
  "enabled" | "path" | "probability" | "jitter_ms" | "mode" | "profile" | "mutations" | "rate";

type Loosen<T> = T extends unknown
  ? Omit<T, Extract<keyof T, Defaulted>> & Partial<Pick<T, Extract<keyof T, Defaulted>>>
  : never;

/** A rule as `POST /api/rules` takes it: like `[[rule]]`, defaults left out. */
export type RuleInput = Loosen<RuleConfig>;

/** Some of a rule's keys, to change and keep the rest. */
export type RulePatch = RuleInput extends infer R
  ? R extends unknown
    ? Partial<R>
    : never
  : never;

/** A scenario as `POST /api/scenarios` takes it. */
export type ScenarioInput = Omit<ScenarioConfig, "loop"> & { loop?: boolean };
