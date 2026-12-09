import {
  IconAlertTriangle,
  IconArrowDownRight,
  IconArrowRight,
  IconArrowUpRight,
  IconBolt,
  IconChartHistogram,
  IconDownload,
  IconHexagon,
  IconRoute,
  IconX,
} from "@tabler/icons-solidjs";
import { createMemo, createSignal, For, Show } from "solid-js";
import { harUrl } from "../lib/api";
import { formatClock } from "../lib/events";
import { trendOf, type Glance, type Trend } from "../lib/metrics";
import type { TraceItem } from "../lib/trace";
import { FileTile } from "./ui/FileTile";
import { StepChart } from "./ui/StepChart";

const BUCKET_S = 5;

function TrendArrow(props: { trend: Trend; bad?: boolean }) {
  return (
    <span class="trend" data-trend={props.trend} classList={{ bad: props.bad === true }}>
      <Show when={props.trend === "up"}>
        <IconArrowUpRight size={18} strokeWidth={1.5} aria-hidden="true" />
        <span class="sr-only">rising</span>
      </Show>
      <Show when={props.trend === "down"}>
        <IconArrowDownRight size={18} strokeWidth={1.5} aria-hidden="true" />
        <span class="sr-only">falling</span>
      </Show>
      <Show when={props.trend === "flat"}>
        <IconArrowRight size={18} strokeWidth={1.5} aria-hidden="true" />
        <span class="sr-only">steady</span>
      </Show>
    </span>
  );
}

/** The traffic of the last minute as a stepped chart, and three numbers with trends. */
export function Throughput(props: { buckets: readonly number[]; glance: Glance }) {
  const g = () => props.glance;
  const labelOf = (i: number) => `-${String((props.buckets.length - i) * BUCKET_S)}s`;
  return (
    <section class="side-sec" aria-labelledby="tp-title">
      <header class="side-h">
        <IconChartHistogram size={20} strokeWidth={1.5} aria-hidden="true" />
        <h2 id="tp-title">Throughput</h2>
      </header>
      <StepChart
        values={props.buckets}
        name="Requests a second over the last minute, in 5 second steps"
        labelOf={labelOf}
        format={(v) => v.toFixed(1)}
        describe={(i) =>
          `${(props.buckets[i] ?? 0).toFixed(1)} requests a second, ${String((props.buckets.length - i) * BUCKET_S)} to ${String((props.buckets.length - i - 1) * BUCKET_S)} seconds ago`
        }
      />
      <dl class="triplet">
        <div>
          <dt class="lbl">Req / s</dt>
          <dd>
            <TrendArrow trend={trendOf(g().rps, g().before.rps, 0.4)} />
            {g().rps.toFixed(1)}
          </dd>
        </div>
        <div>
          <dt class="lbl">Disturbed</dt>
          <dd>
            <TrendArrow
              trend={trendOf(g().hits, g().before.hits, 1)}
              bad={g().hits > g().before.hits + 1}
            />
            {g().hits}
            <span class="sr-only"> in the last 10 s</span>
          </dd>
        </div>
        <div>
          <dt class="lbl">5xx / 60s</dt>
          <dd>
            <TrendArrow
              trend={trendOf(g().recentServerErrors, g().before.serverErrors, 1)}
              bad={g().recentServerErrors > g().before.serverErrors + 1}
            />
            {g().serverErrors}
          </dd>
        </div>
      </dl>
    </section>
  );
}

/**
 * What Vulna just did, newest first, after the reference's reasoning trace:
 * rules firing, scenario blocks changing, ARM flips, the connection. The
 * newest entry is lime; failures are red-orange with a warning icon.
 */
