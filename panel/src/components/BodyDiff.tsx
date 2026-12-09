import { createMemo, createResource, createSignal, For, Match, Show, Switch } from "solid-js";
import type { CapturedBody } from "../bindings/CapturedBody";
import type { CapturedExchange } from "../bindings/CapturedExchange";
import type { CapturedHeader } from "../bindings/CapturedHeader";
import type { CaptureSettings } from "../bindings/CaptureSettings";
import type { RequestEvent } from "../bindings/RequestEvent";
import { api, type Result } from "../lib/api";
import { focusById } from "../lib/focus";
import {
  bodyLines,
  describeBody,
  diffLines,
  firstChangedLine,
  formatBytes,
  type DiffLine,
} from "../lib/diff";

/** Lines rendered per side; the rest is summarised. */
const MAX_LINES = 400;

const MARK: Record<DiffLine["kind"], string> = { same: " ", removed: "-", added: "+" };
const SPOKEN: Record<DiffLine["kind"], string> = {
  same: "",
  removed: "removed: ",
  added: "added: ",
};

/** An Offline rule resets the connection before Vulna reads the request body. */
const requestLabel = (body: CapturedBody): string =>
  body.size > 0 ? describeBody(body) : body.state === "abandoned" ? "not read" : "empty";

export function Pane(props: { lines: DiffLine[]; empty: string }) {
  const shown = () => props.lines.slice(0, MAX_LINES);
  const more = () => props.lines.length - shown().length;
  return (
    <Show when={props.lines.length > 0} fallback={<p class="diff-off">{props.empty}</p>}>
      <pre>
        <For each={shown()}>
          {(line) => (
            <span class={line.kind}>
              <i class="mk" aria-hidden="true">
                {MARK[line.kind]}
              </i>
              <span class="sr-only">{SPOKEN[line.kind]}</span>
              {line.text || " "}
            </span>
          )}
        </For>
        <Show when={more() > 0}>
          <span class="more">
            {more()} more {more() === 1 ? "line" : "lines"}
          </span>
        </Show>
      </pre>
    </Show>
  );
}

function Headers(props: { title: string; headers: CapturedHeader[] | undefined }) {
  return (
    <Show when={props.headers}>
      {(headers) => (
        <div class="hdrs">
          <h4 class="lbl">{props.title}</h4>
          <Show when={headers().length > 0} fallback={<p class="note">None.</p>}>
            <dl>
              <For each={headers()}>
                {(h) => (
                  <>
                    <dt>{h.name}</dt>
                    <dd>{h.value}</dd>
                  </>
                )}
              </For>
            </dl>
          </Show>
        </div>
      )}
    </Show>
  );
}

function summary(x: CapturedExchange, changed: number, firstChange: number | null): string {
  const up = x.upstream;
  const app = x.delivered;
  if (!app) return "Nothing reached the app: no response was sent.";
  const parts: string[] = [];
  if (!up) {
    parts.push("No upstream answered, so this body came from Vulna.");
  } else if (
    app.body.state === "failed" &&
    up.body.state !== "failed" &&
    // An Error or Timeout answer is not the upstream's body cut short.
    app.status === up.status
  ) {
    // Past the cut Vulna stops reading, so the upstream's size is only known
    // when its body was read to the end.
    parts.push(
      up.body.state === "complete"
        ? `The app got ${formatBytes(app.body.size)} of the ${formatBytes(up.body.size)} the upstream sent, and the body never ended.`
        : `The app got the first ${formatBytes(app.body.size)} of the body; Vulna stopped reading the upstream after the cut.`,
    );
  } else if (changed === 0 && up.status === app.status) {
    parts.push("The app got the body exactly as the upstream sent it.");
  } else if (changed > 0) {
    parts.push(
      `${String(changed)} ${changed === 1 ? "line differs" : "lines differ"} between what the upstream sent and what the app got.`,
    );
    if (firstChange !== null && firstChange >= MAX_LINES) {
      parts.push(`The first change is on line ${String(firstChange + 1)}, below what is shown.`);
    }
  }
  // A body that broke off is already explained next to the module.
  if (app.body.state === "streaming") {
    parts.push("The body is still arriving; this is what came so far.");
  } else if (up?.body.state === "streaming") {
    parts.push("Vulna is still reading what the upstream sent; this is what came so far.");
  }
  if (up?.body.partial || app.body.partial) {
    parts.push(
      `Vulna keeps the first ${formatBytes(x.limit)} of each body, so only that part is compared.`,
    );
  }
  for (const note of [up?.body.note, app.body.note]) {
    if (note) parts.push(`${note[0]?.toUpperCase() ?? ""}${note.slice(1)}.`);
  }
  return parts.join(" ");
}

