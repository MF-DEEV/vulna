import { afterAll, beforeAll, expect, test } from "bun:test";
import { createRoot } from "solid-js";
import type { ScreenshotInfo } from "../bindings/ScreenshotInfo";
import { createLive } from "./live";

const shot = (id: number, run = 7): ScreenshotInfo => ({
  id,
  seq: id,
  run_id: run,
  request_ms: 0,
  at_ms: 0,
  method: "GET",
  path: "/",
  status: 500,
  tags: ["500"],
  bytes: 1,
});

const sockets: FakeSocket[] = [];
class FakeSocket {
  onopen: (() => void) | null = null;
  onmessage: ((ev: { data: string }) => void) | null = null;
  onclose: (() => void) | null = null;
  constructor() {
    sockets.push(this);
  }
  close() {
    this.onclose?.();
  }
  send() {
    // Nothing goes out in these tests.
  }
}

let held: ScreenshotInfo[] = [];
const real = { WebSocket: globalThis.WebSocket, fetch: globalThis.fetch };
beforeAll(() => {
  globalThis.WebSocket = FakeSocket as unknown as typeof WebSocket;
  globalThis.fetch = ((url: URL | string) =>
    Promise.resolve(
      new Response(JSON.stringify(String(url).includes("/api/device/screenshots") ? held : [])),
    )) as typeof fetch;
});
afterAll(() => {
  globalThis.WebSocket = real.WebSocket;
  globalThis.fetch = real.fetch;
});

const hello = (count: number) =>
  JSON.stringify({
    type: "hello",
    status: { run_id: 7, device: { screenshots: { count, enabled: true } } },
    rules: [],
    scenarios: [],
    events: [],
  });
const settle = () => new Promise((resolve) => setTimeout(resolve, 20));
const ids = (all: readonly ScreenshotInfo[]) => all.map((s) => s.id);

test("a reconnect takes Vulna's screenshots, plus newer ones from the feed", async () => {
  await createRoot(async (dispose) => {
    const live = createLive(new URL("http://vulna.test/"));
    held = [1, 2, 3].map((id) => shot(id));
    sockets.at(-1)?.onmessage?.({ data: hello(3) });
    await settle();
    expect(ids(live.screenshots())).toEqual([1, 2, 3]);

    // While the socket was down, 1 was let go and 4 and 5 were taken; 6
    // arrives on the new feed before the list does.
    held = [2, 3, 4, 5].map((id) => shot(id));
    const socket = sockets.at(-1);
    socket?.onclose?.();
    await new Promise((resolve) => setTimeout(resolve, 600));
    const next = sockets.at(-1);
    expect(next).not.toBe(socket);
    next?.onmessage?.({ data: hello(4) });
    next?.onmessage?.({ data: JSON.stringify({ type: "screenshot", screenshot: shot(6) }) });
    await settle();
    expect(ids(live.screenshots())).toEqual([2, 3, 4, 5, 6]);

    live.dispose();
    dispose();
  });
});
