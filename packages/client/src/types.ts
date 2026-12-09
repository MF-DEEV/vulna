export type { ApiErrorBody } from "../../../panel/src/bindings/ApiErrorBody.ts";
export type { ArmRequest } from "../../../panel/src/bindings/ArmRequest.ts";
export type { CaptureRequest } from "../../../panel/src/bindings/CaptureRequest.ts";
export type { CapturedExchange } from "../../../panel/src/bindings/CapturedExchange.ts";
export type { ImportRequest } from "../../../panel/src/bindings/ImportRequest.ts";
export type { LoopRequest } from "../../../panel/src/bindings/LoopRequest.ts";
export type { SeekRequest } from "../../../panel/src/bindings/SeekRequest.ts";
export type { StartRequest } from "../../../panel/src/bindings/StartRequest.ts";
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

import type { HeaderMatch } from "../../../panel/src/bindings/HeaderMatch.ts";
import type { Module } from "../../../panel/src/bindings/Module.ts";
import type { RuleConfig } from "../../../panel/src/bindings/RuleConfig.ts";
import type { ScenarioConfig } from "../../../panel/src/bindings/ScenarioConfig.ts";
import type { Track } from "../../../panel/src/bindings/Track.ts";

/** Keys Vulna fills in when a new rule leaves them out. */
type Defaulted =
  "enabled" | "path" | "probability" | "jitter_ms" | "mode" | "profile" | "mutations" | "rate";

/** A Timeout rule's `status` defaults to 504; an Error rule's has no default. */
type DefaultedIn<T> = T extends { module: "timeout" } ? Defaulted | "status" : Defaulted;

type Loosen<T> = T extends unknown
  ? Omit<T, Extract<keyof T, DefaultedIn<T>>> & Partial<Pick<T, Extract<keyof T, DefaultedIn<T>>>>
  : never;

/** A rule as `POST /api/rules` takes it: like `[[rule]]`, defaults left out. */
export type RuleInput = Loosen<RuleConfig>;

/** Some of a rule's keys, to change and keep the rest. */
export type RulePatch = RuleInput extends infer R
  ? R extends unknown
    ? Partial<R>
    : never
  : never;

/** A scenario block as the API takes it: Rack rules, or a disturbance of its own. */
export type BlockInput = {
  name?: string;
  track: Track;
  start_ms: number;
  duration_ms: number;
} & (
  | { rules: string[] }
  | ({
      method?: string;
      path?: string;
      header?: HeaderMatch;
      probability?: number;
    } & Loosen<Module>)
);

/** A scenario as `POST /api/scenarios` takes it. */
export type ScenarioInput = Omit<ScenarioConfig, "loop" | "block"> & {
  loop?: boolean;
  block: BlockInput[];
};