export function Trace(props: {
  items: readonly TraceItem[];
  onPick: (seq: number) => void;
  onClear: () => void;
}) {
  const [all, setAll] = createSignal(false);
  // While focus is in the list it holds still, like the request log, so the
  // entry you are on isn't pushed out from under you.
  const [held, setHeld] = createSignal<readonly TraceItem[] | null>(null);
  const shown = () => (held() ?? props.items).slice(0, all() ? 20 : 6);
  // Keyed by id, so an entry whose count goes up keeps its element (and
  // doesn't replay its entrance); only new entries slide in.
  const ids = createMemo(() => shown().map((item) => item.id));
  // Held entries that have since left the list keep their last state.
  const byId = createMemo(
    () => new Map([...(held() ?? []), ...props.items].map((item) => [item.id, item])),
  );
  return (
    <section class="side-sec" aria-labelledby="trace-title">
      <header class="side-h">
        <IconRoute size={20} strokeWidth={1.5} aria-hidden="true" />
        <h2 id="trace-title">Activity</h2>
        <button
          type="button"
          class="icon-btn side-h-end"
          disabled={props.items.length === 0}
          onClick={() => {
            props.onClear();
          }}
        >
          <IconX size={16} strokeWidth={1.5} aria-hidden="true" />
          <span class="sr-only">Clear the activity list</span>
        </button>
      </header>
      <Show
        when={props.items.length > 0}
        fallback={
          <p class="side-empty">Rules that fire, scenario changes and ARM switches appear here.</p>
        }
      >
        <ol
          class="trace"
          aria-label="What Vulna did, newest first"
          onFocusIn={() => {
            if (!held()) setHeld(props.items);
          }}
          onFocusOut={(ev) => {
            const next = ev.relatedTarget;
            if (!(next instanceof Node) || !ev.currentTarget.contains(next)) setHeld(null);
          }}
        >
          <For each={ids()}>
            {(id, i) => {
              const fallbackItem: TraceItem = {
                id,
                at: 0,
                kind: "fire",
                text: "",
                detail: "",
                fail: false,
              };
              const item = () => byId().get(id) ?? fallbackItem;
              const body = () => (
                <>
                  <span class="trace-ico" aria-hidden="true">
                    <Show
                      when={item().fail}
                      fallback={
                        <Show
                          when={item().kind === "fire"}
                          fallback={<IconHexagon size={15} strokeWidth={1.5} />}
                        >
                          <IconBolt size={15} strokeWidth={1.5} />
                        </Show>
                      }
                    >
                      <IconAlertTriangle size={15} strokeWidth={1.5} />
                    </Show>
                  </span>
                  <span class="trace-text">
                    <span class="trace-main">
                      {item().text}
                      <Show when={(item().count ?? 1) > 1}>
                        <span class="trace-count" aria-hidden="true">
                          ×{item().count}
                        </span>
                        <span class="sr-only">, {item().count} times</span>
                      </Show>
                    </span>
                    <span class="trace-detail">{item().detail}</span>
                  </span>
                </>
              );
              return (
                <li
                  class="trace-item"
                  classList={{ now: i() === 0, fail: item().fail }}
                  data-kind={item().kind}
                >
                  <time class="trace-t mono" datetime={new Date(item().at).toISOString()}>
                    {formatClock(item().at).slice(0, 8)}
                  </time>
                  <Show when={item().seq} fallback={<div class="trace-body">{body()}</div>}>
                    {(seq) => (
                      <button
                        type="button"
                        class="trace-body"
                        onClick={() => {
                          props.onPick(seq());
                        }}
                      >
                        {body()}
                        <span class="sr-only">, open the newest request</span>
                      </button>
                    )}
                  </Show>
                </li>
              );
            }}
          </For>
        </ol>
        <Show when={held()}>
          <p class="side-empty" role="status">
            Paused while you browse.
          </p>
        </Show>
        <Show when={props.items.length > 6}>
          <button type="button" class="link-btn" onClick={() => setAll((v) => !v)}>
            {all() ? "Show fewer" : `Show ${String(Math.min(20, props.items.length) - 6)} more`}
          </button>
        </Show>
      </Show>
    </section>
  );
}

/** The log and the session report as files to download. */
export function Exports(props: { online: boolean }) {
  return (
    <section class="side-sec" aria-labelledby="export-title">
      <header class="side-h">
        <IconBolt size={20} strokeWidth={1.5} aria-hidden="true" />
        <h2 id="export-title">Export</h2>
      </header>
      <ul class="exports">
        <li>
          <a
            class="export"
            href={props.online ? harUrl(false) : undefined}
            download=""
            aria-disabled={!props.online}
          >
            <FileTile kind="HAR" />
            <span class="export-text">
              <span class="lbl">Request log</span>
              <span>The last 5000 requests, for browser dev tools or Charles.</span>
            </span>
            <IconDownload size={18} strokeWidth={1.5} aria-hidden="true" class="export-dl" />
          </a>
        </li>
        <li>
          <a
            class="export"
            href={props.online ? "/api/report?format=markdown" : undefined}
            download="vulna-report.md"
            aria-disabled={!props.online}
          >
            <FileTile kind="MD" />
            <span class="export-text">
              <span class="lbl">Session report</span>
              <span>Totals, endpoints, rules and the slowest requests so far.</span>
            </span>
            <IconDownload size={18} strokeWidth={1.5} aria-hidden="true" class="export-dl" />
          </a>
        </li>
      </ul>
    </section>
  );
}
