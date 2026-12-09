import { IconClockHour4, IconHeartbeat, IconRouteAltLeft } from "@tabler/icons-solidjs";
import { createMemo, createSignal, For, Show, untrack } from "solid-js";
import type { RequestEvent } from "../bindings/RequestEvent";
import { endpointHealth, type EndpointHealth } from "../lib/endpoints";
import { formatMs } from "../lib/events";
import { RadialGauge } from "./ui/RadialGauge";

const WINDOWS: readonly { value: string; label: string; ms: number | null }[] = [
  { value: "60", label: "Last 60 s", ms: 60_000 },
  { value: "300", label: "Last 5 min", ms: 300_000 },
  { value: "all", label: "Whole log", ms: null },
];

/**
 * Health per endpoint, after the reference's agent health table: how many of
 * an endpoint's requests reached the app whole, as a ring of ticks, with the
 * counts and the p95. "Inspect" opens its newest broken request (or its newest
 * one) in the details.
 */
export function Endpoints(props: {
  events: readonly RequestEvent[];
  /** Ticks once a second, so the window slides without new traffic. */
  now: number;
  onInspect: (event: RequestEvent) => void;
}) {
  const [win, setWin] = createSignal("60");
  const rowsRaw = createMemo(() => {
    const w = WINDOWS.find((x) => x.value === win());
    // Recomputed once a second with `now`, not on every batch of events.
    const events = untrack(() => props.events);
    return endpointHealth(events, props.now, w?.ms ?? null);
  });
  // Rows are keyed by endpoint, so a row (and the focus on its Inspect button)
  // stays put when the numbers refresh each second.
  const keyOf = (row: EndpointHealth) => `${row.method} ${row.pattern}`;
  const byKey = createMemo(() => new Map(rowsRaw().map((r) => [keyOf(r), r])));
  const rows = createMemo(() => rowsRaw().map(keyOf));

  return (
    <section class="endpoints" aria-labelledby="ep-title">
      <header class="sec-h">
        <h2 id="ep-title">Endpoints</h2>
        <label class="select-wrap">
          <span class="sr-only">Window</span>
          <select
            value={win()}
            onChange={(ev) => {
              setWin(ev.currentTarget.value);
            }}
          >
            <For each={WINDOWS}>{(w) => <option value={w.value}>{w.label}</option>}</For>
          </select>
        </label>
      </header>
      <Show
        when={rows().length > 0}
        fallback={<p class="side-empty">No requests in this window yet.</p>}
      >
        <table class="ep-table" role="table">
          <thead role="rowgroup">
            <tr role="row">
              <th scope="col" role="columnheader" class="lbl">
                Endpoint
              </th>
              <th scope="col" role="columnheader" class="lbl">
                Healthy
              </th>
              <th scope="col" role="columnheader" class="lbl">
                Requests
              </th>
              <th scope="col" role="columnheader" class="lbl">
                Broken
              </th>
              <th scope="col" role="columnheader" class="lbl">
                p95
              </th>
              <th scope="col" role="columnheader">
                <span class="sr-only">Inspect</span>
              </th>
            </tr>
          </thead>
          <tbody role="rowgroup">
            <For each={rows()}>
              {(key) => {
                const found = () => byKey().get(key);
                return (
                  <Show when={found()}>
                    {(r) => (
                      <tr role="row">
                        <th scope="row" role="rowheader" class="ep-name">
                          <IconRouteAltLeft size={16} strokeWidth={1.5} aria-hidden="true" />
                          <span class="mono">
                            <span class="ep-m">{r().method}</span> {r().pattern}
                          </span>
                        </th>
                        <td role="cell" class="ep-gauge">
                          <RadialGauge
                            value={r().healthPct}
                            label={`${String(Math.round(r().healthPct))}% reached the app whole`}
                          />
                        </td>
                        <td role="cell" class="mono" data-label="Requests">
                          <IconHeartbeat size={15} strokeWidth={1.5} aria-hidden="true" />
                          {r().requests}
                        </td>
                        <td
                          role="cell"
                          class="mono"
                          data-label="Broken"
                          classList={{ bad: r().broken > 0 }}
                        >
                          {r().broken}
                          <Show when={r().failed > 0}>
                            <span class="ep-failed"> ({r().failed} failed)</span>
                          </Show>
                        </td>
                        <td role="cell" class="mono" data-label="p95">
                          <IconClockHour4 size={15} strokeWidth={1.5} aria-hidden="true" />
                          {formatMs(r().p95)}
                        </td>
                        <td role="cell" class="ep-act">
                          <button
                            type="button"
                            class="btn small ep-inspect"
                            onClick={() => {
                              props.onInspect(r().latestBroken ?? r().latest);
                            }}
                          >
                            Inspect
                            <span class="sr-only">
                              {" "}
                              the newest {r().latestBroken ? "broken " : ""}request to {r().method}{" "}
                              {r().pattern}
                            </span>
                          </button>
                        </td>
                      </tr>
                    )}
                  </Show>
                );
              }}
            </For>
          </tbody>
        </table>
      </Show>
    </section>
  );
}
