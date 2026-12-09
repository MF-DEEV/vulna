import { batch, createSignal, type Accessor } from "solid-js";
import type { RequestEvent } from "../bindings/RequestEvent";
import type { RuleConfig } from "../bindings/RuleConfig";
import type { ScenarioConfig } from "../bindings/ScenarioConfig";
import type { ScreenshotInfo } from "../bindings/ScreenshotInfo";
import type { ServerMessage } from "../bindings/ServerMessage";
import type { Status } from "../bindings/Status";
import { EventBuffer, type Gap } from "./buffer";
import type { Sample } from "./metrics";

/** Events kept in the browser; matches the server's ring buffer. */
export const MAX_EVENTS = 5000;
/** New events are handed to the UI at most this often. */
const FLUSH_MS = 100;

export type Connection = "connecting" | "open" | "closed";

/**
 * Where the history the last `hello` brought ends: events up to `upTo` on run
 * `run` happened before the panel was watching, later ones are live.
 */
export interface History {
  run: number | null;
  upTo: number;
}

export interface Live {
  status: Accessor<Status | null>;
  rules: Accessor<RuleConfig[]>;
  scenarios: Accessor<ScenarioConfig[]>;
  /** `performance.now()` when `status().playback` last arrived. */
  playbackAt: Accessor<number>;
  connection: Accessor<Connection>;
  /** All buffered events in arrival order. Tracks updates. */
  events: Accessor<readonly RequestEvent[]>;
  /** Readout samples for the last minute. Tracks updates. */
  samples: Accessor<readonly Sample[]>;
  /** Screenshots taken when modules fired, oldest first. */
  screenshots: Accessor<readonly ScreenshotInfo[]>;
  /** The newest event each `hello` brought, to tell history from live traffic. */
  history: Accessor<History>;
  dispose: () => void;
}

export function createLive(base: URL = new URL(window.location.href)): Live {
  const [status, setStatus] = createSignal<Status | null>(null);
  const [rules, setRules] = createSignal<RuleConfig[]>([]);
  const [scenarios, setScenarios] = createSignal<ScenarioConfig[]>([]);
  const [playbackAt, setPlaybackAt] = createSignal(0);
  const [connection, setConnection] = createSignal<Connection>("connecting");
  const [version, setVersion] = createSignal(0);
  const [screenshots, setScreenshots] = createSignal<readonly ScreenshotInfo[]>([]);
  const [history, setHistory] = createSignal<History>({ run: null, upTo: 0 });
  /** The screenshots Vulna holds; it keeps 300 at most. */
  const loadScreenshots = async () => {
    try {
      const res = await fetch(new URL("/api/device/screenshots", base));
      if (!res.ok) return;
      const listed = (await res.json()) as ScreenshotInfo[];
      // Vulna's list is the truth. Only one taken in this run while the list
      // was on its way, newer than any listed, is added from the feed.
      setScreenshots((now) => {
        const run = status()?.run_id;
        const newest = listed.reduce((max, s) => Math.max(max, s.id), 0);
        const later = now.filter((s) => s.run_id === run && s.id > newest);
        return [...listed, ...later];
      });
    } catch {
      // The feed still brings new ones.
    }
  };

  const buffer = new EventBuffer(MAX_EVENTS);
  let flushTimer: ReturnType<typeof setTimeout> | undefined;
  let socket: WebSocket | undefined;
  let retry: ReturnType<typeof setTimeout> | undefined;
  let backoff = 500;
  let disposed = false;

  const scheduleFlush = () => {
    flushTimer ??= setTimeout(() => {
      flushTimer = undefined;
      setVersion((v) => v + 1);
    }, FLUSH_MS);
  };

  /** After a reconnect, fetch what happened while the socket was down. */
  const backfill = async (gap: Gap) => {
    try {
      const url = new URL(
        `/api/events?after=${String(gap.after)}&limit=${String(MAX_EVENTS)}`,
        base,
      );
      const res = await fetch(url);
      if (!res.ok) return;
      buffer.fill(gap, (await res.json()) as RequestEvent[]);
      scheduleFlush();
    } catch {
      // The live stream still works; the gap just stays.
    }
  };

  const onMessage = (message: ServerMessage) => {
    switch (message.type) {
      case "hello": {
        batch(() => {
          setStatus(message.status);
          setRules(message.rules);
          setScenarios(message.scenarios);
          setPlaybackAt(performance.now());
        });
        void loadScreenshots();
        const run = message.status.run_id;
        const newest = message.events.at(-1)?.seq ?? 0;
        // A reconnect to the same run keeps what was history already.
        setHistory((h) => ({ run, upTo: Math.max(newest, h.run === run ? h.upTo : 0) }));
        const gap = buffer.hello(run, message.events);
        scheduleFlush();
        if (gap) void backfill(gap);
        break;
      }
      case "event":
        buffer.push([message.event]);
        scheduleFlush();
        break;
      case "body":
        buffer.body(message.seq, message.body, message.applied);
        scheduleFlush();
        break;
      case "rules":
        setRules(message.rules);
        break;
      case "armed":
        setStatus((s) => (s ? { ...s, armed: message.armed } : s));
        break;
      case "capture":
        setStatus((s) => (s ? { ...s, capture: message.capture } : s));
        break;
      case "playback":
        batch(() => {
          setStatus((s) => (s ? { ...s, playback: message.playback } : s));
          setPlaybackAt(performance.now());
        });
        break;
      case "scenarios":
        setScenarios(message.scenarios);
        break;
      case "device": {
        setStatus((s) => (s ? { ...s, device: message.device } : s));
        // Vulna drops its oldest screenshots by size as well as by count, and
        // keeps the newest `count`: the rest are gone there too.
        const kept = message.device.screenshots.count;
        setScreenshots((all) => (all.length > kept ? all.slice(all.length - kept) : all));
        break;
      }
      case "screenshot":
        setScreenshots((all) => [...all, message.screenshot].slice(-300));
        break;
      case "lagged":
        // A fresh `hello` follows.
        break;
    }
  };

  const connect = () => {
    if (disposed) return;
    setConnection("connecting");
    const url = new URL("/api/ws", base);
    url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
    const ws = new WebSocket(url);
    socket = ws;
    ws.onopen = () => {
      backoff = 500;
      setConnection("open");
    };
    ws.onmessage = (ev: MessageEvent<string>) => {
      try {
        onMessage(JSON.parse(ev.data) as ServerMessage);
      } catch {
        // Ignore a malformed frame rather than dropping the connection.
      }
    };
    ws.onclose = () => {
      if (socket !== ws) return;
      setConnection("closed");
      if (disposed) return;
      retry = setTimeout(connect, backoff);
      backoff = Math.min(backoff * 2, 5000);
    };
  };

  connect();

  return {
    status,
    rules,
    scenarios,
    playbackAt,
    connection,
    events: () => {
      version();
      return buffer.all;
    },
    samples: () => {
      version();
      return buffer.samples;
    },
    screenshots,
    history,
    dispose: () => {
      disposed = true;
      clearTimeout(retry);
      clearTimeout(flushTimer);
      socket?.close();
    },
  };
}
