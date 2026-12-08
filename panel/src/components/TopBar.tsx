import { Show } from "solid-js";
import type { Status } from "../bindings/Status";
import type { Connection } from "../lib/live";

function host(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

export function TopBar(props: { status: Status | null; connection: Connection }) {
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
      <nav class="tabs" aria-label="Views">
        <span class="tab" aria-current="page">
          MONITOR
        </span>
        <span class="tab" aria-disabled="true">
          RACK<small>soon</small>
        </span>
        <span class="tab" aria-disabled="true">
          SCENARIOS<small>soon</small>
        </span>
      </nav>
      <Show when={props.connection !== "open"}>
        <span class="conn mono" role="status">
          {props.connection === "connecting" && !props.status
            ? "connecting…"
            : "lost connection, retrying"}
        </span>
      </Show>
      <div
        class="arm"
        role="status"
        aria-label={
          online()
            ? armed()
              ? "Armed: rules apply"
              : "Safe: traffic untouched"
            : "Unknown: not connected to Vulna"
        }
      >
        <span class="arm-track" aria-hidden="true">
          <span class="arm-knob" />
        </span>
        <span class="arm-text">
          <span class="disp">{online() ? (armed() ? "ARMED" : "SAFE") : "?"}</span>
          <span class="lbl">
            {online() ? (armed() ? "breaking traffic" : "traffic untouched") : "state unknown"}
          </span>
        </span>
      </div>
    </header>
  );
}
