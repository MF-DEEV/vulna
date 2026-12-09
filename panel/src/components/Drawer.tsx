import {
  IconActivity,
  IconAlertTriangle,
  IconCircleCheck,
  IconPlugConnectedX,
  IconX,
} from "@tabler/icons-solidjs";
import { For, Show } from "solid-js";
import { Dynamic } from "solid-js/web";
import type { CaptureSettings } from "../bindings/CaptureSettings";
import type { MutationReport } from "../bindings/MutationReport";
import { describeThrottleTag, MUTATIONS } from "../lib/rules";
import type { RequestEvent } from "../bindings/RequestEvent";
import { formatBytes } from "../lib/diff";
import { BodyDiff } from "./BodyDiff";
import { FrameImage } from "./FrameImage";
import { MODULE_ICON } from "./ui/moduleIcons";
import { StatusChip } from "./ui/StatusChip";
import {
  describeRule,
  formatClock,
  formatMs,
  isConnectionEvent,
  moduleTag,
  outcome,
  replacedStatus,
  statusText,
  throughputLabel,
} from "../lib/events";

const OUTCOME_ICON = {
  on: IconActivity,
  idle: IconCircleCheck,
  fail: IconAlertTriangle,
} as const;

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
    const drop = e.applied.find((a) => a.module === "drop");
    const timeout = e.applied.find((a) => a.module === "timeout");
    const upstream =
      e.upstream_status === null ? "" : ` The upstream had answered ${String(e.upstream_status)}.`;
    if (e.connection === "open")
      return "The network went offline while this connection was open, so Vulna reset it. Any request still on it broke off.";
    if (e.connection === "new")
      return "An Offline rule that covers every request took the network down, so this connection was reset as soon as it opened, before a request got through. The app saw a connection reset.";
    const offline = e.applied.some((a) => a.module === "offline");
    if (offline && e.status === null) {
      return `An Offline rule reset the connection before a response reached the app, so the app saw a connection reset.${upstream}`;
    }
    const throttle = e.applied.find((a) => a.module === "bandwidth");
    if (e.status === null) {
      if (drop?.tag === "hung")
        return `Vulna is holding the connection open without answering, for up to 10 minutes. The app sees nothing until it gives up.${upstream}`;
      if (drop)
        return `Vulna closed the connection without sending a response, so the app saw the connection fail.${upstream}`;
      return "The app closed the connection before Vulna answered.";
    }
    const parts: string[] = [];
    if (timeout) {
      const limit = timeout.tag.replace("timeout ", "");
      const slow = e.error?.startsWith("the upstream had not answered") ?? false;
      parts.push(
        e.upstream_status !== null
          ? `The upstream answered ${String(e.upstream_status)} in ${formatMs(e.upstream_ms)}. Vulna held it until the ${limit} limit and answered ${statusText(e)} instead.`
          : slow
            ? `The upstream had not answered by the ${limit} limit, so Vulna gave up on it and answered ${statusText(e)}.`
            : `Vulna could not reach the upstream (${e.error ?? "unknown error"}) and answered ${statusText(e)} at the ${limit} limit.`,
      );
      const delay = e.applied.find((a) => a.module === "latency");
      if (delay) parts.push(`A Latency rule added ${delay.tag.replace("+", "")} on top.`);
    } else if (e.upstream_status === null) {
      parts.push(`Vulna could not reach the upstream: ${e.error ?? "unknown error"}.`);
    }
    const injected = e.applied.find((a) => a.module === "error");
    const orig = timeout ? null : replacedStatus(e);
    if (orig !== null) {
      parts.push(`The upstream answered ${String(orig)}. The app got ${statusText(e)} instead.`);
    } else if (injected && !timeout && e.upstream_status !== null) {
      parts.push(
        `Vulna replaced the response with its own ${statusText(e)}; the upstream had answered the same status.`,
      );
    }
    if (throttle) {
      const network = describeThrottleTag(throttle.tag) ?? throttle.tag;
      parts.push(`Vulna slowed the exchange to ${network}.`);
      const rate = e.body ? throughputLabel(e.body.bytes, e.body.ms) : null;
      if (e.body && rate && e.body.state === "complete")
        parts.push(
          `The body took ${formatMs(e.body.ms)} to come down, ${formatBytes(e.body.bytes)} at ${rate}.`,
        );
    }
    if (e.injected_ms > 0 && !timeout) {
      const roundTrip = throttle && e.applied.some((a) => a.module === "latency");
      parts.push(
        `Vulna held the response for ${formatMs(e.injected_ms)}${roundTrip ? ", the Latency delay and the network's round trip together," : ""} before passing it on.`,
      );
    }
    if (e.body?.state === "failed" && drop) {
      parts.push(
        `Vulna cut the connection after ${formatBytes(e.body.bytes)} of the body, so the app got a body that stops partway.`,
      );
    } else if (e.body?.state === "failed") {
      const why = e.body.error ? `: ${e.body.error.replace(/\.$/, "")}` : "";
      parts.push(`The body broke off after ${formatBytes(e.body.bytes)}${why}.`);
    } else if (e.body?.state === "abandoned") {
      parts.push(`The app closed the connection after ${formatBytes(e.body.bytes)} of the body.`);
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

const MUTATION_LABEL = Object.fromEntries(MUTATIONS.map((m) => [m.kind, m.label]));

function Mutations(props: { report: MutationReport }) {
  const more = () => props.report.total - props.report.changes.length;
  return (
    <Show
      when={props.report.skipped === null}
      fallback={
        <p class="note">
          A Mutate module matched but left the response alone: {props.report.skipped}.
        </p>
      }
    >
      <ul class="changes" aria-label="Values the Mutate module changed">
        <For each={props.report.changes}>
          {(c) => (
            <li>
              <code>{c.pointer}</code> <span>{MUTATION_LABEL[c.kind]}</span>
            </li>
          )}
        </For>
        <Show when={more() > 0}>
          <li>
            <span>and {more()} more</span>
          </li>
        </Show>
      </ul>
    </Show>
  );
}

export function Drawer(props: {
  event: RequestEvent | null;
  capture: CaptureSettings | null;
  online: boolean;
  /** Switches body capture; resolves to an error message, or `null`. */
  onCapture: (enabled: boolean) => Promise<string | null>;
  /** The server run the event belongs to. */
  runId: number | null;
  /** Set where the drawer floats over the page: closes it. */
  onClose?: (() => void) | undefined;
  /** What the app's screen showed after the request, when Vulna recorded it. */
  screen?: { src: string; caption: string } | null | undefined;
}) {
  return (
    <aside class="drawer" id="details" tabIndex={-1} aria-label="Request details">
      <Show when={props.onClose && props.event}>
        <button
          type="button"
          class="btn ghost drawer-close"
          onClick={() => {
            props.onClose?.();
          }}
        >
          <IconX size={16} strokeWidth={1.6} aria-hidden="true" />
          Close
          <span class="sr-only"> the request details</span>
        </button>
      </Show>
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
            <section class="d-sec d-head">
              <StatusChip
                class="d-chip"
                tone={outcome(e()).tone}
                label={outcome(e()).label}
                icon={isConnectionEvent(e()) ? IconPlugConnectedX : OUTCOME_ICON[outcome(e()).tone]}
              />
              <h2 class="d-title">
                <span class="m">{e().method}</span>
                <span>{e().path}</span>
              </h2>
              <div class="d-meta">
                <div>
                  <span class="lbl">Status</span>
                  <span class="v" classList={{ bad: outcome(e()).badStatus }}>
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
                fallback={
                  <p class="applied none">
                    {e().body?.state === "failed" || e().mutation
                      ? "None. No module changed this request."
                      : "None. This request went straight through."}
                  </p>
                }
              >
                <ul class="applied-list">
                  <For each={e().applied}>
                    {(a) => (
                      <li class="applied">
                        <span class="applied-i" aria-hidden="true">
                          <Dynamic component={MODULE_ICON[a.module]} size={16} strokeWidth={1.5} />
                        </span>
                        <span>
                          <b>{a.rule_id}</b> {describeRule(a)}
                        </span>
                        <span class="tag">{moduleTag(a)}</span>
                      </li>
                    )}
                  </For>
                </ul>
              </Show>
              <Show when={e().mutation}>{(m) => <Mutations report={m()} />}</Show>
              <Note event={e()} />
            </section>
            <Show when={props.screen}>
              {(screen) => (
                <section class="d-sec">
                  <h3 class="lbl">What the app showed</h3>
                  <figure class="d-screen">
                    <FrameImage
                      src={screen().src}
                      alt={`The app's screen after ${e().method} ${e().path}`}
                    />
                    <figcaption>{screen().caption}</figcaption>
                  </figure>
                </section>
              )}
            </Show>
            {/* A connection reset as a whole carried no request of its own. */}
            <Show when={!isConnectionEvent(e())}>
              <BodyDiff
                event={e()}
                capture={props.capture}
                online={props.online}
                onCapture={props.onCapture}
                runId={props.runId}
              />
            </Show>
          </>
        )}
      </Show>
    </aside>
  );
}
