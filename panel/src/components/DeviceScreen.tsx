import {
  createEffect,
  createMemo,
  createSignal,
  For,
  on,
  onCleanup,
  onMount,
  Show,
  untrack,
} from "solid-js";
import {
  IconActivity,
  IconAlertTriangle,
  IconArrowLeft,
  IconChevronLeft,
  IconChevronRight,
  IconHistory,
  IconLoader,
  IconPhoto,
  IconPlayerPlay,
  IconPlayerStop,
  IconPlugConnectedX,
  IconRefresh,
} from "@tabler/icons-solidjs";
import type { DeviceSource } from "../bindings/DeviceSource";
import type { DeviceStatus } from "../bindings/DeviceStatus";
import type { Viewport } from "../bindings/Viewport";
import type { ScreenshotInfo } from "../bindings/ScreenshotInfo";
import { api } from "../lib/api";
import { cornerRadius, fitScale, presetInfo, type Preset, type Size } from "../lib/device";
import { formatClock } from "../lib/events";
import { onRequest, START_DEVICE } from "../lib/focus";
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
import { canDecodeVideo, LiveDecoder, loadFrame } from "../lib/video";
import { FrameImage } from "./FrameImage";
import { StatusChip } from "./ui/StatusChip";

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

const NO_DECODER =
  "This browser can't decode the device's screen. It needs WebCodecs, which recent Chrome, Edge, Safari and Firefox have on a secure page: open the panel on localhost rather than on a network address.";

const NAMES: Record<DeviceSource, string> = {
  chromium: "Chromium",
  android: "the Android device",
  ios: "the iOS Simulator",
};

/** A device the picker offers. */
interface Pickable {
  id: string;
  label: string;
  usable: boolean;
}

/**
 * The app on a device: Vulna's own headless Chromium, an Android phone or
 * emulator, or an iOS Simulator. The live screen takes pointer and keyboard
 * input (except on an iOS Simulator, which is view-only), and the recording
 * behind it is what a picked request seeks to.
 */
