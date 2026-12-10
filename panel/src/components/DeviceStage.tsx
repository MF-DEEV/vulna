import { createEffect, createMemo, createSignal, on, onCleanup, onMount, Show } from "solid-js";
import type { DeviceSource } from "../bindings/DeviceSource";
import type { DeviceStatus } from "../bindings/DeviceStatus";
import type { FrontendInfo } from "../bindings/FrontendInfo";
import type { ScreenshotInfo } from "../bindings/ScreenshotInfo";
import {
  addressOf,
  cornerRadius,
  fitScale,
  frameMessage,
  frameOrigin,
  frameOutOfReach,
  loadPrefs,
  presetInfo,
  PRESETS,
  resolveAddress,
  savePrefs,
  screenSize,
  type Preset,
  type Size,
  type Source,
} from "../lib/device";
import {
  IconAppWindow,
  IconBrandAndroid,
  IconBrandApple,
  IconBrowser,
  IconExternalLink,
  IconRefresh,
  IconRotateClockwise2,
} from "@tabler/icons-solidjs";
import type { EventFeed } from "../lib/feed";
import { onRequest, SHOW_SOURCE } from "../lib/focus";
import { DeviceScreen, type Mark, type Seek } from "./DeviceScreen";
import { Choice } from "./Choice";
import { StatusChip } from "./ui/StatusChip";
import { LiveWave } from "./ui/LiveWave";

