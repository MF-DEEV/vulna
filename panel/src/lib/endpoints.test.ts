import { describe, expect, test } from "bun:test";
import { endpointHealth, pathPatterns } from "./endpoints";
import { testApplied, testEvent } from "./testing";

describe("pathPatterns", () => {
  test("turns ids, and places with many slugs or file names, into *", () => {
    const paths = [
      "/api/products",
      "/api/products?q=sun",
      "/api/products/tide-03",
      "/api/products/orbit",
      "/api/products/low-sun",
      "/api/products/blue-dots",
      "/api/products/night-rings",
      "/api/products/orbit/reviews",
      "/api/users/42",
      "/api/users/7f3e0c2a-1b2c-4d5e-8f90-123456789abc",
      "/img/a-thumb.png",
      "/img/b.png",
      "/img/c.png",
      "/img/d.png",
      "/img/e.png",
      "/",
    ];
    const p = pathPatterns(paths);
    expect(p.get("/api/products")).toBe("/api/products");
    expect(p.get("/api/products?q=sun")).toBe("/api/products");
    expect(p.get("/api/products/orbit")).toBe("/api/products/*");
    expect(p.get("/api/products/orbit/reviews")).toBe("/api/products/*/reviews");
    expect(p.get("/api/users/42")).toBe("/api/users/*");
    expect(p.get("/api/users/7f3e0c2a-1b2c-4d5e-8f90-123456789abc")).toBe("/api/users/*");
    expect(p.get("/img/b.png")).toBe("/img/*");
    expect(p.get("/")).toBe("/");
  });

  test("keeps a handful of plain words apart", () => {
    const paths = ["/api/users", "/api/orders", "/api/carts", "/api/products", "/api/search"];
    const p = pathPatterns(paths);
    expect([...p.values()].sort()).toEqual([
      "/api/carts",
      "/api/orders",
      "/api/products",
      "/api/search",
      "/api/users",
    ]);
  });

  test("stays fast with thousands of distinct paths", () => {
    const paths = Array.from({ length: 5000 }, (_, i) => `/img/photo-${String(i)}.jpg`);
    const t0 = performance.now();
    const p = pathPatterns(paths);
    expect(performance.now() - t0).toBeLessThan(100);
    expect(new Set(p.values())).toEqual(new Set(["/img/*"]));
  });

  test("keeps a few slugs as they are", () => {
    const p = pathPatterns(["/p/a-1", "/p/b-2"]);
    expect(p.get("/p/a-1")).toBe("/p/a-1");
  });
});

describe("endpointHealth", () => {
  const now = 200_000;
  const at = (seq: number, over: Parameters<typeof testEvent>[0] = {}) =>
    testEvent({ seq, id: seq, started_at_ms: now - 1000, ...over });

  test("counts, health, p95 and the requests to inspect, busiest first", () => {
    const rows = endpointHealth(
      [
        at(1, { path: "/a", total_ms: 10 }),
        at(2, { path: "/a", total_ms: 30 }),
        at(3, { path: "/a", status: 503, applied: [testApplied({ module: "error", tag: "503" })] }),
        at(4, { path: "/b", method: "POST" }),
      ],
      now,
      60_000,
    );
    expect(rows.map((r) => `${r.method} ${r.pattern}`)).toEqual(["GET /a", "POST /b"]);
    const a = rows[0];
    expect(a?.requests).toBe(3);
    expect(a?.ok).toBe(2);
    expect(a?.broken).toBe(1);
    expect(a?.failed).toBe(1);
    expect(Math.round(a?.healthPct ?? 0)).toBe(67);
    expect(a?.p95).toBe(30);
    expect(a?.latest.seq).toBe(3);
    expect(a?.latestBroken?.seq).toBe(3);
    expect(rows[1]?.latestBroken).toBeNull();
  });

  test("a request with no answer counts as failed; old ones fall out of the window", () => {
    const rows = endpointHealth(
      [
        at(1, { status: null, path: "/a" }),
        testEvent({ seq: 2, started_at_ms: now - 120_000, path: "/a" }),
      ],
      now,
      60_000,
    );
    expect(rows[0]?.requests).toBe(1);
    expect(rows[0]?.failed).toBe(1);
    expect(rows[0]?.healthPct).toBe(0);
    expect(endpointHealth([testEvent({ started_at_ms: 0 })], now, null)).toHaveLength(1);
  });

  test("leaves out connections an Offline rule reset", () => {
    expect(endpointHealth([at(1, { connection: "new", method: "-" })], now, null)).toEqual([]);
  });

  test("keeps at most `limit` rows", () => {
    const words = ["users", "orders", "carts", "items", "search", "login", "logout", "health"];
    const events = words.map((w, i) => at(i + 1, { path: `/${w}` }));
    expect(endpointHealth(events, now, null, 5)).toHaveLength(5);
  });
});
