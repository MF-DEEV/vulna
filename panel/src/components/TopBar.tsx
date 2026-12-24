import { IconCopy, IconDeviceMobile, IconPlus } from "@tabler/icons-solidjs";
import { animate } from "motion/mini";
import { createEffect, createSignal, For, on, onCleanup, onMount, Show } from "solid-js";
import type { Status } from "../bindings/Status";
import type { Connection } from "../lib/live";
import { createMedia } from "../lib/media";
import { reducedMotion } from "../lib/motion";
import { uiSpring } from "../lib/tokens";
import { isMac } from "./CommandPalette";
import { PhoneDialog } from "./PhoneDialog";
import { burst } from "./ui/burst";
import logoUrl from "../assets/brand/logo.svg";

function host(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

export type View = "monitor" | "device" | "rack" | "scenarios";

/** Device is a layout of the Monitor's panel, so both tabs control it. */
const VIEWS: readonly { view: View; label: string; panel: string }[] = [
  { view: "monitor", label: "Monitor", panel: "view-monitor" },
  { view: "device", label: "Device", panel: "view-monitor" },
  { view: "rack", label: "Rack", panel: "view-rack" },
  { view: "scenarios", label: "Scenarios", panel: "view-scenarios" },
];

interface Props {
  status: Status | null;
  connection: Connection;
  view: View;
  onView: (view: View) => void;
  /** Flips the ARM switch; a failure comes back through `armError`. */
  onArm: (armed: boolean) => Promise<void>;
  armError: string | null;
  onPalette: () => void;
  /** Opens the palette on the "Add a … module" commands. */
  onAddModule: () => void;
}

export function TopBar(props: Props) {
  let tablist!: HTMLDivElement;
  let header!: HTMLElement;
  let glow!: HTMLSpanElement;
  let knob!: HTMLSpanElement;
  const [arming, setArming] = createSignal(false);
  const toggleArm = async () => {
    setArming(true);
    await props.onArm(!(props.status?.armed ?? false));
    setArming(false);
  };
  const onTabKey = (ev: KeyboardEvent) => {
    const index = VIEWS.findIndex((v) => v.view === props.view);
    const targets: Record<string, number> = {
      ArrowRight: (index + 1) % VIEWS.length,
      ArrowLeft: (index + VIEWS.length - 1) % VIEWS.length,
      Home: 0,
      End: VIEWS.length - 1,
    };
    const target = targets[ev.key];
    if (target === undefined) return;
    const next = VIEWS[target];
    if (!next) return;
    ev.preventDefault();
    props.onView(next.view);
    document.getElementById(`tab-${next.view}`)?.focus();
  };
  // Open but before the first status, the state isn't known yet.
  const online = () => props.connection === "open" && props.status !== null;
  const armed = () => props.status?.armed ?? false;
  const upstream = () => {
    const ups = props.status?.upstreams ?? [];
    if (ups.length === 1 && ups[0]) return host(ups[0].url);
    return `${String(ups.length)} upstreams`;
  };
  let openPhone: () => void = () => undefined;
  const canCopy = typeof navigator !== "undefined" && "clipboard" in navigator;
  const [copied, setCopied] = createSignal(false);
  const copyProxy = () => {
    const url = props.status?.proxy_url;
    if (!url) return;
    void navigator.clipboard.writeText(url).then(
      () => {
        setCopied(true);
        setTimeout(() => setCopied(false), 1600);
      },
      () => undefined,
    );
  };

  // The glowing underline slides to the active tab on a spring, after Animate
  // UI's Highlight.
  let placed = false;
  const placeGlow = () => {
    const tab = document.getElementById(`tab-${props.view}`);
    if (!tab || tab.offsetWidth === 0) return;
    const x = tab.offsetLeft - tablist.scrollLeft;
    const width = tab.offsetWidth;
    const to = { transform: `translateX(${String(x)}px)`, width: `${String(width)}px` };
    if (!placed || reducedMotion()) {
      glow.style.transform = to.transform;
      glow.style.width = to.width;
    } else {
      animate(glow, to, uiSpring());
    }
    placed = true;
  };
  onMount(() => {
    const resize = new ResizeObserver(() => {
      placed = false;
      placeGlow();
    });
    resize.observe(tablist);
    // The bar wraps on narrow screens; scrolling keeps focus below it.
    const bar = new ResizeObserver(() => {
      document.documentElement.style.setProperty("--top-live", `${String(header.offsetHeight)}px`);
    });
    bar.observe(header);
    onCleanup(() => {
      bar.disconnect();
    });
    onCleanup(() => {
      resize.disconnect();
    });
  });
  createEffect(on(() => props.view, placeGlow, { defer: true }));
  // Arming throws a ring of sparks off the knob.
  createEffect(
    on(
      () => online() && armed(),
      (now, before) => {
        if (now && before === false) burst(knob);
      },
      { defer: true },
    ),
  );

  // The rows match the breakpoints in app.css.
  const medium = createMedia("(max-width: 1320px)");
  const narrow = createMedia("(max-width: 900px)");
  const route = (
    <Show when={props.status}>
      {(s) => (
        <div class="route mono">
          <span class="route-l">proxy</span>
          <b title={s().proxy_url}>{host(s().proxy_url)}</b>
          <span aria-hidden="true">&rarr;</span>
          <span class="sr-only">forwards to</span>
          <b>{upstream()}</b>
          {/* The clipboard is there on secure pages only, such as localhost. */}
          <Show when={canCopy}>
            <button type="button" class="icon-btn route-copy" onClick={copyProxy}>
              <IconCopy size={15} strokeWidth={1.5} aria-hidden="true" />
              <span class="sr-only">Copy the proxy address</span>
            </button>
          </Show>
          <button
            type="button"
            class="icon-btn"
            onClick={() => {
              openPhone();
            }}
          >
            <IconDeviceMobile size={16} strokeWidth={1.5} aria-hidden="true" />
            <span class="sr-only">Use a phone</span>
          </button>
          <span class="route-copied" role="status">
            {copied() ? "Copied" : ""}
          </span>
        </div>
      )}
    </Show>
  );
  const tabs = (
    <nav class="tabs">
      <div role="tablist" aria-label="Views" class="tablist" ref={tablist} onKeyDown={onTabKey}>
        <For each={VIEWS}>
          {(v) => (
            <button
              type="button"
              class="tab"
              role="tab"
              id={`tab-${v.view}`}
              aria-selected={props.view === v.view}
              aria-controls={v.panel}
              tabIndex={props.view === v.view ? 0 : -1}
              onClick={() => {
                props.onView(v.view);
              }}
            >
              {v.label}
            </button>
          )}
        </For>
        <span class="tab-glow" ref={glow} aria-hidden="true" />
      </div>
    </nav>
  );
  const status = (
    <Show when={props.connection !== "open"}>
      <span class="conn mono" role="status">
        {props.connection === "connecting" && !props.status
          ? "connecting…"
          : "lost connection, retrying"}
      </span>
    </Show>
  );
  const actions = (
    <div class="top-actions">
      {/* The Rack has an Add module slot of its own. */}
      <Show when={props.view !== "rack"}>
        <button
          type="button"
          class="top-add"
          disabled={!online()}
          onClick={() => {
            props.onAddModule();
          }}
        >
          <IconPlus size={18} strokeWidth={1.6} aria-hidden="true" />
          <span class="top-add-l">Add module</span>
          <span class="sr-only"> (opens the command palette)</span>
        </button>
      </Show>
      <button
        type="button"
        class="palette-open mono"
        onClick={() => {
          props.onPalette();
        }}
        aria-keyshortcuts="Meta+K Control+K"
      >
        {isMac() ? "⌘K" : "Ctrl K"}
        <span class="sr-only"> Open the command palette</span>
      </button>
      <div class="arm-wrap">
        <button
          type="button"
          class="arm"
          role="switch"
          aria-checked={online() && armed()}
          aria-label="Arm Vulna"
          aria-describedby={props.armError ? "arm-error" : "arm-sub"}
          disabled={!online()}
          aria-busy={arming()}
          onClick={() => {
            // Not `disabled` while the request runs: that would drop focus.
            if (!arming()) void toggleArm();
          }}
        >
          <span class="arm-track" aria-hidden="true">
            <span class="arm-knob" ref={knob} />
          </span>
          <span class="arm-text">
            <span class="arm-state" aria-hidden="true">
              {online() ? (armed() ? "ARMED" : "SAFE") : "?"}
            </span>
            <span class="lbl" id="arm-sub">
              {online() ? (armed() ? "breaking traffic" : "traffic untouched") : "state unknown"}
            </span>
          </span>
        </button>
        <Show when={props.armError}>
          {(message) => (
            <p class="field-error arm-error" role="alert" id="arm-error">
              {message()}
            </p>
          )}
        </Show>
      </div>
    </div>
  );

  return (
    <header class="top" ref={header} classList={{ armed: armed() && online(), offline: !online() }}>
      <div class="brand">
        <img class="logo" src={logoUrl} alt="Vulna" width="149" height="36" />
        <Show when={props.status}>{(s) => <span class="ver mono">v{s().version}</span>}</Show>
      </div>
      {/* The DOM follows the rows, so Tab does too. The parts move, they aren't rebuilt. */}
      {narrow()
        ? [status, actions, tabs, route]
        : medium()
          ? [tabs, status, actions, route]
          : [route, tabs, status, actions]}
      <Show when={props.status}>
        {(s) => (
          <PhoneDialog
            status={s()}
            bindOpen={(open) => {
              openPhone = open;
            }}
          />
        )}
      </Show>
    </header>
  );
}
