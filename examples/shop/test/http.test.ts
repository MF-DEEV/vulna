import { afterAll, describe, expect, test } from "bun:test";

import {
  BadResponseError,
  HttpError,
  NetworkError,
  TimeoutError,
  describe as describeError,
  request,
} from "../web/http.ts";

const hits = new Map<string, number>();
const server = Bun.serve({
  port: 0,
  hostname: "127.0.0.1",
  async fetch(req) {
    const path = new URL(req.url).pathname;
    const n = (hits.get(path) ?? 0) + 1;
    hits.set(path, n);
    switch (path) {
      case "/ok":
        return Response.json({ ok: true });
      case "/flaky":
        return n < 3 ? new Response(null, { status: 503 }) : Response.json({ n });
      case "/busy":
        return new Response(null, { status: 429 });
      case "/broken":
        return Response.json({ error: "boom" }, { status: 500 });
      case "/missing":
        return Response.json({ error: "No such print" }, { status: 404 });
      case "/slow":
        await Bun.sleep(300);
        return Response.json({ late: true });
      case "/not-json":
        return new Response("<html>");
      case "/echo":
        return Response.json({ method: req.method, body: (await req.json()) as unknown });
      default:
        return new Response(null, { status: 404 });
    }
  },
});
const url = (path: string) => `http://127.0.0.1:${String(server.port)}${path}`;
afterAll(() => server.stop(true));

describe("request", () => {
  test("returns the JSON body", async () => {
    expect(await request(url("/ok"))).toEqual({ ok: true });
  });

  test("retries a GET on 503 and gives up after two retries on 429", async () => {
    const retries: number[] = [];
    expect(await request(url("/flaky"), { onRetry: (n) => retries.push(n) })).toEqual({ n: 3 });
    expect(retries).toEqual([1, 2]);
    const err = await request(url("/busy")).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(HttpError);
    expect(hits.get("/busy")).toBe(3);
  });

  test("doesn't retry a 500, a 404 or a POST", async () => {
    await request(url("/broken")).catch(() => undefined);
    expect(hits.get("/broken")).toBe(1);
    const missing = await request(url("/missing")).catch((e: unknown) => e);
    expect(missing).toBeInstanceOf(HttpError);
    expect((missing as HttpError).body).toEqual({ error: "No such print" });
    hits.delete("/flaky");
    await request(url("/flaky"), { method: "POST", body: {} }).catch(() => undefined);
    expect(hits.get("/flaky")).toBe(1);
  });

  test("sends a JSON body", async () => {
    expect(await request(url("/echo"), { method: "POST", body: { a: 1 } })).toEqual({
      method: "POST",
      body: { a: 1 },
    });
  });

  test("times out without retrying", async () => {
    const err = await request(url("/slow"), { timeoutMs: 50 }).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(TimeoutError);
    expect(hits.get("/slow")).toBe(1);
  });

  test("tells a refused connection and a body that isn't JSON apart", async () => {
    const refused = await request("http://127.0.0.1:9/", { retries: 0 }).catch((e: unknown) => e);
    expect(refused).toBeInstanceOf(NetworkError);
    const bad = await request(url("/not-json"), { retries: 0 }).catch((e: unknown) => e);
    expect(bad).toBeInstanceOf(BadResponseError);
  });

  test("stops when the caller aborts", async () => {
    const controller = new AbortController();
    const pending = request(url("/slow"), { signal: controller.signal });
    controller.abort();
    const err = await pending.catch((e: unknown) => e);
    expect((err as Error).name).toBe("AbortError");
  });
});

describe("describe", () => {
  test("words each failure for people", () => {
    expect(describeError(new NetworkError(null)).title).toBe("Can't reach the shop");
    expect(describeError(new TimeoutError(5000)).detail).toBe("It didn't answer within 5 seconds.");
    expect(describeError(new HttpError(503, null)).detail).toBe("The server answered 503.");
    expect(describeError(new HttpError(429, null)).title).toMatch(/Lots of people/);
    expect(describeError(new HttpError(409, { error: "Sold out" })).detail).toBe("Sold out");
  });
});
