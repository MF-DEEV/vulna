import type { AppliedModule } from "../bindings/AppliedModule";
import type { RequestEvent } from "../bindings/RequestEvent";

/** A request event for tests, with `over` on top of a plain 200. */
export function testEvent(over: Partial<RequestEvent> = {}): RequestEvent {
  return {
    id: 1,
    seq: 1,
    started_at_ms: 100_000,
    method: "GET",
    version: "HTTP/1.1",
    path: "/api/feed",
    connection: null,
    upstream: "api",
    upstream_status: 200,
    status: 200,
    upstream_ms: 10,
    injected_ms: 0,
    total_ms: 10,
    applied: [],
    error: null,
    upgrade: false,
    body: null,
    captured: false,
    mutation: null,
    ...over,
  };
}

/** A fired rule for tests. */
export function testApplied(over: Partial<AppliedModule> = {}): AppliedModule {
  return {
    rule_id: "r",
    module: "error",
    tag: "500",
    path: "**",
    method: null,
    probability: 100,
    ...over,
  };
}
