import { createEffect, createMemo, createSignal, on, onCleanup, onMount, Show } from "solid-js";
import type { FrontendInfo } from "../bindings/FrontendInfo";
import {
  addressOf,
  fitScale,
  frameMessage,
  frameOrigin,
  loadPrefs,
  presetInfo,
  PRESETS,
  resolveAddress,
  savePrefs,
  screenSize,
  type Preset,
  type Size,
} from "../lib/device";
import { Choice } from "./Choice";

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
export function DeviceStage(props: { frontend: FrontendInfo | null }) {
  const prefs = loadPrefs();
  const [preset, setPreset] = createSignal<Preset>(prefs.preset);
  const [rotated, setRotated] = createSignal(prefs.rotated);
  createEffect(() => {
    savePrefs({ preset: preset(), rotated: rotated() });
  });

  const origin = createMemo(() =>
    props.frontend ? frameOrigin(props.frontend.url, window.location) : null,
  );
  /** What the frame loads. A new object makes a new frame, which is how it reloads. */
  const [load, setLoad] = createSignal<{ url: string } | null>(null);
  /** Where the page says it is, through Vulna's frame script. */
  const [at, setAt] = createSignal<string | null>(null);
  const [address, setAddress] = createSignal("/");
  let input!: HTMLInputElement;
  let frame: HTMLIFrameElement | undefined;

  const go = (url: string) => {
    setLoad({ url });
    setAt(url);
    const o = origin();
    if (o && document.activeElement !== input) setAddress(addressOf(url, o));
  };
  createEffect(
    on(origin, (o) => {
      if (o) go(`${o}/`);
      else setLoad(null);
    }),
  );

  onMount(() => {
    const onMessage = (ev: MessageEvent) => {
      if (!frame || ev.source !== frame.contentWindow) return;
      const href = frameMessage(ev.data);
      const o = origin();
      if (!href || !o) return;
      setAt(href);
      // Don't overwrite what someone is typing.
      if (document.activeElement !== input) setAddress(addressOf(href, o));
    };
    window.addEventListener("message", onMessage);
    onCleanup(() => {
      window.removeEventListener("message", onMessage);
    });
  });

  let stage!: HTMLDivElement;
  const [box, setBox] = createSignal<Size>({ width: 0, height: 0 });
  onMount(() => {
    const observer = new ResizeObserver(([entry]) => {
      if (!entry) return;
      const { width, height } = entry.contentRect;
      setBox({ width, height });
    });
    observer.observe(stage);
    onCleanup(() => {
      observer.disconnect();
    });
  });

  const screen = () => screenSize(preset(), rotated());
  const bezel = () => presetInfo(preset()).bezel;
  const scale = () => {
    const s = screen();
    if (!s) return 1;
    const b = bezel() * 2;
    return fitScale(s, { width: box().width - b, height: box().height - b });
  };
  /** The screen in CSS pixels as the page sees it. */
  const viewport = (): Size => screen() ?? box();

  return (
    <div class="dv">
      <div class="dv-bar" role="toolbar" aria-label="Screen">
        <Choice
          label="Screen size"
          options={PRESETS.map((p) => ({ value: p.id, label: p.label }))}
          value={preset()}
          disabled={false}
          onPick={setPreset}
        />
        <button
          type="button"
          class="btn ghost dv-rotate"
          aria-pressed={rotated()}
          disabled={screen() === null}
          onClick={() => setRotated((r) => !r)}
        >
          Rotate
        </button>
        <span class="dv-size mono" aria-live="polite">
          {Math.round(viewport().width)} × {Math.round(viewport().height)}
          <Show when={scale() < 1}> at {Math.round(scale() * 100)}%</Show>
        </span>
      </div>
      <Show when={props.frontend && origin()}>
        <form
          class="dv-nav"
          onSubmit={(ev) => {
            ev.preventDefault();
            const o = origin();
            if (o) go(resolveAddress(address(), o));
            input.blur();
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
            Reload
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
            onInput={(ev) => setAddress(ev.currentTarget.value)}
            onBlur={() => {
              const o = origin();
              const url = at();
              if (o && url) setAddress(addressOf(url, o));
            }}
            onKeyDown={(ev) => {
              if (ev.key !== "Escape") return;
              ev.currentTarget.blur();
            }}
          />
          <a
            class="btn ghost dv-open"
            href={at() ?? load()?.url ?? "#"}
            target="_blank"
            rel="noopener"
          >
            Open in a tab
          </a>
        </form>
      </Show>
      <div class="dv-body" ref={stage}>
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
                vulna.toml. Vulna serves the app on a port of its own and shows it here, next to the
                API traffic it sends.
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
                    }
                  : {}
              }
            >
              <iframe
                ref={frame}
                class="dv-frame"
                src={target.url}
                title={`Your app at ${address()}`}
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
          <p class="dv-src mono">
            {host(f().upstream)} through Vulna at {origin() ? host(origin() ?? "") : f().url}
          </p>
        )}
      </Show>
    </div>
  );
}