export function DeviceScreen(props: {
  /** Which device this screen drives. */
  source: DeviceSource;
  device: DeviceStatus;
  online: boolean;
  frontendUrl: string | null;
  preset: Preset;
  rotated: boolean;
  /** Changes on every size pick, the same size picked again included. */
  picks: number;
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

  /** The device status is this source's: the one running, or the last one. */
  const mine = () => props.device.source === null || props.device.source === props.source;
  /** The recording is this source's. */
  const recordedHere = () => props.device.recorded === props.source;
  /** Why the live screen can't be decoded, until a frame decodes again. */
  const [decodeError, setDecodeError] = createSignal<string | null>(null);
  // A memo: every status update brings a new `device`, and effects that only
  // care whether the device runs (the live socket) must not rerun for it.
  const running = createMemo(() => mine() && props.device.browser === "running");
  const busyElsewhere = () =>
    !mine() && (props.device.browser === "running" || props.device.browser === "starting");
  const android = () => props.source === "android";
  const ios = () => props.source === "ios";
  /** A phone keeps its own screen size. */
  const phone = () => android() || ios();
  /** Pointer and keys reach the app: not on an iOS Simulator, which is view-only. */
  const interactive = () => running() && live() && !ios();
  /** What starting this source needs was found. */
  const ready = () =>
    android()
      ? !!props.device.android.adb && !!props.device.android.scrcpy_server
      : ios()
        ? props.device.ios.available
        : !!props.device.chromium;
  const viewport = () => viewportFor(props.preset, props.rotated, box());
  const [error, setError] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);
  /** This panel's own error, unless the device already says the same. */
  const ownError = () => {
    const mine = error();
    const device = props.device.error;
    return mine && device && mine.includes(device) ? null : mine;
  };
  const [address, setAddress] = createSignal("");
  const [editing, setEditing] = createSignal(false);
  createEffect(() => {
    if (!editing()) setAddress(props.device.url ?? "");
  });

  /** The size the last drawn frame came in, in device pixels. */
  const [drawn, setDrawn] = createSignal<Size | null>(null);
  let drawing = 0;
  const paint = (image: CanvasImageSource, width: number, height: number) => {
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width;
      canvas.height = height;
    }
    canvas.getContext("2d")?.drawImage(image, 0, 0, width, height);
    setDrawn({ width, height });
  };
  /** Draws a bitmap, unless a newer one was asked for meanwhile. */
  const draw = async (image: Blob | Promise<ImageBitmap>) => {
    const ticket = ++drawing;
    try {
      const bitmap = await (image instanceof Blob ? createImageBitmap(image) : image);
      if (ticket === drawing) paint(bitmap, bitmap.width, bitmap.height);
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
  /** The replayed moment has no frame. */
  const [missing, setMissing] = createSignal(false);
  /** The newest live frame, drawn again when the screen goes back to live. */
  let lastLive: Blob | null = null;
  let lastVideo: VideoFrame | null = null;
  onCleanup(() => lastVideo?.close());
  /**
   * Back to the live screen. Chromium sends a frame only when the page
   * repaints, so the newest one is drawn now; a frame still being fetched for
   * the replay is dropped.
   */
  const goLive = () => {
    fetching++;
    setMissing(false);
    setReplayAt(null);
    setShownAt(null);
    drawing++;
    // This screen shows JPEG frames and Android's video in turn; each keeps its own.
    if (android()) {
      if (lastVideo) paint(lastVideo, lastVideo.displayWidth, lastVideo.displayHeight);
    } else if (lastLive) void draw(lastLive);
  };
  const showFrame = async (atMs: number, pick: "at" | "prev" | "next") => {
    const ticket = ++fetching;
    try {
      const res = await fetch(frameUrl(atMs, pick));
      if (ticket !== fetching) return;
      if (!res.ok) {
        if (pick === "at") {
          // Nothing was recorded there (before the first frame, or let go to
          // stay within the budget): say so instead of an unrelated frame.
          setShownAt(null);
          setMissing(true);
          canvas.getContext("2d")?.clearRect(0, 0, canvas.width, canvas.height);
        }
        return;
      }
      setMissing(false);
      const at = Number(res.headers.get("x-vulna-frame-at") ?? atMs);
      const frame = loadFrame(res);
      if (ticket !== fetching) return;
      setShownAt(at);
      if (pick !== "at") setReplayAt(at);
      await draw(frame);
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
    if (!recordedHere()) return null;
    const from = props.device.recording.from_ms ?? firstLive();
    const to = Math.max(props.device.recording.to_ms ?? 0, liveAt() ?? 0);
    return from === null || to < from ? null : { from, to };
  });
  // Without a browser, the screen shows the end of the recording.
  createEffect(() => {
    const s = span();
    if (!running() && s && replayAt() === null) setReplayAt(s.to);
  });
  // A browser that starts again shows its live screen, not the old recording.
  createEffect(
    on(running, (now, before) => {
      if (now && before === false) goLive();
    }),
  );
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
    // Each device's screen starts without the last one's decoding trouble.
    setDecodeError(null);
    if (!running() || !props.online) return;
    if (android() && !canDecodeVideo()) {
      setDecodeError(NO_DECODER);
      return;
    }
    const decoder = new LiveDecoder(
      (frame) => {
        setDecodeError(null);
        lastVideo?.close();
        lastVideo = frame;
        if (untrack(replayAt) === null) {
          drawing++;
          paint(frame, frame.displayWidth, frame.displayHeight);
        }
      },
      (message) => setDecodeError(`The screen could not be decoded: ${message}`),
    );
    const seen = (atMs: number) => {
      setLiveAt(atMs);
      if (firstLive() === null) setFirstLive(atMs);
    };
    const live = openScreen(
      (message) => {
        switch (message.kind) {
          case "jpeg":
            seen(message.atMs);
            lastLive = message.jpeg;
            if (untrack(replayAt) === null) void draw(message.jpeg);
            break;
          case "config":
            decoder.configure(message.config);
            break;
          case "packet":
            seen(message.packet.atMs);
            decoder.decode(message.packet);
            break;
        }
      },
      (message) => setError(message),
    );
    socket = live;
    onCleanup(() => {
      live.close();
      decoder.close();
      if (socket === live) socket = undefined;
    });
  });

  /**
   * The browser follows the size picked here, when it is picked: another
   * panel may pick another, and the last pick wins instead of the two
   * panels taking turns. Fill follows this stage while it is in view.
   */
  let resize: ReturnType<typeof setTimeout> | undefined;
  const resizeTo = (wanted: Viewport, force: boolean) => {
    clearTimeout(resize);
    // A phone keeps its own screen size.
    if (phone()) return;
    resize = setTimeout(() => {
      if (!running() || (!force && sameViewport(props.device.viewport, wanted))) return;
      void api.deviceCommand({ type: "viewport", viewport: wanted }).then((r) => {
        setError(r.ok ? null : r.message);
      });
    }, 200);
  };
  const visible = () => box().width > 0 && box().height > 0;
  // A pick is sent even when it is the size this panel showed already:
  // another panel may have changed the browser since.
  createEffect(
    on(
      () => props.picks,
      () => {
        if (visible()) resizeTo(viewport(), true);
        else clearTimeout(resize);
      },
      { defer: true },
    ),
  );
  // Fill follows the stage as it is resized, but not as it comes back into
  // view, which would undo a size picked elsewhere meanwhile.
  createEffect(
    on(box, (now, before) => {
      const shown = (b: Size | undefined) => !!b && b.width > 0 && b.height > 0;
      if (props.preset === "fill" && shown(now) && shown(before)) resizeTo(viewport(), false);
    }),
  );
  onCleanup(() => {
    clearTimeout(resize);
  });

  /** The devices adb or simctl lists, and the one picked. */
  const [devices, setDevices] = createSignal<Pickable[]>([]);
  const [picked, setPicked] = createSignal<string | null>(null);
  /** Answers to an older listing, or another source's, are dropped. */
  let listing = 0;
  const listDevices = async () => {
    const ticket = ++listing;
    const r = android()
      ? await api.androidDevices().then((r) =>
          r.ok
            ? {
                ok: true as const,
                value: r.value.map((d) => ({
                  id: d.serial,
                  label: `${d.model ?? d.serial} (${d.serial}${d.state === "device" ? "" : `, ${d.state}`})`,
                  usable: d.state === "device",
                })),
              }
            : r,
        )
      : await api.iosDevices().then((r) =>
          r.ok
            ? {
                ok: true as const,
                value: r.value.map((d) => ({
                  id: d.udid,
                  label: `${d.name}, ${d.runtime}${d.state === "Booted" ? "" : ` (${d.state.toLowerCase()})`}`,
                  usable: true,
                })),
              }
            : r,
        );
    if (ticket !== listing) return;
    if (!r.ok) {
      setError(r.message);
      return;
    }
    setDevices(r.value);
    const usable = r.value.filter((d) => d.usable);
    if (!usable.some((d) => d.id === picked())) setPicked(usable[0]?.id ?? null);
  };
  // Listed when the picker shows, not on every status update.
  const wantDevices = createMemo(
    () =>
      phone() &&
      props.online &&
      !running() &&
      (android() ? !!props.device.android.adb : props.device.ios.available),
  );
  createEffect(
    on([() => props.source, wantDevices], ([, want]) => {
      listing++;
      if (want) void listDevices();
    }),
  );
  // Each source lists its own devices; a pick survives a start and stop.
  createEffect(
    on(
      () => props.source,
      () => {
        setDevices([]);
        setPicked(null);
      },
    ),
  );

  const start = async () => {
    setBusy(true);
    const url = startUrl(props.frontendUrl);
    let r;
    const pick = picked();
    if (android()) {
      r = await api.startAndroid({ ...(pick ? { serial: pick } : {}), ...(url ? { url } : {}) });
    } else if (ios()) {
      r = await api.startIos({ ...(pick ? { udid: pick } : {}), ...(url ? { url } : {}) });
    } else {
      // A stage not laid out yet has no size to fill.
      const start = visible() ? viewport() : viewportFor("laptop", false, box());
      r = await api.startBrowser({ viewport: start, ...(url ? { url } : {}) });
    }
    setBusy(false);
    setError(r.ok ? null : r.message);
  };
  // The tour's "Show me", when the Start button is out of reach.
  onMount(() => {
    onCleanup(
      onRequest(START_DEVICE, () => {
        const blocked =
          busy() || !props.online || busyElsewhere() || !ready() || (phone() && !picked());
        if (!blocked && !(mine() && running())) void start();
      }),
    );
  });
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
  /** The chip on the screen: what it shows right now. */
  const stage = () => {
    const state = mine() ? props.device.browser : "stopped";
    if (state === "starting")
      return { tone: "idle" as const, label: "STARTING", icon: IconLoader, busy: true };
    if (state === "failed")
      return { tone: "fail" as const, label: "FAILED", icon: IconAlertTriangle, busy: false };
    if (gallery())
      return { tone: "idle" as const, label: "SCREENSHOTS", icon: IconPhoto, busy: false };
    if (running() && !props.online)
      return { tone: "idle" as const, label: "OFFLINE", icon: IconPlugConnectedX, busy: false };
    if (running())
      return live()
        ? { tone: "on" as const, label: "LIVE", icon: IconActivity, busy: false }
        : { tone: "pick" as const, label: "REPLAY", icon: IconHistory, busy: false };
    if (span()) return { tone: "pick" as const, label: "REPLAY", icon: IconHistory, busy: false };
    return { tone: "idle" as const, label: "STOPPED", icon: IconPlayerStop, busy: false };
  };
  // The size the browser has, which another panel may have picked.
  const point = (ev: { clientX: number; clientY: number }) =>
    toPage(
      { x: ev.clientX, y: ev.clientY },
      canvas.getBoundingClientRect(),
      props.device.viewport ?? viewport(),
    );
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
    if (!interactive()) return;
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
    // Tab moves on through the panel, so the keyboard never gets stuck here,
    // and ⌘K stays the panel's.
    const palette = (ev.metaKey || ev.ctrlKey) && ev.key.toLowerCase() === "k";
    if (ev.key === "Tab" || palette || !interactive()) return;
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
    const b = presetInfo(phone() ? "phone" : props.preset).bezel;
    const v = phone() ? (props.device.viewport ?? viewport()) : viewport();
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
          // An error page or a blank one gives no address to build on.
          const current = props.device.url ?? "";
          const base = /^https?:/i.test(current) ? current : (startUrl(props.frontendUrl) ?? null);
          const url = browserAddress(address(), base);
          if (url) command({ type: "navigate", url });
          else setError("Type a full address, such as http://localhost:5173/.");
        }}
      >
        <Show when={!ios()}>
          <button
            type="button"
            class="btn ghost"
            disabled={!running()}
            onClick={() => {
              command({ type: "back" });
            }}
          >
            <IconArrowLeft size={16} strokeWidth={1.5} aria-hidden="true" />
            <span class="btn-l">Back</span>
          </button>
        </Show>
        <button
          type="button"
          class="btn ghost"
          disabled={!running()}
          onClick={() => {
            command({ type: "reload" });
          }}
        >
          <IconRefresh size={16} strokeWidth={1.5} aria-hidden="true" />
          <span class="btn-l">Reload</span>
        </button>
        <label class="sr-only" for="dv-browser-address">
          {phone() ? "Address to open on the device" : "Address in Vulna's browser"}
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
          when={mine() && (running() || props.device.browser === "starting")}
          fallback={
            <button
              type="button"
              class="btn accent"
              data-tour="device-start"
              disabled={
                busy() || !props.online || busyElsewhere() || !ready() || (phone() && !picked())
              }
              onClick={() => void start()}
            >
              <IconPlayerPlay size={16} strokeWidth={1.5} aria-hidden="true" />
              <span class="btn-l">{phone() ? "Mirror" : "Start Chromium"}</span>
            </button>
          }
        >
          <button
            type="button"
            class="btn ghost"
            disabled={busy() || !props.online}
            onClick={() => void stop()}
          >
            <IconPlayerStop size={16} strokeWidth={1.5} aria-hidden="true" />
            <span class="btn-l">Stop</span>
          </button>
        </Show>
      </form>
      <Show when={wantDevices()}>
        <div class="dv-devices">
          <label for="dv-device-pick">Device</label>
          <select
            id="dv-device-pick"
            class="mono"
            value={picked() ?? ""}
            onChange={(ev) => setPicked(ev.currentTarget.value || null)}
          >
            <For each={devices()}>
              {(d) => (
                <option value={d.id} disabled={!d.usable}>
                  {d.label}
                </option>
              )}
            </For>
            <Show when={devices().length === 0}>
              <option value="">{android() ? "No device connected" : "No simulator found"}</option>
            </Show>
          </select>
          <button type="button" class="btn ghost" onClick={() => void listDevices()}>
            <IconRefresh size={16} strokeWidth={1.5} aria-hidden="true" />
            Refresh devices
          </button>
        </div>
      </Show>
      <Show when={busyElsewhere() && props.device.source}>
        {(other) => (
          <p class="dv-note" role="status">
            {NAMES[other()]} shows the app now. Stop it to use {NAMES[props.source]}.{" "}
            <button type="button" class="btn ghost" onClick={() => void stop()}>
              Stop {NAMES[other()]}
            </button>
          </p>
        )}
      </Show>
      <Show when={mine() && props.device.error}>
        {(message) => (
          <p class="field-error dv-error" role="alert">
            {message()}
          </p>
        )}
      </Show>
      <Show when={ios() && running()}>
        <p class="dv-note" role="status">
          View-only: Vulna can't send taps or keys to a simulator. Use the app in Simulator, and
          this screen follows it.
        </p>
      </Show>
      <Show when={android() && decodeError()}>
        {(message) => (
          <p class="field-error dv-error" role="alert">
            {message()}
          </p>
        )}
      </Show>
      <Show when={ownError()}>
        {(message) => (
          <p class="field-error dv-error" role="alert">
            {message()}
          </p>
        )}
      </Show>
      <div class="dv-body" ref={body}>
        <StatusChip
          class="dv-chip"
          tone={stage().tone}
          label={stage().label}
          icon={stage().icon}
          busy={stage().busy}
        />
        <Show
          when={!gallery()}
          fallback={
            <Gallery
              shots={props.screenshots}
              onPick={(shot) => {
                setGallery(false);
                props.onShot(shot);
                // The picked card is gone; the scrubber holds the moment now.
                requestAnimationFrame(() => {
                  body.parentElement?.querySelector<HTMLElement>(".dv-range")?.focus();
                });
              }}
            />
          }
        >
          <Show
            when={running() || span()}
            fallback={
              <div class="dv-empty">
                <div class="glyph" aria-hidden="true" />
                <Show when={android()}>
                  <AndroidIntro ready={ready()} />
                </Show>
                <Show when={ios()}>
                  <IosIntro ready={ready()} />
                </Show>
                <Show when={!phone()}>
                  <ChromiumIntro chromium={props.device.chromium} />
                </Show>
              </div>
            }
          >
            <div
              class="dv-device"
              classList={{ [`dv-${phone() ? "phone" : props.preset}`]: true }}
              style={{
                width: `${String(fitted().width + fitted().bezel * 2)}px`,
                height: `${String(fitted().height + fitted().bezel * 2)}px`,
                "border-width": `${String(fitted().bezel)}px`,
                "border-radius": `${String(cornerRadius(phone() ? "phone" : props.preset, fitted().scale))}px`,
              }}
            >
              <Show when={missing() && !live()}>
                <p class="dv-missing">Nothing was recorded at this moment.</p>
              </Show>
              <canvas
                ref={canvas}
                class="dv-canvas"
                tabIndex={interactive() ? 0 : -1}
                role={interactive() ? "application" : "img"}
                aria-roledescription={interactive() ? "app screen" : undefined}
                aria-label={
                  !live()
                    ? `Your app's screen at ${formatClock(shownAt() ?? replayAt() ?? 0)}`
                    : interactive()
                      ? `Your app's screen on ${NAMES[props.source]}. Pointer and keys go to the app; Tab moves on.`
                      : `Your app's screen on ${NAMES[props.source]}`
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
                onPointerCancel={(ev) => {
                  onPointer(ev, "up");
                }}
                onPointerMove={(ev) => {
                  if (!interactive()) return;
                  const first = pendingMove === null;
                  pendingMove = ev;
                  if (first) requestAnimationFrame(flushMove);
                }}
                onWheel={(ev) => {
                  if (!interactive()) return;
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
              onClick={goLive}
            >
              {running() ? "Live" : "Stopped"}
            </button>
            <button
              type="button"
              class="chip"
              aria-label="Previous frame"
              onClick={() => void showFrame(shownAt() ?? replayAt() ?? s().to, "prev")}
            >
              <IconChevronLeft size={16} strokeWidth={1.6} aria-hidden="true" />
            </button>
            <div class="dv-scrub">
              <input
                type="range"
                class="dv-range"
                aria-label="Moment in the recording"
                aria-valuetext={formatClock(replayAt() ?? s().to)}
                min={0}
                max={s().to - s().from}
                step={100}
                value={(replayAt() ?? s().to) - s().from}
                onInput={(ev) => setReplayAt(s().from + Number(ev.currentTarget.value))}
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
              <IconChevronRight size={16} strokeWidth={1.6} aria-hidden="true" />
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

function ChromiumIntro(props: { chromium: string | null }) {
  return (
    <Show
      when={props.chromium}
      fallback={
        <>
          <p>No Chromium found.</p>
          <p>
            Install one with <code>npx playwright install chromium</code>, or start Vulna with{" "}
            <code>--chromium</code> and the path to one.
          </p>
        </>
      }
    >
      <p>Vulna can run your app in a Chromium of its own.</p>
      <p>
        It records the screen as you use the app, so picking a request shows what the app looked
        like right after it. The browser gets a fresh profile each time.
      </p>
    </Show>
  );
}

function AndroidIntro(props: { ready: boolean }) {
  return (
    <Show
      when={props.ready}
      fallback={
        <>
          <p>Android mirroring needs adb and scrcpy.</p>
          <p>
            Install them with <code>brew install scrcpy</code> and{" "}
            <code>brew install --cask android-platform-tools</code>, or start Vulna with{" "}
            <code>--adb</code> and <code>--scrcpy-server</code>.
          </p>
        </>
      }
    >
      <p>Vulna can mirror an Android phone or emulator.</p>
      <p>
        It records the screen as you use the app and opens your frontend in the device's browser.
        The device reaches Vulna's proxy and frontend as its own localhost. A phone needs USB
        debugging on.
      </p>
      <Show when={!canDecodeVideo()}>
        <p>{NO_DECODER}</p>
      </Show>
    </Show>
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
                  <FrameImage
                    src={screenshotUrl(shot.id, shot.run_id)}
                    alt={`The app after ${shot.method} ${shot.path}`}
                    lazy
                    width={300}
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

function IosIntro(props: { ready: boolean }) {
  return (
    <Show
      when={props.ready}
      fallback={
        <>
          <p>iOS Simulators need a Mac with Xcode.</p>
          <p>
            Install Xcode, or point <code>xcode-select</code> at it, and start Vulna again.
          </p>
        </>
      }
    >
      <p>Vulna can show an iOS Simulator, and boots it if it isn't running.</p>
      <p>
        It records the screen, about three frames a second, and opens your frontend in the
        simulator's Safari. The simulator shares this Mac's network, so it reaches Vulna as
        localhost. The screen here is view-only: use the app in Simulator.
      </p>
    </Show>
  );
}
