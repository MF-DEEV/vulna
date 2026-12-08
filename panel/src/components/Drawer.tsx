import { For, Show } from "solid-js";
import type { RequestEvent } from "../bindings/RequestEvent";
import {
  describeRule,
  formatClock,
  formatMs,
  moduleTag,
  replacedStatus,
  statusText,
} from "../lib/events";

function Timing(props: { event: RequestEvent }) {
  const scale = () => Math.max(props.event.total_ms, 1500);
  const pct = (ms: number) => `${String((ms / scale()) * 100)}%`;
  const injected = () => props.event.injected_ms;
  return (
    <>
      <div
        class="timing"
        role="img"
        aria-label={
          injected() > 0
            ? `Upstream ${formatMs(props.event.upstream_ms)}, added by Vulna ${formatMs(injected())}`
            : `Upstream ${formatMs(props.event.upstream_ms)}, no delay added`
        }
      >
        <div class="up" style={{ width: pct(props.event.upstream_ms) }} />
        <Show when={injected() > 0}>
          <div class="inj" style={{ width: pct(injected()) }} />
        </Show>
      </div>
      <div class="timing-key">
        <span>upstream {formatMs(props.event.upstream_ms)}</span>
        <span>{injected() > 0 ? `vulna +${formatMs(injected())}` : "no delay added"}</span>
      </div>
    </>
  );
}

function Note(props: { event: RequestEvent }) {
  const text = () => {
    const e = props.event;
    if (e.status === null) return "The app closed the connection before Vulna answered.";
    const parts: string[] = [];
    if (e.upstream_status === null) {
      parts.push(`Vulna could not reach the upstream: ${e.error ?? "unknown error"}.`);
    }
    const injected = e.applied.find((a) => a.module === "error");
    const orig = replacedStatus(e);
    if (orig !== null) {
      parts.push(`The upstream answered ${String(orig)}. The app got ${statusText(e)} instead.`);
    } else if (injected && e.upstream_status !== null) {
      parts.push(
        `Vulna replaced the response with its own ${statusText(e)}; the upstream had answered the same status.`,
      );
    }
    if (e.injected_ms > 0) {
      parts.push(`Vulna held the response for ${formatMs(e.injected_ms)} before passing it on.`);
    }
    // A request nothing touched is already described by the module section.
    return parts.join(" ");
  };
  return (
    <Show when={text()}>
      <p class="note">{text()}</p>
    </Show>
  );
}

export function Drawer(props: { event: RequestEvent | null }) {
  return (
    <aside class="drawer" id="details" tabIndex={-1} aria-label="Request details">
      <Show
        when={props.event}
        fallback={
          <div class="empty">
            <div class="glyph" aria-hidden="true" />
            <p>Pick a request in the log or on the timeline to see what reached the app.</p>
          </div>
        }
      >
        {(e) => (
          <>
            <section class="d-sec">
              <h2 class="d-title">
                <span class="m">{e().method}</span>
                <span>{e().path}</span>
              </h2>
              <div class="d-meta">
                <div>
                  <span class="lbl">Status</span>
                  <span class="v">
                    <Show when={replacedStatus(e())}>
                      {(orig) => (
                        <>
                          <span class="sr-only">upstream sent </span>
                          <s>{orig()}</s>
                          <span class="sr-only">, app got</span>{" "}
                        </>
                      )}
                    </Show>
                    {statusText(e())}
                  </span>
                </div>
                <div>
                  <span class="lbl">Took</span>
                  <span class="v">{formatMs(e().total_ms)}</span>
                </div>
                <div>
                  <span class="lbl">At</span>
                  <span class="v">{formatClock(e().started_at_ms).slice(0, 8)}</span>
                </div>
              </div>
              <Timing event={e()} />
            </section>
            <section class="d-sec">
              <h3 class="lbl">Module</h3>
              <Show
                when={e().applied.length > 0}
                fallback={<p class="applied none">None. This request went straight through.</p>}
              >
                <ul class="applied-list">
                  <For each={e().applied}>
                    {(a) => (
                      <li class="applied">
                        <span class="jack" aria-hidden="true" />
                        <span>
                          <b>{a.rule_id}</b> {describeRule(a)}
                        </span>
                        <span class="tag">{moduleTag(a)}</span>
                      </li>
                    )}
                  </For>
                </ul>
              </Show>
              <Note event={e()} />
            </section>
            <section class="d-sec">
              <h3 class="lbl">Body</h3>
              <div class="diff" aria-label="Body comparison">
                <div>
                  <div class="h lbl">Upstream sent</div>
                  <p class="diff-off">Not captured</p>
                </div>
                <div>
                  <div class="h lbl">App received</div>
                  <p class="diff-off">Not captured</p>
                </div>
              </div>
              <p class="note">
                Body capture comes with the Mutate module. Until then Vulna records status and
                timing only.
              </p>
            </section>
          </>
        )}
      </Show>
    </aside>
  );
}
