import type { ApiErrorBody } from "../bindings/ApiErrorBody";
import type { AndroidDevice } from "../bindings/AndroidDevice";
import type { CapturedExchange } from "../bindings/CapturedExchange";
import type { DeviceCommand } from "../bindings/DeviceCommand";
import type { DeviceStatus } from "../bindings/DeviceStatus";
import type { ImportRequest } from "../bindings/ImportRequest";
import type { ImportResult } from "../bindings/ImportResult";
import type { MutatePreviewRequest } from "../bindings/MutatePreviewRequest";
import type { MutationPreview } from "../bindings/MutationPreview";
import type { Playback } from "../bindings/Playback";
import type { ScenarioConfig } from "../bindings/ScenarioConfig";
import type { StartAndroidRequest } from "../bindings/StartAndroidRequest";
import type { StartIosRequest } from "../bindings/StartIosRequest";
import type { IosDevice } from "../bindings/IosDevice";
import type { StartBrowserRequest } from "../bindings/StartBrowserRequest";
import type { StartRequest } from "../bindings/StartRequest";
import type { RuleConfig } from "../bindings/RuleConfig";
import type { Status } from "../bindings/Status";

export type Result<T> =
  | { ok: true; value: T }
  | {
      ok: false;
      status: number;
      message: string;
      /** The key at fault (`duration_ms`, `status`), when Vulna names one. */
      field?: string;
      /** The scenario block at fault, by position from 0. */
      block?: number;
    };

/** Never throws: every failure comes back as a `Result` the UI can show. */
async function call<T>(method: string, path: string, body?: unknown): Promise<Result<T>> {
  try {
    const res = await fetch(path, {
      method,
      headers: body === undefined ? {} : { "content-type": "application/json" },
      body: body === undefined ? null : JSON.stringify(body),
    });
    if (res.status === 204) return { ok: true, value: undefined as T };
    const text = await res.text();
    let parsed: unknown = null;
    try {
      parsed = text ? JSON.parse(text) : null;
    } catch {
      // Not JSON, for example an HTML error page from something in between.
    }
    if (res.ok) return { ok: true, value: parsed as T };
    return { ok: false, status: res.status, message: errorMessage(res, parsed), ...where(parsed) };
  } catch {
    return { ok: false, status: 0, message: "Vulna is not reachable." };
  }
}

/** Vulna's own `{"error": "..."}`, or the status line for anything else. */
export function errorMessage(res: { status: number; statusText: string }, parsed: unknown): string {
  if (parsed && typeof parsed === "object" && "error" in parsed) {
    const error = (parsed as ApiErrorBody).error as unknown;
    if (typeof error === "string" && error) return tidy(error);
  }
  const line = `${String(res.status)} ${res.statusText}`.trim();
  return `Vulna answered ${line}.`;
}

/** The `field` and `block` of Vulna's error, when it has them. */
function where(parsed: unknown): { field?: string; block?: number } {
  if (!parsed || typeof parsed !== "object") return {};
  const { field, block } = parsed as Partial<ApiErrorBody>;
  return {
    ...(typeof field === "string" ? { field } : {}),
    ...(typeof block === "number" ? { block } : {}),
  };
}

/** axum prefixes JSON errors with a generic sentence; keep the useful part. */
function tidy(message: string): string {
  return message
    .replace(/^Failed to deserialize the JSON body into the target type: /, "")
    .replace(/ at line \d+ column \d+$/, "");
}

const ruleUrl = (id: string) => `/api/rules/${encodeURIComponent(id)}`;
const scenarioUrl = (id: string) => `/api/scenarios/${encodeURIComponent(id)}`;

export const api = {
  arm: (armed: boolean) => call<Status>("PUT", "/api/arm", { armed }),
  capture: (enabled: boolean) => call<Status>("PUT", "/api/capture", { enabled }),
  /** `run` makes a `seq` from before Vulna restarted a 404, not another request. */
  exchange: (seq: number, run: number) =>
    call<CapturedExchange>("GET", `/api/events/${String(seq)}/body?run=${String(run)}`),
  previewMutation: (request: MutatePreviewRequest) =>
    call<MutationPreview>("POST", "/api/mutate/preview", request),
  createRule: (rule: RuleConfig) => call<RuleConfig>("POST", "/api/rules", rule),
  /** Replaces the whole list, as the tour does to put the Rack back. */
  replaceRules: (rules: RuleConfig[]) => call<RuleConfig[]>("PUT", "/api/rules", rules),
  updateRule: (id: string, rule: RuleConfig) => call<RuleConfig>("PUT", ruleUrl(id), rule),
  deleteRule: (id: string) => call<undefined>("DELETE", ruleUrl(id)),
  status: () => call<Status>("GET", "/api/status"),
  presets: () => call<ScenarioConfig[]>("GET", "/api/presets"),
  /** Adds a scenario file and the Rack rules it uses, all or nothing. */
  importScenario: (request: ImportRequest) => call<ImportResult>("POST", "/api/import", request),
  createScenario: (scenario: ScenarioConfig) =>
    call<ScenarioConfig>("POST", "/api/scenarios", scenario),
  /** `scenario` may carry a new id, which renames it. */
  updateScenario: (id: string, scenario: ScenarioConfig) =>
    call<ScenarioConfig>("PUT", scenarioUrl(id), scenario),
  deleteScenario: (id: string) => call<undefined>("DELETE", scenarioUrl(id)),
  start: (request: StartRequest) => call<Playback>("POST", "/api/playback/start", request),
  pause: () => call<Playback>("POST", "/api/playback/pause"),
  resume: () => call<Playback>("POST", "/api/playback/resume"),
  stop: () => call<Playback>("POST", "/api/playback/stop"),
  seek: (atMs: number) => call<Playback>("POST", "/api/playback/seek", { at_ms: atMs }),
  setLoop: (loop: boolean) => call<Playback>("POST", "/api/playback/loop", { loop }),
  startBrowser: (request: StartBrowserRequest) =>
    call<DeviceStatus>("POST", "/api/device/browser", request),
  stopBrowser: () => call<DeviceStatus>("DELETE", "/api/device/browser"),
  startAndroid: (request: StartAndroidRequest) =>
    call<DeviceStatus>("POST", "/api/device/android", request),
  androidDevices: () => call<AndroidDevice[]>("GET", "/api/device/android/devices"),
  startIos: (request: StartIosRequest) => call<DeviceStatus>("POST", "/api/device/ios", request),
  iosDevices: () => call<IosDevice[]>("GET", "/api/device/ios/devices"),
  deviceCommand: (command: DeviceCommand) =>
    call<undefined>("POST", "/api/device/command", command),
  setScreenshots: (enabled: boolean) =>
    call<DeviceStatus>("PUT", "/api/device/screenshots", { enabled }),
};

/** Where a scenario downloads as a file, with the Rack rules it uses. */
export const exportUrl = (id: string, format: "toml" | "json"): string =>
  `${scenarioUrl(id)}/export?format=${format}`;

/** Where the request log downloads as a HAR file; `broken` keeps only broken requests. */
export const harUrl = (broken: boolean): string => (broken ? "/api/har?broken=true" : "/api/har");

/** Starts the download of the request log as a HAR file. */
export function downloadHar(broken: boolean): void {
  const link = document.createElement("a");
  link.href = harUrl(broken);
  link.download = "";
  document.body.append(link);
  link.click();
  link.remove();
}
