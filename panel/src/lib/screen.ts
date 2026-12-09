import type { DeviceCommand } from "../bindings/DeviceCommand";
import type { RequestEvent } from "../bindings/RequestEvent";
import type { ScreenshotInfo } from "../bindings/ScreenshotInfo";
import type { Viewport } from "../bindings/Viewport";
import type { Preset, Size } from "./device";
import type { VideoConfig, VideoPacket } from "./video";

/**
 * How long after a response the screen shows what the app made of it. Vulna
 * takes its screenshots this long after a module fires, too.
 */
export const SETTLE_MS = 600;

/** The moment to show for a request: a little after its response arrived. */
export function momentOf(event: RequestEvent): number {
  return Math.round(event.started_at_ms + event.total_ms + SETTLE_MS);
}

const clampSide = (n: number) => Math.min(4096, Math.max(200, Math.round(n)));

/**
 * What the browser lays the page out for. Phones and tablets get touch, a
 * mobile user agent and a dense screen; Fill takes the stage's size.
 */
export function viewportFor(preset: Preset, rotated: boolean, stage: Size): Viewport {
  const turn = (w: number, h: number): [number, number] => (rotated ? [h, w] : [w, h]);
  switch (preset) {
    case "phone": {
      const [width, height] = turn(390, 844);
      return { width, height, scale: 3, mobile: true };
    }
    case "tablet": {
      const [width, height] = turn(820, 1180);
      return { width, height, scale: 2, mobile: true };
    }
    case "laptop": {
      const [width, height] = turn(1280, 800);
      return { width, height, scale: 1, mobile: false };
    }
    case "fill":
      return {
        width: clampSide(stage.width),
        height: clampSide(stage.height),
        scale: 1,
        mobile: false,
      };
  }
}

export function sameViewport(a: Viewport | null | undefined, b: Viewport): boolean {
  return (
    !!a &&
    a.width === b.width &&
    a.height === b.height &&
    a.scale === b.scale &&
    a.mobile === b.mobile
  );
}

/** CDP's modifier bits: Alt 1, Control 2, Meta 4, Shift 8. */
export function modifiersOf(ev: {
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
}): number {
  return (ev.altKey ? 1 : 0) | (ev.ctrlKey ? 2 : 0) | (ev.metaKey ? 4 : 0) | (ev.shiftKey ? 8 : 0);
}

/** What a key types, if anything: one character, or Enter. */
export function keyText(ev: { key: string; ctrlKey: boolean; metaKey: boolean }): string | null {
  if (ev.ctrlKey || ev.metaKey) return null;
  if (ev.key === "Enter") return "\r";
  return /^.$/u.test(ev.key) ? ev.key : null;
}

/** A point on the drawn screen, in the page's CSS pixels. */
export function toPage(
  client: { x: number; y: number },
  rect: { left: number; top: number; width: number; height: number },
  viewport: Size,
): { x: number; y: number } {
  const fx = rect.width > 0 ? (client.x - rect.left) / rect.width : 0;
  const fy = rect.height > 0 ? (client.y - rect.top) / rect.height : 0;
  const clamp = (n: number, max: number) => Math.min(max, Math.max(0, n));
  return {
    x: clamp(fx * viewport.width, viewport.width),
    y: clamp(fy * viewport.height, viewport.height),
  };
}

/** A message on the device stream; see `stream_message` in vulna-api. */
export type StreamMessage =
  | { kind: "jpeg"; atMs: number; jpeg: Blob }
  | { kind: "config"; atMs: number; config: VideoConfig }
  | { kind: "packet"; packet: VideoPacket };

