import { describe, expect, test } from "bun:test";
import type { RequestEvent } from "../bindings/RequestEvent";
import {
  browserAddress,
  keyText,
  modifiersOf,
  momentOf,
  parseFrame,
  sameViewport,
  screenshotFor,
  screenshotUrl,
  SETTLE_MS,
  startUrl,
  toPage,
  viewportFor,
} from "./screen";

const event = (over: Partial<RequestEvent> = {}): RequestEvent =>
  ({
    id: 1,
    seq: 7,
    started_at_ms: 1_000,
    total_ms: 250.4,
    method: "GET",
    path: "/api/orders",
    applied: [],
    ...over,
  }) as RequestEvent;

describe("screen", () => {
  test("shows a request a moment after its response", () => {
    expect(momentOf(event())).toBe(1_000 + 250 + SETTLE_MS);
  });

  test("lays the page out like the device", () => {
    expect(viewportFor("phone", false, { width: 0, height: 0 })).toEqual({
      width: 390,
      height: 844,
      scale: 3,
      mobile: true,
    });
    expect(viewportFor("tablet", true, { width: 0, height: 0 })).toMatchObject({
      width: 1180,
      height: 820,
      mobile: true,
    });
    expect(viewportFor("laptop", false, { width: 0, height: 0 }).mobile).toBe(false);
    expect(viewportFor("fill", false, { width: 99.6, height: 9000 })).toMatchObject({
      width: 200,
      height: 4096,
    });
    const v = viewportFor("phone", false, { width: 0, height: 0 });
    expect(sameViewport(v, { ...v })).toBe(true);
    expect(sameViewport(v, { ...v, mobile: false })).toBe(false);
    expect(sameViewport(null, v)).toBe(false);
  });

  test("maps keys and points to the page", () => {
    expect(modifiersOf({ altKey: true, ctrlKey: false, metaKey: true, shiftKey: true })).toBe(13);
    expect(keyText({ key: "a", ctrlKey: false, metaKey: false })).toBe("a");
    expect(keyText({ key: "ł", ctrlKey: false, metaKey: false })).toBe("ł");
    expect(keyText({ key: "Enter", ctrlKey: false, metaKey: false })).toBe("\r");
    expect(keyText({ key: "ArrowLeft", ctrlKey: false, metaKey: false })).toBeNull();
    expect(keyText({ key: "c", ctrlKey: true, metaKey: false })).toBeNull();
    const rect = { left: 10, top: 20, width: 195, height: 422 };
    expect(toPage({ x: 10 + 97.5, y: 20 + 211 }, rect, { width: 390, height: 844 })).toEqual({
      x: 195,
      y: 422,
    });
    expect(toPage({ x: -50, y: 9999 }, rect, { width: 390, height: 844 })).toEqual({
      x: 0,
      y: 844,
    });
  });

  test("reads frames off the stream", () => {
    const buf = new ArrayBuffer(11);
    new DataView(buf).setBigUint64(0, 1_796_793_764_880n, true);
    new Uint8Array(buf).set([0xff, 0xd8, 0xff], 8);
    const frame = parseFrame(buf);
    expect(frame?.atMs).toBe(1_796_793_764_880);
    expect(frame?.jpeg.size).toBe(3);
    expect(parseFrame(new ArrayBuffer(8))).toBeNull();
  });

  test("finds a request's screenshot in its own run", () => {
    const shot = { id: 3, seq: 7, run_id: 42 } as Parameters<typeof screenshotFor>[0][number];
    expect(screenshotFor([shot], event(), 42)?.id).toBe(3);
    expect(screenshotFor([shot], event(), 41)).toBeUndefined();
    expect(screenshotFor([shot], event({ seq: 8 }), 42)).toBeUndefined();
    expect(screenshotUrl(3, 42)).toBe("/api/device/screenshots/3?run=42");
  });

  test("resolves addresses for the browser", () => {
    expect(browserAddress("https://example.com/x", null)).toBe("https://example.com/x");
    expect(browserAddress("cart?x=1", "http://127.0.0.1:8070/home")).toBe(
      "http://127.0.0.1:8070/cart?x=1",
    );
    expect(browserAddress("//evil.example", "http://127.0.0.1:8070/")).toBe(
      "http://127.0.0.1:8070/evil.example",
    );
    expect(browserAddress("/\t/evil.example", "http://127.0.0.1:8070/")).toBe(
      "http://127.0.0.1:8070/evil.example",
    );
    expect(browserAddress("settings", null)).toBeNull();
    expect(browserAddress("  ", "http://x/")).toBeNull();
    expect(startUrl("http://0.0.0.0:8070")).toBe("http://127.0.0.1:8070/");
    expect(startUrl("http://127.0.0.1:8070")).toBe("http://127.0.0.1:8070/");
    expect(startUrl(null)).toBeUndefined();
  });
});
