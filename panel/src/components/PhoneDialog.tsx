import { IconCopy } from "@tabler/icons-solidjs";
import { createMemo, createSignal, For, onMount, Show } from "solid-js";
import { encode } from "uqr";
import type { Status } from "../bindings/Status";
import { api } from "../lib/api";
import { Choice } from "./Choice";

type What = "app" | "api";

/** A QR code as one SVG path of dark squares, with the quiet zone scanners need. */
export function qrPath(text: string): { size: number; path: string } {
  const { size, data } = encode(text, { border: 3 });
  let path = "";
  data.forEach((row, y) => {
    row.forEach((dark, x) => {
      if (dark) path += `M${String(x)} ${String(y)}h1v1h-1z`;
    });
  });
  return { size, path };
}

/**
 * How a phone on the same network gets here: the frontend's address to open,
 * or the proxy's for an app's API base URL, each with a QR code. When Vulna
 * listens on this computer only, it says what to start it with instead.
 */
export function PhoneDialog(props: { status: Status; bindOpen: (open: () => void) => void }) {
  let dialog!: HTMLDialogElement;
  const [fresh, setFresh] = createSignal<Status | null>(null);
  const [picked, setPicked] = createSignal<What>("app");
  const [index, setIndex] = createSignal(0);
  const [copied, setCopied] = createSignal(false);

  const status = () => fresh() ?? props.status;
  const what = (): What => (status().frontend ? picked() : "api");
  const urls = () => (what() === "app" ? status().frontend_lan_urls : status().proxy_lan_urls);
  const url = () => urls()[index()] ?? urls()[0];
  const qr = createMemo(() => {
    const text = url();
    return text === undefined ? null : qrPath(text);
  });
  const missing = () => {
    const flags = [];
    if (status().proxy_lan_urls.length === 0) flags.push("--host 0.0.0.0");
    if (what() === "app" && status().frontend_lan_urls.length === 0)
      flags.push("--frontend-host 0.0.0.0");
    return flags.join(" ");
  };

  onMount(() => {
    props.bindOpen(() => {
      setCopied(false);
      if (!dialog.open) dialog.showModal();
      // The computer may have changed networks since the page loaded.
      void api.status().then((r) => {
        if (r.ok) setFresh(r.value);
      });
    });
  });

  const canCopy = "clipboard" in navigator;
  const copy = () => {
    const text = url();
    if (text === undefined) return;
    void navigator.clipboard.writeText(text).then(
      () => {
        setCopied(true);
        setTimeout(() => setCopied(false), 1600);
      },
      () => undefined,
    );
  };

  return (
    <dialog
      ref={dialog}
      class="preview phone"
      aria-labelledby="phone-title"
      onClick={(ev) => {
        if (ev.target === dialog) dialog.close();
      }}
      onClose={() => setFresh(null)}
    >
      <div class="preview-h">
        <h2 id="phone-title" class="disp">
          Use a phone
        </h2>
        <button
          type="button"
          class="btn ghost"
          onClick={() => {
            dialog.close();
          }}
        >
          Close
        </button>
      </div>
      <Show when={status().frontend}>
        <Choice
          label="What the phone needs"
          options={[
            { value: "app", label: "Open the web app" },
            { value: "api", label: "API address" },
          ]}
          value={what()}
          disabled={false}
          onPick={(next) => {
            setPicked(next);
            setIndex(0);
          }}
        />
      </Show>
      <Show
        when={qr()}
        fallback={
          <p class="hint">
            Vulna only listens on this computer. Start it with <code class="mono">{missing()}</code>{" "}
            and a phone on the same network can reach it.
          </p>
        }
      >
        {(code) => (
          <div class="phone-body">
            <svg
              class="phone-qr"
              viewBox={`0 0 ${String(code().size)} ${String(code().size)}`}
              role="img"
              aria-label={`QR code for ${url() ?? ""}`}
              shape-rendering="crispEdges"
            >
              <rect width="100%" height="100%" fill="#fff" />
              <path d={code().path} fill="#000" />
            </svg>
            <div class="phone-info">
              <p class="hint">
                {what() === "app"
                  ? "Scan it with the phone's camera. The phone has to be on the same network as this computer."
                  : "Set this as the API address in your app. The phone has to be on the same network as this computer."}
              </p>
              <Show when={urls().length > 1} fallback={<b class="mono phone-url">{url()}</b>}>
                <label class="lbl" for="phone-address">
                  This computer's address
                </label>
                <select
                  id="phone-address"
                  class="mono"
                  onChange={(ev) => setIndex(ev.currentTarget.selectedIndex)}
                >
                  <For each={urls()}>
                    {(u) => (
                      <option value={u} selected={u === url()}>
                        {u}
                      </option>
                    )}
                  </For>
                </select>
              </Show>
              {/* The clipboard is there on secure pages only, such as localhost. */}
              <Show when={canCopy}>
                <button type="button" class="btn" onClick={copy}>
                  <IconCopy size={16} strokeWidth={1.6} aria-hidden="true" />
                  {copied() ? "Copied" : "Copy the address"}
                </button>
              </Show>
              <span class="sr-only" role="status">
                {copied() ? "Copied" : ""}
              </span>
              <Show when={what() === "app" && status().proxy_lan_urls.length === 0}>
                <p class="hint">
                  The page will open, but its API calls won't get through: start Vulna with{" "}
                  <code class="mono">{missing()}</code> too.
                </p>
              </Show>
            </div>
          </div>
        )}
      </Show>
    </dialog>
  );
}