function host(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

/**
 * The app's screen: the frontend Vulna serves, framed at a device's size, with
 * an address bar and a reload button.
 */
export function DeviceStage(props: {
  frontend: FrontendInfo | null;
  device: DeviceStatus | null;
  online: boolean;
  seek: Seek | null;
  marks: readonly Mark[];
  screenshots: readonly ScreenshotInfo[];
  onShot: (shot: ScreenshotInfo) => void;
  /** New events, for the waveform under the screen. */
  feed: EventFeed;
}) {
  const prefs = loadPrefs();
  const [preset, setPreset] = createSignal<Preset>(prefs.preset);
  const [rotated, setRotated] = createSignal(prefs.rotated);
  const [source, setSource] = createSignal<Source>(prefs.source);
  /** Counts size picks, the same size picked again included. */
  const [picks, setPicks] = createSignal(0);
  createEffect(() => {
    savePrefs({ preset: preset(), rotated: rotated(), source: source() });
  });
  onMount(() => {
    onCleanup(
      onRequest(SHOW_SOURCE, (detail) => {
        if (detail === "frame" || detail === "chromium" || detail === "android" || detail === "ios")
          setSource(detail);
      }),
    );
  });
  // A request picked while the frame shows the app can only be replayed in
  // the browser; switch to it when it has a recording.
  createEffect(
    on(
      () => props.seek,
      (seek) => {
        const recorded = props.device?.recorded;
        if (seek && recorded && props.device?.recording.from_ms != null) setSource(recorded);
      },
    ),
  );

  const origin = createMemo(() =>
    props.frontend ? frameOrigin(props.frontend.url, window.location) : null,
  );
  /** What the frame loads. A new object makes a new frame, which is how it reloads. */
  const [load, setLoad] = createSignal<{ url: string } | null>(null);
  /** Where the page says it is, through Vulna's frame script. */
  const [at, setAt] = createSignal<string | null>(null);
  const [address, setAddress] = createSignal("/");
  /** The page in the frame has said where it is since it loaded. */
  let heard = true;
  /** The page loaded and never said where it is. */
  const [quietPage, setQuietPage] = createSignal(false);
  let quiet: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => {
    clearTimeout(quiet);
  });
  let input!: HTMLInputElement;
  let frame: HTMLIFrameElement | undefined;
  /** Someone is typing an address that hasn't been sent: leave it alone. */
  let typing = false;

  const go = (url: string) => {
    setLoad({ url });
    setAt(url);
    setQuietPage(false);
    const o = origin();
    if (o && !typing) setAddress(addressOf(url, o));
  };
  createEffect(
    on(origin, (o) => {
      if (o) go(`${o}/`);
      else setLoad(null);
    }),
  );

  onMount(() => {
    const onMessage = (ev: MessageEvent) => {
      const o = origin();
      if (!frame || !o || ev.source !== frame.contentWindow) return;
      const href = frameMessage(ev.data, o);
      if (!href) return;
      setAt(href);
      heard = true;
      setQuietPage(false);
      // Don't overwrite what someone is typing.
      if (!typing) setAddress(addressOf(href, o));
    };
    window.addEventListener("message", onMessage);
    onCleanup(() => {
      window.removeEventListener("message", onMessage);
    });
  });

  const [box, setBox] = createSignal<Size>({ width: 0, height: 0 });
  const observer = new ResizeObserver(([entry]) => {
    if (!entry) return;
    const { width, height } = entry.contentRect;
    setBox({ width, height });
  });
  onCleanup(() => {
    observer.disconnect();
  });
  /** The frame's stage mounts only while the frame shows the app. */
  const stage = (el: HTMLDivElement) => {
    observer.disconnect();
    observer.observe(el);
  };

  const screen = () => screenSize(preset(), rotated());
  const bezel = () => presetInfo(preset()).bezel;
  const scale = () => {
    const s = screen();
    if (!s) return 1;
    const b = bezel() * 2;
    return fitScale(s, { width: box().width - b, height: box().height - b });
  };
  /** The frame's chip: whether it shows the app. */
  const frameChip = () => {
    if (!load()) return { tone: "idle" as const, label: "NO APP" };
    if (props.frontend && frameOutOfReach(props.frontend.url, window.location))
      return { tone: "fail" as const, label: "OUT OF REACH" };
    if (!props.online) return { tone: "idle" as const, label: "OFFLINE" };
    return { tone: "on" as const, label: "IN A FRAME" };
  };
  /** The screen in CSS pixels as the page sees it. */
  const viewport = (): Size => screen() ?? box();

  return (
    <div class="dv">
      <div class="dv-bar" role="toolbar" aria-label="Screen">
        <Choice
          label="What shows the app"
          options={[
            { value: "frame", label: "Frame", icon: IconAppWindow },
            { value: "chromium", label: "Chromium", icon: IconBrowser },
            { value: "android", label: "Android", icon: IconBrandAndroid },
            { value: "ios", label: "iOS", icon: IconBrandApple },
          ]}
          value={source()}
          disabled={false}
          onPick={setSource}
        />
        <Show when={source() === "frame" || source() === "chromium"}>
          <Choice
            label="Screen size"
            options={PRESETS.map((p) => ({ value: p.id, label: p.label }))}
            value={preset()}
            disabled={false}
            onPick={(picked) => {
              setPreset(picked);
              setPicks((n) => n + 1);
            }}
          />
          <button
            type="button"
            class="btn ghost dv-rotate"
            aria-pressed={rotated()}
            disabled={screen() === null}
            onClick={() => {
              setRotated((r) => !r);
              setPicks((n) => n + 1);
            }}
          >
            <IconRotateClockwise2 size={16} strokeWidth={1.5} aria-hidden="true" />
            Rotate
          </button>
        </Show>
      </div>
      <Show
        when={source() === "frame"}
        fallback={
          <Show when={props.device}>
            {(device) => (
              <DeviceScreen
                source={source() === "frame" ? "chromium" : (source() as DeviceSource)}
                device={device()}
                online={props.online}
                frontendUrl={props.frontend?.url ?? null}
                preset={preset()}
                rotated={rotated()}
                picks={picks()}
                seek={props.seek}
                marks={props.marks}
                screenshots={props.screenshots}
                onShot={props.onShot}
              />
            )}
          </Show>
        }
      >
        <Show when={props.frontend && origin()}>
          <form
            class="dv-nav"
            onSubmit={(ev) => {
              ev.preventDefault();
              typing = false;
              const o = origin();
              if (o) go(resolveAddress(address(), o));
            }}
          >
            <button
              type="button"
              class="btn ghost dv-reload"
              onClick={() => {
                const url = at() ?? load()?.url;
                if (url) go(url);
              }}
            >
              <IconRefresh size={16} strokeWidth={1.5} aria-hidden="true" />
              <span class="btn-l">Reload</span>
            </button>
            <label class="sr-only" for="dv-address">
              Address in your app
            </label>
            <input
              ref={input}
              id="dv-address"
              class="dv-address mono"
              value={address()}
              spellcheck={false}
              autocomplete="off"
              autocapitalize="off"
              enterkeyhint="go"
              onInput={(ev) => {
                typing = true;
                setAddress(ev.currentTarget.value);
              }}
              onBlur={() => {
                typing = false;
                const o = origin();
                const url = at();
                if (o && url) setAddress(addressOf(url, o));
              }}
              onKeyDown={(ev) => {
                if (ev.key !== "Escape") return;
                // Back to where the app is, with focus kept in the field.
                typing = false;
                const o = origin();
                const url = at();
                if (o && url) setAddress(addressOf(url, o));
                const field = ev.currentTarget;
                requestAnimationFrame(() => {
                  field.select();
                });
              }}
            />
            <a
              class="btn ghost dv-open"
              href={at() ?? load()?.url ?? "#"}
              target="_blank"
              rel="noopener"
            >
              <span class="btn-l">Open in a tab</span>
              <IconExternalLink size={16} strokeWidth={1.5} aria-hidden="true" />
            </a>
          </form>
        </Show>
        <Show
          when={props.frontend && frameOutOfReach(props.frontend.url, window.location)}
          fallback={
            <Show when={quietPage()}>
              <p class="dv-note" role="status">
                This page didn't say where it is. It may have left your app (the panel shows only
                pages from your frontend), or its security policy blocks Vulna's script. The address
                bar may be out of date.
              </p>
            </Show>
          }
        >
          <p class="dv-note" role="status">
            Your app is served on {props.frontend?.url ?? ""}, which this device can't reach. Start
            Vulna with <code>--frontend-host 0.0.0.0</code> (or <code>::</code> over IPv6) to see it
            here.
          </p>
        </Show>
        <div class="dv-body" ref={stage}>
          <StatusChip
            class="dv-chip"
            tone={frameChip().tone}
            label={frameChip().label}
            icon={IconAppWindow}
          />
          <Show when={load()}>
            <span class="dv-size mono">
              {Math.round(viewport().width)} × {Math.round(viewport().height)}
              <Show when={scale() < 1}> at {Math.round(scale() * 100)}%</Show>
            </span>
          </Show>
          <Show
            when={load()}
            keyed
            fallback={
              <div class="dv-empty">
                <div class="glyph" aria-hidden="true" />
                <p>No app to show yet.</p>
                <p>
                  Start Vulna with <code>--frontend http://localhost:5173</code>, using your dev
                  server's address, or set <code>url</code> under <code>[frontend]</code> in
                  vulna.toml. Vulna serves the app on a port of its own and shows it here, next to
                  the API traffic it sends.
                </p>
              </div>
            }
          >
            {(target) => (
              <div
                class="dv-device"
                classList={{ [`dv-${preset()}`]: true }}
                style={
                  screen()
                    ? {
                        width: `${String(viewport().width * scale() + bezel() * 2)}px`,
                        height: `${String(viewport().height * scale() + bezel() * 2)}px`,
                        "border-width": `${String(bezel())}px`,
                        "border-radius": `${String(cornerRadius(preset(), scale()))}px`,
                      }
                    : {}
                }
              >
                <iframe
                  ref={frame}
                  class="dv-frame"
                  src={target.url}
                  title={`Your app at ${addressOf(at() ?? target.url, origin() ?? "")}`}
                  onLoad={() => {
                    // The script reports on load; a page that stays quiet has left
                    // the frontend or blocks the script.
                    heard = false;
                    clearTimeout(quiet);
                    quiet = setTimeout(() => {
                      setQuietPage(!heard);
                    }, 1000);
                  }}
                  sandbox="allow-scripts allow-same-origin allow-forms allow-modals allow-popups allow-popups-to-escape-sandbox allow-downloads"
                  style={
                    screen()
                      ? {
                          width: `${String(viewport().width)}px`,
                          height: `${String(viewport().height)}px`,
                          transform: `scale(${String(scale())})`,
                        }
                      : {}
                  }
                />
              </div>
            )}
          </Show>
        </div>
        <Show when={props.frontend}>
          {(f) => (
            <div class="dv-foot">
              <p class="dv-src mono">
                {host(f().upstream)} through Vulna at {origin() ? host(origin() ?? "") : f().url}
              </p>
              <span class="hero-live" aria-hidden="true">
                <LiveWave feed={props.feed} live={props.online} />
                <span class="mono">{props.online ? "LIVE" : "PAUSED"}</span>
              </span>
            </div>
          )}
        </Show>
      </Show>
    </div>
  );
}
