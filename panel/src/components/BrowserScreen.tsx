import {
  createEffect,
  createMemo,
  createSignal,
  For,
  on,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import type { DeviceStatus } from "../bindings/DeviceStatus";
import type { ScreenshotInfo } from "../bindings/ScreenshotInfo";
import { api } from "../lib/api";
import { fitScale, presetInfo, type Preset, type Size } from "../lib/device";
import { formatClock } from "../lib/events";
import {
  browserAddress,
  frameUrl,
  keyText,
  modifiersOf,
  openScreen,
  sameViewport,
  screenshotUrl,
  startUrl,
  toPage,
  viewportFor,
  type ScreenSocket,
} from "../lib/screen";

/** A moment to show, from a picked request; `key` changes on every pick. */
export interface Seek {
  atMs: number;
  key: number;
}

export interface Mark {
  atMs: number;
  label: string;
}

const BUTTONS = ["left", "middle", "right"] as const;

/**
 * The app in Vulna's own headless Chromium: the live screen, which takes
 * pointer and keyboard input, and the recording behind it, which a picked
 * request seeks to.
 */
export function BrowserScreen(props: {
  device: DeviceStatus;
  online: boolean;
  frontendUrl: string | null;
  preset: Preset;
  rotated: boolean;
  seek: Seek | null;
  marks: readonly Mark[];
  screenshots: readonly ScreenshotInfo[];
  onShot: (shot: ScreenshotInfo) => void;
}) {
  let body!: HTMLDivElement;
  let canvas!: HTMLCanvasElement;
  const [box, setBox] = createSignal<Size>({ width: 0, height: 0 });
  onMount(() => {
    const observer = new ResizeObserver(([entry]) => {
      if (entry) setBox({ width: entry.contentRect.width, height: entry.contentRect.height });
    });
    observer.observe(body);
    onCleanup(() => {
      observer.disconnect();
    });
  });

  const running = () => props.device.browser === "running";
  const viewport = () => viewportFor(props.preset, props.rotated, box());
  const [error, setError] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [address, setAddress] = createSignal("");
  const [editing, setEditing] = createSignal(false);
  createEffect(() => {
    if (!editing()) setAddress(props.device.url ?? "");
  });

  /** The size the last drawn frame came in, in device pixels. */
  const [drawn, setDrawn] = createSignal<Size | null>(null);
  let drawing = 0;
  const draw = async (jpeg: Blob) => {
    const ticket = ++drawing;
    try {
      const bitmap = await createImageBitmap(jpeg);
      if (ticket !== drawing) {
        bitmap.close();
        return;
      }
      if (canvas.width !== bitmap.width || canvas.height !== bitmap.height) {
        canvas.width = bitmap.width;
        canvas.height = bitmap.height;
      }
      canvas.getContext("2d")?.drawImage(bitmap, 0, 0);
      setDrawn({ width: bitmap.width, height: bitmap.height });
      bitmap.close();
    } catch {
      // A frame that doesn't decode is skipped; the next one replaces it.
    }
  };

  /** Where the recording is shown instead of the live screen. */
  const [replayAt, setReplayAt] = createSignal<number | null>(null);
  /** The time of the frame on screen while replaying. */
  const [shownAt, setShownAt] = createSignal<number | null>(null);
  const [liveAt, setLiveAt] = createSignal<number | null>(null);
  /** The first live frame seen, until Vulna reports where its recording starts. */
  const [firstLive, setFirstLive] = createSignal<number | null>(null);
  let fetching = 0;
  const showFrame = async (atMs: number, pick: "at" | "prev" | "next") => {
    const ticket = ++fetching;
    try {
      const res = await fetch(frameUrl(atMs, pick));
      if (ticket !== fetching) return;
      if (!res.ok) {
        if (pick === "at") setShownAt(null);
        return;
      }
      const at = Number(res.headers.get("x-vulna-frame-at") ?? atMs);
      const jpeg = await res.blob();
      if (ticket !== fetching) return;
      setShownAt(at);
      if (pick !== "at") setReplayAt(at);
      await draw(jpeg);
    } catch {
      // Vulna is away; the screen keeps what it had.
    }
  };
  createEffect(
    on(replayAt, (at) => {
      if (at !== null) void showFrame(at, "at");
    }),
  );
  const span = createMemo(() => {
    const from = props.device.recording.from_ms ?? firstLive();
    const to = Math.max(props.device.recording.to_ms ?? 0, liveAt() ?? 0);
    return from === null || to < from ? null : { from, to };
  });
  // Without a browser, the screen shows the end of the recording.
  createEffect(() => {
    const s = span();
    if (!running() && s && replayAt() === null) setReplayAt(s.to);
  });
  createEffect(
    on(
      () => props.seek,
      (seek) => {
        if (seek) setReplayAt(seek.atMs);
      },
    ),
  );

  let socket: ScreenSocket | undefined;
  createEffect(() => {
    if (!running() || !props.online) return;
    const live = openScreen(
      (frame) => {
        setLiveAt(frame.atMs);
        if (firstLive() === null) setFirstLive(frame.atMs);
        if (replayAt() === null) void draw(frame.jpeg);
      },
      (message) => setError(message),
    );
    socket = live;
    onCleanup(() => {
      live.close();
      if (socket === live) socket = undefined;
    });
  });

  // The browser follows the size picked above the screen.
  let resize: ReturnType<typeof setTimeout> | undefined;
  createEffect(() => {
    const wanted = viewport();
    if (!running() || sameViewport(props.device.viewport, wanted)) return;
    clearTimeout(resize);
    resize = setTimeout(() => {
      void api.deviceCommand({ type: "viewport", viewport: wanted }).then((r) => {
        setError(r.ok ? null : r.message);
      });
    }, 250);
  });
  onCleanup(() => {
    clearTimeout(resize);
  });

  const start = async () => {
    setBusy(true);
    const url = startUrl(props.frontendUrl);
    const r = await api.startBrowser({ viewport: viewport(), ...(url ? { url } : {}) });
    setBusy(false);
    setError(r.ok ? null : r.message);
  };
  const stop = async () => {
    setBusy(true);
    const r = await api.stopBrowser();
    setBusy(false);
    setError(r.ok ? null : r.message);
  };
  const command = (cmd: Parameters<typeof api.deviceCommand>[0]) => {
    void api.deviceCommand(cmd).then((r) => {
      setError(r.ok ? null : r.message);
    });
  };

  const live = () => replayAt() === null;
  const point = (ev: { clientX: number; clientY: number }) =>
    toPage({ x: ev.clientX, y: ev.clientY }, canvas.getBoundingClientRect(), viewport());
  let pendingMove: PointerEvent | null = null;
  const flushMove = () => {
    const ev = pendingMove;
    pendingMove = null;
    if (!ev) return;
    socket?.send({
      type: "mouse",
      action: "move",
      ...point(ev),
      button: ev.buttons & 1 ? "left" : "none",
      modifiers: modifiersOf(ev),
    });
  };
  const onPointer = (ev: PointerEvent, action: "down" | "up") => {
    if (!live() || !running()) return;
    if (action === "down") {
      canvas.focus();
      canvas.setPointerCapture(ev.pointerId);
    }
    flushMove();
    socket?.send({
      type: "mouse",
      action,
      ...point(ev),
      button: BUTTONS[ev.button] ?? "left",
      click_count: Math.max(1, ev.detail),
      modifiers: modifiersOf(ev),
    });
    ev.preventDefault();
  };
  const onKey = (ev: KeyboardEvent, action: "down" | "up") => {
    // Tab moves on through the panel, so the keyboard never gets stuck here.
    if (ev.key === "Tab" || !live() || !running()) return;
    ev.preventDefault();
    const text = action === "down" ? keyText(ev) : null;
    socket?.send({
      type: "key",
      action,
      key: ev.key,
      code: ev.code,
      // CDP still wants the legacy key code for keys that type nothing.
      // eslint-disable-next-line @typescript-eslint/no-deprecated
      key_code: ev.keyCode,
      modifiers: modifiersOf(ev),
      ...(text ? { text } : {}),
    });
  };

  const marksInSpan = () => {
    const s = span();
    if (!s || s.to === s.from) return [];
    return props.marks
      .filter((m) => m.atMs >= s.from && m.atMs <= s.to)
      .map((m) => ({ ...m, pct: ((m.atMs - s.from) / (s.to - s.from)) * 100 }));
  };
  const [gallery, setGallery] = createSignal(false);

  /** The screen in CSS pixels, fitted into the stage inside the bezel. */
  const fitted = createMemo(() => {
    const b = presetInfo(props.preset).bezel;
    const v = viewport();
    const frame = drawn();
    // An older frame may have another shape than the current size.
    const natural =
      frame && frame.width > 0
        ? { width: v.width, height: (v.width * frame.height) / frame.width }
        : { width: v.width, height: v.height };
    const scale = fitScale(natural, { width: box().width - b * 2, height: box().height - b * 2 });
    return { width: natural.width * scale, height: natural.height * scale, bezel: b, scale };
  });

  return (
    <>
      <form
        class="dv-nav"
        onSubmit={(ev) => {
          ev.preventDefault();
          const url = browserAddress(
            address(),
            props.device.url ?? startUrl(props.frontendUrl) ?? null,
          );
          if (url) command({ type: "navigate", url });
          else setError("Type a full address, such as http://localhost:5173/.");
        }}
      >
        <button
          type="button"
          class="btn ghost"
          disabled={!running()}
          onClick={() => {
            command({ type: "back" });
          }}
        >
          Back
        </button>
        <button
          type="button"
          class="btn ghost"
          disabled={!running()}
          onClick={() => {
            command({ type: "reload" });
          }}
        >
          Reload
        </button>
        <label class="sr-only" for="dv-browser-address">
          Address in Vulna's browser
        </label>
        <input
          id="dv-browser-address"
          class="dv-address mono"
          value={address()}
          disabled={!running()}
          spellcheck={false}
          autocomplete="off"
          autocapitalize="off"
          enterkeyhint="go"
          onFocus={() => setEditing(true)}
          onBlur={() => setEditing(false)}
          onInput={(ev) => setAddress(ev.currentTarget.value)}
        />
        <Show
          when={running() || props.device.browser === "starting"}
          fallback={
            <button
              type="button"
              class="btn"
              disabled={busy() || !props.online || !props.device.chromium}
              onClick={() => void start()}
            >
              Start Chromium
            </button>
          }
        >
          <button
            type="button"
            class="btn ghost"
            disabled={busy() || !props.online}
            onClick={() => void stop()}
          >
            Stop
          </button>
        </Show>
      </form>
      <Show when={error() ?? (props.device.browser === "failed" ? props.device.error : null)}>
        {(message) => (
          <p class="field-error" role="alert">
            {message()}
          </p>
        )}
      </Show>
      <div class="dv-body" ref={body}>
        <Show
          when={!gallery()}
          fallback={
            <Gallery
              shots={props.screenshots}
              onPick={(shot) => {
                setGallery(false);
                props.onShot(shot);
              }}
            />
          }
        >
          <Show
            when={running() || span()}
            fallback={
              <div class="dv-empty">
                <div class="glyph" aria-hidden="true" />
                <Show
                  when={props.device.chromium}
                  fallback={
                    <>
                      <p>No Chromium found.</p>
                      <p>
                        Install one with <code>npx playwright install chromium</code>, or start
                        Vulna with <code>--chromium</code> and the path to one.
                      </p>
                    </>
                  }
                >
                  <p>Vulna can run your app in a Chromium of its own.</p>
                  <p>
                    It records the screen as you use the app, so picking a request shows what the
                    app looked like right after it. The browser gets a fresh profile each time.
                  </p>
                </Show>
              </div>
            }
          >
            <div
              class="dv-device"
              classList={{ [`dv-${props.preset}`]: true }}
              style={{
                width: `${String(fitted().width + fitted().bezel * 2)}px`,
                height: `${String(fitted().height + fitted().bezel * 2)}px`,
                "border-width": `${String(fitted().bezel)}px`,
              }}
            >
              <canvas
                ref={canvas}
                class="dv-canvas"
                tabIndex={running() && live() ? 0 : -1}
                role="img"
                aria-label={
                  live()
                    ? "Your app's screen. Pointer and keys go to the app; Tab moves on."
                    : `Your app's screen at ${formatClock(shownAt() ?? replayAt() ?? 0)}`
                }
                style={{
                  width: `${String(fitted().width)}px`,
                  height: `${String(fitted().height)}px`,
                }}
                onPointerDown={(ev) => {
                  onPointer(ev, "down");
                }}
                onPointerUp={(ev) => {
                  onPointer(ev, "up");
                }}
                onPointerMove={(ev) => {
                  if (!live() || !running()) return;
                  const first = pendingMove === null;
                  pendingMove = ev;
                  if (first) requestAnimationFrame(flushMove);
                }}
                onWheel={(ev) => {
                  if (!live() || !running()) return;
                  ev.preventDefault();
                  socket?.send({
                    type: "mouse",
                    action: "wheel",
                    ...point(ev),
                    delta_x: ev.deltaX,
                    delta_y: ev.deltaY,
                    modifiers: modifiersOf(ev),
                  });
                }}
                onKeyDown={(ev) => {
                  onKey(ev, "down");
                }}
                onKeyUp={(ev) => {
                  onKey(ev, "up");
                }}
                onContextMenu={(ev) => {
                  ev.preventDefault();
                }}
              />
            </div>
          </Show>
        </Show>
      </div>
      <Show when={span()}>
        {(s) => (
          <div class="dv-time" role="group" aria-label="Recording">
            <button
              type="button"
              class="chip"
              aria-pressed={live()}
              disabled={!running()}
              onClick={() => {
                setReplayAt(null);
                setShownAt(null);
              }}
            >
              {running() ? "Live" : "Stopped"}
            </button>
            <button
              type="button"
              class="chip"
              aria-label="Previous frame"
              onClick={() => void showFrame(shownAt() ?? replayAt() ?? s().to, "prev")}
            >
              ‹
            </button>
            <div class="dv-scrub">
              <input
                type="range"
                class="dv-range"
                aria-label="Moment in the recording"
                aria-valuetext={formatClock(replayAt() ?? s().to)}
                min={s().from}
                max={s().to}
                step={1}
                value={replayAt() ?? s().to}
                onInput={(ev) => setReplayAt(Number(ev.currentTarget.value))}
              />
              <div class="dv-marks" aria-hidden="true">
                <For each={marksInSpan()}>
                  {(m) => <i style={{ left: `${String(m.pct)}%` }} title={m.label} />}
                </For>
              </div>
            </div>
            <button
              type="button"
              class="chip"
              aria-label="Next frame"
              onClick={() => void showFrame(shownAt() ?? replayAt() ?? s().from, "next")}
            >
              ›
            </button>
            <span class="dv-clock mono" classList={{ replay: !live() }} aria-live="polite">
              {live() ? "live" : `replay ${formatClock(shownAt() ?? replayAt() ?? s().to)}`}
            </span>
          </div>
        )}
      </Show>
      <div class="dv-shots">
        <button
          type="button"
          class="sw"
          role="switch"
          aria-checked={props.device.screenshots.enabled}
          aria-labelledby="dv-shots-label"
          disabled={!props.online}
          onClick={() => {
            void api.setScreenshots(!props.device.screenshots.enabled).then((r) => {
              setError(r.ok ? null : r.message);
            });
          }}
        />
        <span id="dv-shots-label">Screenshot when a module fires</span>
        <button
          type="button"
          class="chip"
          aria-pressed={gallery()}
          onClick={() => setGallery((g) => !g)}
        >
          Screenshots ({props.screenshots.length})
        </button>
      </div>
    </>
  );
}

function Gallery(props: {
  shots: readonly ScreenshotInfo[];
  onPick: (shot: ScreenshotInfo) => void;
}) {
  const newestFirst = () => [...props.shots].reverse();
  return (
    <div class="dv-gallery">
      <h2 class="lbl">What the app showed when a module fired</h2>
      <Show
        when={props.shots.length > 0}
        fallback={
          <p class="dv-gallery-empty">
            No screenshots yet. Turn them on below, arm Vulna and use the app; each break keeps the
            screen from a moment after it.
          </p>
        }
      >
        <ul>
          <For each={newestFirst()}>
            {(shot) => (
              <li>
                <button
                  type="button"
                  class="dv-shot"
                  onClick={() => {
                    props.onPick(shot);
                  }}
                >
                  <img
                    src={screenshotUrl(shot.id)}
                    alt={`The app after ${shot.method} ${shot.path}`}
                    loading="lazy"
                  />
                  <span class="dv-shot-meta mono">
                    <span>
                      <For each={shot.tags}>{(tag) => <span class="tag">{tag}</span>}</For>
                    </span>
                    <span class="dv-shot-path">
                      {shot.method} {shot.path}
                    </span>
                    <span class="dv-shot-at">{formatClock(shot.request_ms).slice(0, 8)}</span>
                  </span>
                </button>
              </li>
            )}
          </For>
        </ul>
      </Show>
    </div>
  );
}
