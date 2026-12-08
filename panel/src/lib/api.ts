import type { ApiErrorBody } from "../bindings/ApiErrorBody";
import type { RuleConfig } from "../bindings/RuleConfig";
import type { Status } from "../bindings/Status";

export type Result<T> = { ok: true; value: T } | { ok: false; status: number; message: string };

async function call<T>(method: string, path: string, body?: unknown): Promise<Result<T>> {
  let res: Response;
  try {
    res = await fetch(path, {
      method,
      headers: body === undefined ? {} : { "content-type": "application/json" },
      body: body === undefined ? null : JSON.stringify(body),
    });
  } catch {
    return { ok: false, status: 0, message: "Vulna is not reachable." };
  }
  if (res.status === 204) return { ok: true, value: undefined as T };
  const text = await res.text();
  let parsed: unknown = null;
  try {
    parsed = text ? JSON.parse(text) : null;
  } catch {
    // Not JSON; fall through with the raw text.
  }
  if (res.ok) return { ok: true, value: parsed as T };
  const message =
    parsed && typeof parsed === "object" && "error" in parsed
      ? (parsed as ApiErrorBody).error
      : text || res.statusText;
  return { ok: false, status: res.status, message: tidy(message) };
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
  createRule: (rule: RuleConfig) => call<RuleConfig>("POST", "/api/rules", rule),
  updateRule: (id: string, rule: RuleConfig) => call<RuleConfig>("PUT", ruleUrl(id), rule),
  deleteRule: (id: string) => call<undefined>("DELETE", ruleUrl(id)),
};
