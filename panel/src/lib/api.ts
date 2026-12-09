import type { ApiErrorBody } from "../bindings/ApiErrorBody";
import type { CapturedExchange } from "../bindings/CapturedExchange";
import type { MutatePreviewRequest } from "../bindings/MutatePreviewRequest";
import type { MutationPreview } from "../bindings/MutationPreview";
import type { RuleConfig } from "../bindings/RuleConfig";
import type { Status } from "../bindings/Status";

export type Result<T> = { ok: true; value: T } | { ok: false; status: number; message: string };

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
    return { ok: false, status: res.status, message: errorMessage(res, parsed) };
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

/** axum prefixes JSON errors with a generic sentence; keep the useful part. */
function tidy(message: string): string {
  return message
    .replace(/^Failed to deserialize the JSON body into the target type: /, "")
    .replace(/ at line \d+ column \d+$/, "");
}

const ruleUrl = (id: string) => `/api/rules/${encodeURIComponent(id)}`;

export const api = {
  arm: (armed: boolean) => call<Status>("PUT", "/api/arm", { armed }),
  capture: (enabled: boolean) => call<Status>("PUT", "/api/capture", { enabled }),
  /** `run` makes a `seq` from before Vulna restarted a 404, not another request. */
  exchange: (seq: number, run: number) =>
    call<CapturedExchange>("GET", `/api/events/${String(seq)}/body?run=${String(run)}`),
  previewMutation: (request: MutatePreviewRequest) =>
    call<MutationPreview>("POST", "/api/mutate/preview", request),
  createRule: (rule: RuleConfig) => call<RuleConfig>("POST", "/api/rules", rule),
  updateRule: (id: string, rule: RuleConfig) => call<RuleConfig>("PUT", ruleUrl(id), rule),
  deleteRule: (id: string) => call<undefined>("DELETE", ruleUrl(id)),
};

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
