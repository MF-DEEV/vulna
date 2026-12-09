import { createSignal, For, Show } from "solid-js";
import type { Status } from "../bindings/Status";
import type { Connection } from "../lib/live";
import { isMac } from "./CommandPalette";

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
  { view: "monitor", label: "MONITOR", panel: "view-monitor" },
  { view: "device", label: "DEVICE", panel: "view-monitor" },
  { view: "rack", label: "RACK", panel: "view-rack" },
  { view: "scenarios", label: "SCENARIOS", panel: "view-scenarios" },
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
}

export function TopBar(props: Props) {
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
  const online = () => props.connection === "open";
  const armed = () => props.status?.armed ?? false;
  const upstream = () => {
    const ups = props.status?.upstreams ?? [];
    if (ups.length === 1 && ups[0]) return host(ups[0].url);
    return `${String(ups.length)} upstreams`;
  };

  return (
    <header class="top" classList={{ armed: armed() && online(), offline: !online() }}>
      <div class="brand">
        <svg
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.6"
          aria-hidden="true"
        >
          <path d="M9 3h6M10 3v6.5L4.6 18.4A1.7 1.7 0 0 0 6 21h12a1.7 1.7 0 0 0 1.4-2.6L14 9.5V3" />
          <path d="M7.5 15h9" />
        </svg>
        <span class="disp">VULNA</span>
        <Show when={props.status}>{(s) => <span class="ver">v{s().version}</span>}</Show>
      </div>
      <Show when={props.status}>
        {(s) => (
          <div class="route mono">
            <span>proxy</span>
            <b>{host(s().proxy_url)}</b>
            <span aria-hidden="true">&rarr;</span>
            <span class="sr-only">forwards to</span>
            <b>{upstream()}</b>
          </div>
        )}
      </Show>
      <nav class="tabs">
        <div role="tablist" aria-label="Views" class="tablist" onKeyDown={onTabKey}>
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
        </div>
      </nav>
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
      <Show when={props.connection !== "open"}>
        <span class="conn mono" role="status">
          {props.connection === "connecting" && !props.status
            ? "connecting…"
            : "lost connection, retrying"}
        </span>
      </Show>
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
            <span class="arm-knob" />
          </span>
          <span class="arm-text">
            <span class="disp" aria-hidden="true">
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
    </header>
  );
}