export function parseStreamMessage(data: ArrayBuffer): StreamMessage | null {
  if (data.byteLength < 10) return null;
  const view = new DataView(data);
  const bytes = new Uint8Array(data);
  const atMs = Number(view.getBigUint64(1, true));
  switch (bytes[0]) {
    case 0:
      return { kind: "jpeg", atMs, jpeg: new Blob([data.slice(9)], { type: "image/jpeg" }) };
    case 1: {
      if (data.byteLength < 18) return null;
      const width = view.getUint32(9, true);
      const height = view.getUint32(13, true);
      const length = bytes[17] ?? 0;
      if (data.byteLength < 18 + length) return null;
      const codec = String.fromCharCode(...bytes.subarray(18, 18 + length));
      return {
        kind: "config",
        atMs,
        config: { codec, width, height, data: bytes.slice(18 + length) },
      };
    }
    case 2:
      return { kind: "packet", packet: { atMs, key: bytes[9] === 1, data: bytes.slice(10) } };
    default:
      return null;
  }
}

export const frameUrl = (atMs: number, pick: "at" | "prev" | "next" = "at"): string =>
  `/api/device/frame?at=${String(Math.max(0, Math.round(atMs)))}&pick=${pick}`;

/** A screenshot; ids start over with each run of Vulna, so the run is part of it. */
export const screenshotUrl = (id: number, run: number): string =>
  `/api/device/screenshots/${String(id)}?run=${String(run)}`;

/** The screenshot taken for a request, if there is one. */
export function screenshotFor(
  shots: readonly ScreenshotInfo[],
  event: RequestEvent,
  runId: number | null,
): ScreenshotInfo | undefined {
  return shots.find((s) => s.seq === event.seq && s.run_id === runId);
}

/** Where an address typed in Chromium mode goes: a full URL, or a path on `base`. */
export function browserAddress(input: string, base: string | null): string | null {
  const text = input.replace(/[\t\n\r]/g, "").trim();
  if (!text) return null;
  if (/^https?:\/\//i.test(text)) return text;
  if (!base) return null;
  try {
    return new URL(`/${text.replace(/^[/\\]+/, "")}`, base).href;
  } catch {
    return null;
  }
}

/**
 * The address a device starts on: the frontend Vulna serves, reachable from
 * this machine, and from an Android device too, which Vulna gives the
 * frontend's port as its own localhost, and from an iOS Simulator, which
 * shares this machine's network.
 */
export function startUrl(frontendUrl: string | null | undefined): string | undefined {
  if (!frontendUrl) return undefined;
  try {
    const url = new URL(frontendUrl);
    if (url.hostname === "0.0.0.0") url.hostname = "127.0.0.1";
    if (url.hostname === "[::]") url.hostname = "[::1]";
    return url.href;
  } catch {
    return undefined;
  }
}

export interface ScreenSocket {
  send: (command: DeviceCommand) => void;
  close: () => void;
}

/**
 * The live screen: frames as they are painted, and input going the other
 * way. Reconnects while it is open.
 */
export function openScreen(
  onMessage: (message: StreamMessage) => void,
  onError: (message: string) => void,
): ScreenSocket {
  let socket: WebSocket | undefined;
  let closed = false;
  let retry: ReturnType<typeof setTimeout> | undefined;
  const connect = () => {
    if (closed) return;
    const url = new URL("/api/device/stream", window.location.href);
    url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
    const ws = new WebSocket(url);
    ws.binaryType = "arraybuffer";
    socket = ws;
    ws.onmessage = (ev: MessageEvent<ArrayBuffer | string>) => {
      if (typeof ev.data === "string") {
        try {
          const { error } = JSON.parse(ev.data) as { error?: unknown };
          if (typeof error === "string") onError(error);
        } catch {
          // Not for us.
        }
        return;
      }
      const message = parseStreamMessage(ev.data);
      if (message) onMessage(message);
    };
    ws.onclose = () => {
      if (socket === ws && !closed) retry = setTimeout(connect, 1000);
    };
  };
  connect();
  return {
    send: (command) => {
      if (socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify(command));
    },
    close: () => {
      closed = true;
      clearTimeout(retry);
      socket?.close();
    },
  };
}