function Compared(props: { exchange: CapturedExchange; onRefresh: () => void }) {
  const x = () => props.exchange;
  const diff = createMemo(() =>
    diffLines(
      x().upstream ? bodyLines(x().upstream?.body ?? emptyBody) : [],
      x().delivered ? bodyLines(x().delivered?.body ?? emptyBody) : [],
    ),
  );
  const request = () => x().request.body;
  return (
    <>
      <div class="diff" role="group" aria-label="Body comparison">
        <div>
          <div class="h">
            <span class="lbl">Upstream sent</span>
            <Show when={x().upstream}>
              {(up) => <span class="bm">{describeBody(up().body)}</span>}
            </Show>
          </div>
          <Pane
            lines={diff().left}
            empty={x().upstream ? "Empty body" : "Nothing: no upstream answered"}
          />
        </div>
        <div>
          <div class="h">
            <span class="lbl">App received</span>
            <Show when={x().delivered}>
              {(app) => <span class="bm">{describeBody(app().body)}</span>}
            </Show>
          </div>
          <Pane lines={diff().right} empty={x().delivered ? "Empty body" : "Nothing"} />
        </div>
      </div>
      <p class="note">{summary(x(), diff().changed, firstChangedLine(diff()))}</p>
      <Show
        when={[x().request, x().upstream, x().delivered].some((m) => m?.body.state === "streaming")}
      >
        <button
          type="button"
          class="btn small"
          onClick={() => {
            props.onRefresh();
          }}
        >
          Show what arrived since
        </button>
      </Show>
      <details class="more-d">
        <summary>Request body, {requestLabel(request())}</summary>
        <Pane
          lines={bodyLines(request()).map((text) => ({ text, kind: "same" as const }))}
          empty="Empty body"
        />
      </details>
      <details class="more-d">
        <summary>Headers</summary>
        <Headers title="Sent by the app" headers={x().request.headers} />
        <Headers title="Sent by the upstream" headers={x().upstream?.headers} />
        <Headers title="Received by the app" headers={x().delivered?.headers} />
      </details>
    </>
  );
}

/** `seq:run` out of a resource key, which also carries the body state. */
const request = (key: string) => key.split(":").slice(0, 2).join(":");
const okValue = (r: Result<CapturedExchange>) => (r.ok ? r.value : null);
const errorMessage = (r: Result<CapturedExchange>) => (r.ok ? "" : r.message);

const emptyBody = {
  size: 0,
  kept: 0,
  state: "complete",
  error: null,
  encoding: null,
  decoded: false,
  text: "",
  base64: null,
  partial: false,
  note: null,
} as const;

/** The drawer's Body section: captured bodies side by side, or how to get them. */
export function BodyDiff(props: {
  event: RequestEvent;
  capture: CaptureSettings | null;
  online: boolean;
  onCapture: (enabled: boolean) => Promise<string | null>;
  runId: number | null;
}) {
  const [turning, setTurning] = createSignal(false);
  const [captureError, setCaptureError] = createSignal<string | null>(null);
  // Fetched again when the body ends, so a finished stream shows in full.
  const key = () =>
    props.event.captured && props.runId !== null
      ? `${String(props.event.seq)}:${String(props.runId)}:${props.event.body?.state ?? "none"}`
      : null;
  const [loaded, { refetch }] = createResource(key, async (k) => {
    const [seq, run] = k.split(":").map(Number);
    return { key: k, result: await api.exchange(seq ?? 0, run ?? 0) };
  });
  /**
   * The fetched result if it belongs to the request on screen. While a newer
   * copy of the same request loads, the older one stays up.
   */
  const current = () => {
    const l = loaded.latest;
    const k = key();
    return l && k && request(l.key) === request(k) ? l.result : null;
  };

  const turnOn = async () => {
    setTurning(true);
    const error = await props.onCapture(true);
    setCaptureError(error);
    setTurning(false);
    // The button goes away once capture is on; keep focus in the section.
    if (!error) focusById("body-title");
  };

  return (
    <section class="d-sec" aria-labelledby="body-title">
      <h3 class="lbl" id="body-title" tabIndex={-1}>
        Body
      </h3>
      <Switch>
        <Match when={!props.event.captured}>
          <p class="note">
            {props.capture?.enabled
              ? "This request ran before body capture was on, so Vulna kept no bodies for it."
              : "Body capture is off. Turn it on to compare what the upstream sent with what the app received."}
          </p>
          <Show when={props.capture && !props.capture.enabled}>
            <button
              type="button"
              class="btn small"
              disabled={!props.online || turning()}
              onClick={() => void turnOn()}
              aria-describedby={captureError() ? "capture-error" : undefined}
            >
              Capture bodies from now on
            </button>
          </Show>
          <Show when={captureError()}>
            {(message) => (
              <p class="field-error" role="alert" id="capture-error">
                {message()}
              </p>
            )}
          </Show>
        </Match>
        <Match when={current()}>
          {(result) => (
            // Not keyed: a refetch updates the comparison in place, so open
            // sections stay open.
            <Show when={okValue(result())} fallback={<p class="note">{errorMessage(result())}</p>}>
              {(x) => (
                <Compared
                  exchange={x()}
                  onRefresh={() => {
                    void refetch();
                  }}
                />
              )}
            </Show>
          )}
        </Match>
        <Match when={true}>
          <p class="note">Loading the captured bodies…</p>
        </Match>
      </Switch>
    </section>
  );
}
